//! Operações booleanas (CSG) por árvore BSP.
//!
//! Porte do algoritmo clássico do csg.js (Evan Wallace, licença MIT), com duas melhorias:
//! os polígonos resultantes de divisões herdam o plano do polígono original (mais estável
//! numericamente) e operações entre sólidos com caixas delimitadoras disjuntas são resolvidas
//! sem construir árvores.

use super::{Aabb, Mat4, Vec3};

/// Tolerância para classificar pontos em relação a planos (mm).
pub const EPSILON: f64 = 1e-5;

#[derive(Clone, Debug)]
pub struct Plane {
    pub normal: Vec3,
    pub w: f64,
}

impl Plane {
    fn flip(&mut self) {
        self.normal = -self.normal;
        self.w = -self.w;
    }
}

#[derive(Clone, Debug)]
pub struct Polygon {
    pub vertices: Vec<Vec3>,
    pub plane: Plane,
}

impl Polygon {
    /// Cria um polígono convexo e planar. Vértices consecutivos repetidos são removidos;
    /// retorna `None` se o polígono for degenerado.
    pub fn new(vertices: Vec<Vec3>) -> Option<Polygon> {
        let mut vs: Vec<Vec3> = Vec::with_capacity(vertices.len());
        for v in vertices {
            if vs.last().is_none_or(|l: &Vec3| (*l - v).length() > EPSILON * 0.1) {
                vs.push(v);
            }
        }
        while vs.len() > 1 && (vs[0] - *vs.last().unwrap()).length() <= EPSILON * 0.1 {
            vs.pop();
        }
        if vs.len() < 3 {
            return None;
        }
        // Normal pelo método de Newell (robusto para polígonos com vértices colineares).
        let mut n = Vec3::default();
        for i in 0..vs.len() {
            let a = vs[i];
            let b = vs[(i + 1) % vs.len()];
            n.x += (a.y - b.y) * (a.z + b.z);
            n.y += (a.z - b.z) * (a.x + b.x);
            n.z += (a.x - b.x) * (a.y + b.y);
        }
        let len = n.length();
        if len < 1e-12 {
            return None;
        }
        let normal = n * (1.0 / len);
        let centroid = vs.iter().fold(Vec3::default(), |acc, v| acc + *v) * (1.0 / vs.len() as f64);
        let w = normal.dot(centroid);
        Some(Polygon { vertices: vs, plane: Plane { normal, w } })
    }

    fn with_plane(vertices: Vec<Vec3>, plane: Plane) -> Polygon {
        Polygon { vertices, plane }
    }

    pub fn flip(&mut self) {
        self.vertices.reverse();
        self.plane.flip();
    }
}

const COPLANAR: u8 = 0;
const FRONT: u8 = 1;
const BACK: u8 = 2;
const SPANNING: u8 = 3;

impl Plane {
    /// Divide `poly` por este plano, distribuindo os pedaços nas listas.
    pub(crate) fn split_polygon(
        &self,
        poly: Polygon,
        coplanar_front: &mut Vec<Polygon>,
        coplanar_back: &mut Vec<Polygon>,
        front: &mut Vec<Polygon>,
        back: &mut Vec<Polygon>,
    ) {
        let mut polygon_type = 0u8;
        let types: Vec<u8> = poly
            .vertices
            .iter()
            .map(|v| {
                let t = self.normal.dot(*v) - self.w;
                let ty = if t < -EPSILON {
                    BACK
                } else if t > EPSILON {
                    FRONT
                } else {
                    COPLANAR
                };
                polygon_type |= ty;
                ty
            })
            .collect();

        match polygon_type {
            COPLANAR => {
                if self.normal.dot(poly.plane.normal) > 0.0 {
                    coplanar_front.push(poly)
                } else {
                    coplanar_back.push(poly)
                }
            }
            FRONT => front.push(poly),
            BACK => back.push(poly),
            _ => {
                let n = poly.vertices.len();
                let mut f = Vec::with_capacity(n + 1);
                let mut b = Vec::with_capacity(n + 1);
                for i in 0..n {
                    let j = (i + 1) % n;
                    let (ti, tj) = (types[i], types[j]);
                    let (vi, vj) = (poly.vertices[i], poly.vertices[j]);
                    if ti != BACK {
                        f.push(vi);
                    }
                    if ti != FRONT {
                        b.push(vi);
                    }
                    if (ti | tj) == SPANNING {
                        let t = (self.w - self.normal.dot(vi)) / self.normal.dot(vj - vi);
                        let v = vi.lerp(vj, t);
                        f.push(v);
                        b.push(v);
                    }
                }
                if f.len() >= 3 {
                    front.push(Polygon::with_plane(f, poly.plane.clone()));
                }
                if b.len() >= 3 {
                    back.push(Polygon::with_plane(b, poly.plane));
                }
            }
        }
    }
}

#[derive(Default)]
struct Node {
    plane: Option<Plane>,
    front: Option<Box<Node>>,
    back: Option<Box<Node>>,
    polygons: Vec<Polygon>,
}

impl Node {
    fn new(polygons: Vec<Polygon>) -> Node {
        let mut n = Node::default();
        n.build(polygons);
        n
    }

    fn invert(&mut self) {
        for p in &mut self.polygons {
            p.flip();
        }
        if let Some(p) = &mut self.plane {
            p.flip();
        }
        if let Some(f) = &mut self.front {
            f.invert();
        }
        if let Some(b) = &mut self.back {
            b.invert();
        }
        std::mem::swap(&mut self.front, &mut self.back);
    }

