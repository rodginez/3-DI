//! Operações booleanas para malhas grandes (ex.: STL importados).
//!
//! A BSP clássica degenera em superfícies com muitos triângulos (uma esfera vira uma
//! "lista" de profundidade n e o custo fica quadrático). Aqui cada polígono de um sólido
//! é fragmentado apenas pelos planos dos triângulos do outro sólido que realmente o
//! cruzam (busca por grade espacial) e cada fragmento é classificado como dentro/fora
//! por lançamento de raio. O custo fica próximo de linear no tamanho das malhas.

use super::csg::{Plane, Polygon, Solid, EPSILON};
use super::{Aabb, Vec3};

/// Acima deste número de polígonos (no maior operando) usa este algoritmo.
const LARGE: usize = 1500;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoolOp {
    Union,
    Difference,
    Intersection,
}

pub fn should_use(a: &Solid, b: &Solid) -> bool {
    a.polygons.len().max(b.polygons.len()) > LARGE
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Inside,
    Outside,
    /// Sobre a superfície do outro sólido, com a mesma orientação / orientação oposta.
    CoplanarSame,
    CoplanarOpposite,
}

pub fn boolean(a: Solid, b: Solid, op: BoolOp) -> Solid {
    let grid_a = TriGrid::new(&a);
    let grid_b = TriGrid::new(&b);
    let mut out = Vec::new();
    for (p, c) in classify(a.polygons, &grid_b) {
        let keep = match op {
            BoolOp::Union => matches!(c, Class::Outside | Class::CoplanarSame),
            BoolOp::Difference => matches!(c, Class::Outside | Class::CoplanarOpposite),
            BoolOp::Intersection => matches!(c, Class::Inside | Class::CoplanarSame),
        };
        if keep {
            out.push(p);
        }
    }
    for (mut p, c) in classify(b.polygons, &grid_a) {
        match op {
            BoolOp::Union if c == Class::Outside => out.push(p),
            BoolOp::Difference if c == Class::Inside => {
                p.flip();
                out.push(p);
            }
            BoolOp::Intersection if c == Class::Inside => out.push(p),
            _ => {}
        }
    }
    Solid::from_polygons(out)
}

fn poly_bounds(p: &Polygon) -> Aabb {
    let mut b = Aabb::empty();
    for v in &p.vertices {
        b.include(*v);
    }
    b
}

fn expand(b: &Aabb, e: f64) -> Aabb {
    Aabb { min: b.min - Vec3::new(e, e, e), max: b.max + Vec3::new(e, e, e) }
}

/// Fragmenta os polígonos de um sólido pela superfície do outro e classifica cada pedaço.
fn classify(polygons: Vec<Polygon>, other: &TriGrid) -> Vec<(Polygon, Class)> {
    let ob = expand(&other.bounds, EPSILON);
    let mut out = Vec::with_capacity(polygons.len());
    let mut scratch = Vec::new();
    for p in polygons {
        if !poly_bounds(&p).overlaps(&ob, 0.0) {
            out.push((p, Class::Outside));
            continue;
        }
        for f in fragment(p, other, &mut scratch) {
            let c = other.classify(&f);
            out.push((f, c));
        }
    }
    out
}

/// Divide `p` pelos planos dos triângulos de `other` que o cruzam, até nenhum pedaço
/// atravessar a superfície de `other`.
fn fragment(p: Polygon, other: &TriGrid, scratch: &mut Vec<u32>) -> Vec<Polygon> {
    other.query(&expand(&poly_bounds(&p), EPSILON), scratch);
    let mut frags = vec![p];
    for &ti in scratch.iter() {
        let t = &other.tris[ti as usize];
        let tb = &other.boxes[ti as usize];
        let tp = &other.planes[ti as usize];
        let mut next = Vec::with_capacity(frags.len() + 1);
        for f in frags {
            if !poly_bounds(&f).overlaps(tb, EPSILON) || !crosses(t, tp, &f) {
                next.push(f);
                continue;
            }
            let (mut cf, mut cb, mut fr, mut bk) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            tp.split_polygon(f, &mut cf, &mut cb, &mut fr, &mut bk);
            next.append(&mut cf);
            next.append(&mut cb);
            next.append(&mut fr);
            next.append(&mut bk);
        }
        frags = next;
    }
    frags
}