    /// Remove de `polygons` as partes que estão dentro deste sólido.
    fn clip_polygons(&self, polygons: Vec<Polygon>) -> Vec<Polygon> {
        let Some(plane) = &self.plane else {
            return polygons;
        };
        let mut front = Vec::new();
        let mut back = Vec::new();
        let mut cf = Vec::new();
        let mut cb = Vec::new();
        for p in polygons {
            plane.split_polygon(p, &mut cf, &mut cb, &mut front, &mut back);
        }
        front.append(&mut cf);
        back.append(&mut cb);
        let mut front = match &self.front {
            Some(n) => n.clip_polygons(front),
            None => front,
        };
        let back = match &self.back {
            Some(n) => n.clip_polygons(back),
            None => Vec::new(),
        };
        front.extend(back);
        front
    }

    fn clip_to(&mut self, bsp: &Node) {
        self.polygons = bsp.clip_polygons(std::mem::take(&mut self.polygons));
        if let Some(f) = &mut self.front {
            f.clip_to(bsp);
        }
        if let Some(b) = &mut self.back {
            b.clip_to(bsp);
        }
    }

    fn all_polygons(&self, out: &mut Vec<Polygon>) {
        out.extend(self.polygons.iter().cloned());
        if let Some(f) = &self.front {
            f.all_polygons(out);
        }
        if let Some(b) = &self.back {
            b.all_polygons(out);
        }
    }

    fn into_polygons(self) -> Vec<Polygon> {
        let mut out = Vec::new();
        self.all_polygons(&mut out);
        out
    }

    fn build(&mut self, polygons: Vec<Polygon>) {
        if polygons.is_empty() {
            return;
        }
        let plane = self.plane.get_or_insert_with(|| polygons[0].plane.clone()).clone();
        let mut front = Vec::new();
        let mut back = Vec::new();
        let mut cf = Vec::new();
        let mut cb = Vec::new();
        for p in polygons {
            plane.split_polygon(p, &mut cf, &mut cb, &mut front, &mut back);
        }
        self.polygons.append(&mut cf);
        self.polygons.append(&mut cb);
        if !front.is_empty() {
            self.front.get_or_insert_with(Default::default).build(front);
        }
        if !back.is_empty() {
            self.back.get_or_insert_with(Default::default).build(back);
        }
    }
}

/// Sólido representado por polígonos convexos com normais apontando para fora.
#[derive(Clone, Debug, Default)]
pub struct Solid {
    pub polygons: Vec<Polygon>,
}

impl Solid {
    pub fn from_polygons(polygons: Vec<Polygon>) -> Solid {
        Solid { polygons }
    }

    pub fn is_empty(&self) -> bool {
        self.polygons.is_empty()
    }

    pub fn bounds(&self) -> Aabb {
        let mut b = Aabb::empty();
        for p in &self.polygons {
            for v in &p.vertices {
                b.include(*v);
            }
        }
        b
    }

    pub fn transformed(mut self, m: &Mat4) -> Solid {
        if m.is_identity() {
            return self;
        }
        let mirror = m.linear_determinant() < 0.0;
        self.polygons = self
            .polygons
            .into_iter()
            .filter_map(|p| {
                let mut vs: Vec<Vec3> = p.vertices.iter().map(|v| m.transform_point(*v)).collect();
                if mirror {
                    vs.reverse();
                }
                Polygon::new(vs)
            })
            .collect();
        self
    }

    pub fn union(self, other: Solid) -> Solid {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        if !self.bounds().overlaps(&other.bounds(), EPSILON) {
            let mut polys = self.polygons;
            polys.extend(other.polygons);
            return Solid { polygons: polys };
        }
        if super::csg_large::should_use(&self, &other) {
            return super::csg_large::boolean(self, other, super::csg_large::BoolOp::Union);
        }
        let mut a = Node::new(self.polygons);
        let mut b = Node::new(other.polygons);
        a.clip_to(&b);
        b.clip_to(&a);
        b.invert();
        b.clip_to(&a);
        b.invert();
        a.build(b.into_polygons());
        Solid { polygons: a.into_polygons() }
    }

    pub fn difference(self, other: Solid) -> Solid {
        if self.is_empty() || other.is_empty() || !self.bounds().overlaps(&other.bounds(), EPSILON) {
            return self;
        }
        if super::csg_large::should_use(&self, &other) {
            return super::csg_large::boolean(self, other, super::csg_large::BoolOp::Difference);
        }
        let mut a = Node::new(self.polygons);
        let mut b = Node::new(other.polygons);
        a.invert();
        a.clip_to(&b);
        b.clip_to(&a);
        b.invert();
        b.clip_to(&a);
        b.invert();
        a.build(b.into_polygons());
        a.invert();
        Solid { polygons: a.into_polygons() }
    }

    pub fn intersection(self, other: Solid) -> Solid {
        if self.is_empty() || other.is_empty() || !self.bounds().overlaps(&other.bounds(), EPSILON) {
            return Solid::default();
        }
        if super::csg_large::should_use(&self, &other) {
            return super::csg_large::boolean(self, other, super::csg_large::BoolOp::Intersection);
        }
        let mut a = Node::new(self.polygons);
        let mut b = Node::new(other.polygons);
        a.invert();
        b.clip_to(&a);
        b.invert();
        a.clip_to(&b);
        b.clip_to(&a);
        a.build(b.into_polygons());
        a.invert();
        Solid { polygons: a.into_polygons() }
    }
}