/// O triângulo toca/atravessa o plano do fragmento e o fragmento atravessa o plano do
/// triângulo (condição necessária para o triângulo cortar o interior do fragmento).
fn crosses(t: &[Vec3; 3], tp: &Plane, f: &Polygon) -> bool {
    let (mut tmin, mut tmax) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in t {
        let d = f.plane.normal.dot(*v) - f.plane.w;
        tmin = tmin.min(d);
        tmax = tmax.max(d);
    }
    if tmin > EPSILON || tmax < -EPSILON {
        return false;
    }
    let (mut fmin, mut fmax) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in &f.vertices {
        let d = tp.normal.dot(*v) - tp.w;
        fmin = fmin.min(d);
        fmax = fmax.max(d);
    }
    fmin < -EPSILON && fmax > EPSILON
}

/// Triângulos de um sólido indexados numa grade uniforme.
struct TriGrid {
    tris: Vec<[Vec3; 3]>,
    planes: Vec<Plane>,
    boxes: Vec<Aabb>,
    bounds: Aabb,
    cell: Vec3,
    dims: [usize; 3],
    cells: Vec<Vec<u32>>,
}

impl TriGrid {
    fn new(s: &Solid) -> TriGrid {
        let mut tris = Vec::new();
        let mut planes = Vec::new();
        for p in &s.polygons {
            for i in 1..p.vertices.len().saturating_sub(1) {
                tris.push([p.vertices[0], p.vertices[i], p.vertices[i + 1]]);
                planes.push(p.plane.clone());
            }
        }
        let boxes: Vec<Aabb> = tris
            .iter()
            .map(|t| {
                let mut b = Aabb::empty();
                t.iter().for_each(|v| b.include(*v));
                b
            })
            .collect();
        let mut bounds = Aabb::empty();
        boxes.iter().for_each(|b| {
            bounds.include(b.min);
            bounds.include(b.max);
        });
        let size = bounds.size();
        let target = (tris.len() as f64 / 2.0).clamp(1.0, 2_000_000.0);
        let vol = size.x.max(1e-3) * size.y.max(1e-3) * size.z.max(1e-3);
        let edge = (vol / target).cbrt().max(1e-3);
        let dim = |s: f64| ((s / edge).ceil() as usize).clamp(1, 200);
        let dims = [dim(size.x), dim(size.y), dim(size.z)];
        let cell = Vec3::new(
            size.x.max(1e-9) / dims[0] as f64,
            size.y.max(1e-9) / dims[1] as f64,
            size.z.max(1e-9) / dims[2] as f64,
        );
        let mut g = TriGrid { tris, planes, boxes, bounds, cell, dims, cells: vec![Vec::new(); dims[0] * dims[1] * dims[2]] };
        for i in 0..g.boxes.len() {
            let (lo, hi) = g.range(&g.boxes[i]);
            for z in lo[2]..=hi[2] {
                for y in lo[1]..=hi[1] {
                    for x in lo[0]..=hi[0] {
                        let c = g.index(x, y, z);
                        g.cells[c].push(i as u32);
                    }
                }
            }
        }
        g
    }

    fn index(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.dims[1] + y) * self.dims[0] + x
    }

    fn range(&self, b: &Aabb) -> ([usize; 3], [usize; 3]) {
        let f = |v: f64, o: f64, c: f64, n: usize| (((v - o) / c).floor().max(0.0) as usize).min(n - 1);
        let o = self.bounds.min;
        (
            [f(b.min.x, o.x, self.cell.x, self.dims[0]), f(b.min.y, o.y, self.cell.y, self.dims[1]), f(b.min.z, o.z, self.cell.z, self.dims[2])],
            [f(b.max.x, o.x, self.cell.x, self.dims[0]), f(b.max.y, o.y, self.cell.y, self.dims[1]), f(b.max.z, o.z, self.cell.z, self.dims[2])],
        )
    }

    /// Índices (sem repetição) dos triângulos cujas células tocam a caixa `b`.
    fn query(&self, b: &Aabb, out: &mut Vec<u32>) {
        out.clear();
        if !b.overlaps(&self.bounds, EPSILON) {
            return;
        }
        let (lo, hi) = self.range(b);
        for z in lo[2]..=hi[2] {
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    out.extend_from_slice(&self.cells[self.index(x, y, z)]);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out.retain(|&i| self.boxes[i as usize].overlaps(b, EPSILON));
    }

    /// Classifica um fragmento (que não atravessa a superfície) pelo seu centróide.
    fn classify(&self, f: &Polygon) -> Class {
        let c = f.vertices.iter().fold(Vec3::default(), |acc, v| acc + *v) * (1.0 / f.vertices.len() as f64);
        let mut cands = Vec::new();
        // Coplanar com algum triângulo?
        self.query(&expand(&Aabb { min: c, max: c }, EPSILON * 10.0), &mut cands);
        for &i in &cands {
            let tp = &self.planes[i as usize];
            let align = tp.normal.dot(f.plane.normal);
            if align.abs() > 1.0 - 1e-6 && (tp.normal.dot(c) - tp.w).abs() < EPSILON * 10.0 && in_triangle(&self.tris[i as usize], c, 1e-6) {
                return if align > 0.0 { Class::CoplanarSame } else { Class::CoplanarOpposite };
            }
        }
        if self.inside(c, &mut cands) {
            Class::Inside
        } else {
            Class::Outside
        }
    }

    /// Ponto dentro do sólido? Paridade de cruzamentos de um raio quase vertical;
    /// repete com outra direção quando o raio passa rente a arestas/vértices.
    fn inside(&self, p: Vec3, cands: &mut Vec<u32>) -> bool {
        if !expand(&self.bounds, EPSILON).overlaps(&Aabb { min: p, max: p }, 0.0) {
            return false;
        }
        const DIRS: [(f64, f64, f64); 6] = [
            (0.0137, 0.0071, 1.0),
            (-0.0113, 0.0157, -1.0),
            (0.0191, -0.0127, 1.0),
            (-0.0167, -0.0059, -1.0),
            (0.0311, 0.0233, 1.0),
            (-0.0271, 0.0349, -1.0),
        ];
        let mut votes = 0i32;
        let mut decided = 0;
        for (dx, dy, dz) in DIRS {
            let d = Vec3::new(dx, dy, dz).normalized();
            let zend = if dz > 0.0 { self.bounds.max.z + 1.0 } else { self.bounds.min.z - 1.0 };
            let t_end = (zend - p.z) / d.z;
            let q = p + d * t_end;
            let mut seg = Aabb::empty();
            seg.include(p);
            seg.include(q);
            self.query(&seg, cands);
            let mut count = 0;
            let mut ambiguous = false;
            for &i in cands.iter() {
                match ray_hit(&self.tris[i as usize], p, d) {
                    Hit::Yes => count += 1,
                    Hit::No => {}
                    Hit::Ambiguous => {
                        ambiguous = true;
                        break;
                    }
                }
            }
            if ambiguous {
                continue;
            }
            votes += if count % 2 == 1 { 1 } else { -1 };
            decided += 1;
            if decided == 3 || (decided == 2 && votes.abs() == 2) {
                break;
            }
        }
        votes > 0
    }
}

fn in_triangle(t: &[Vec3; 3], p: Vec3, tol: f64) -> bool {
    let (v0, v1, v2) = (t[1] - t[0], t[2] - t[0], p - t[0]);
    let (d00, d01, d11, d20, d21) = (v0.dot(v0), v0.dot(v1), v1.dot(v1), v2.dot(v0), v2.dot(v1));
    let den = d00 * d11 - d01 * d01;
    if den.abs() < 1e-18 {
        return false;
    }
    let v = (d11 * d20 - d01 * d21) / den;
    let w = (d00 * d21 - d01 * d20) / den;
    v >= -tol && w >= -tol && v + w <= 1.0 + tol
}

enum Hit {
    Yes,
    No,
    Ambiguous,
}

/// Möller–Trumbore, só no sentido positivo do raio.
fn ray_hit(t: &[Vec3; 3], o: Vec3, d: Vec3) -> Hit {
    let e1 = t[1] - t[0];
    let e2 = t[2] - t[0];
    let h = d.cross(e2);
    let a = e1.dot(h);
    let scale = e1.length() * e2.length();
    if a.abs() < 1e-12 * scale.max(1e-12) {
        return Hit::No; // paralelo ao triângulo
    }
    let f = 1.0 / a;
    let s = o - t[0];
    let u = f * s.dot(h);
    let q = s.cross(e1);
    let v = f * d.dot(q);
    let tt = f * e2.dot(q);
    const E: f64 = 1e-9;
    if u < -E || v < -E || u + v > 1.0 + E || tt < -1e-7 {
        return Hit::No;
    }
    if u < E || v < E || u + v > 1.0 - E || tt < 1e-7 {
        return Hit::Ambiguous;
    }
    Hit::Yes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::mesh::Mesh;
    use crate::geometry::primitives::{cuboid, cylinder, sphere};
    use crate::geometry::Mat4;

    fn report(s: &Solid) -> (f64, usize) {
        let m = Mesh::from_solid(s);
        let r = m.report();
        (r.volume, r.open_edges)
    }

    #[test]
    fn large_sphere_minus_cylinder() {
        let ball = sphere(30.0, 200); // ~40 mil triângulos
        assert!(ball.polygons.len() > LARGE);
        let vball = report(&ball).0;
        let hole = cylinder(5.0, 5.0, 80.0, true, 48);
        let t0 = std::time::Instant::now();
        let r = ball.clone().difference(hole);
        assert!(t0.elapsed().as_secs_f64() < 20.0, "lento: {:?}", t0.elapsed());
        let (v, open) = report(&r);
        // Volume removido ≈ cilindro de r=5 atravessando a esfera (≈ π·25·2·√(900−25) + calotas).
        let removed = vball - v;
        let approx = std::f64::consts::PI * 25.0 * 2.0 * (900.0f64 - 25.0).sqrt();
        assert!((removed - approx).abs() / approx < 0.05, "removido {removed}, esperado ≈ {approx}");
        assert_eq!(open, 0, "malha deveria ser fechada");
    }

    #[test]
    fn large_union_and_intersection() {
        let ball = sphere(20.0, 160);
        let vball = report(&ball).0;
        let slab = cuboid(Vec3::new(60.0, 10.0, 4.0), true).transformed(&Mat4::translation(Vec3::new(0.0, 0.0, -18.0)));
        let u = ball.clone().union(slab.clone());
        let (vu, open) = report(&u);
        assert_eq!(open, 0);
        assert!(vu > vball && vu < vball + 2400.0, "união {vu}");
        // Metade de cima: interseção com uma caixa grande.
        let top = cuboid(Vec3::new(100.0, 100.0, 50.0), false).transformed(&Mat4::translation(Vec3::new(-50.0, -50.0, 0.0)));
        let (vi, open) = report(&ball.intersection(top));
        assert_eq!(open, 0);
        assert!((vi - vball / 2.0).abs() / vball < 0.01, "metade {vi} de {vball}");
    }
}
