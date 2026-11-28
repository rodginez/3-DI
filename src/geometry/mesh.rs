//! Malha triangular indexada: solda de vértices, correção de T-junctions, métricas.

use super::csg::{Polygon, Solid};
use super::{Aabb, Vec3};
use std::collections::HashMap;

/// Tamanho da grade usada para soldar vértices (mm).
const WELD: f64 = 1e-4;

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vec3>,
    /// Triângulos em ordem anti-horária vista de fora.
    pub triangles: Vec<[u32; 3]>,
}

#[derive(Clone, Debug)]
pub struct MeshReport {
    pub triangles: usize,
    pub vertices: usize,
    pub size: Vec3,
    pub volume: f64,
    /// Arestas sem par oposto (0 = malha fechada/"watertight").
    pub open_edges: usize,
}

impl Mesh {
    pub fn from_solid(solid: &Solid) -> Mesh {
        let mut mesh = Mesh::default();
        let mut index: HashMap<(i64, i64, i64), u32> = HashMap::new();
        let mut key_of = |v: Vec3, mesh: &mut Mesh| -> u32 {
            let k = ((v.x / WELD).round() as i64, (v.y / WELD).round() as i64, (v.z / WELD).round() as i64);
            *index.entry(k).or_insert_with(|| {
                mesh.vertices.push(v);
                (mesh.vertices.len() - 1) as u32
            })
        };
        for p in &solid.polygons {
            let ids: Vec<u32> = p.vertices.iter().map(|v| key_of(*v, &mut mesh)).collect();
            for i in 1..ids.len().saturating_sub(1) {
                mesh.push_triangle([ids[0], ids[i], ids[i + 1]]);
            }
        }
        mesh.fix_t_junctions();
        mesh.remove_opposite_pairs();
        mesh
    }

    /// Remove pares de triângulos com os mesmos vértices e orientações opostas
    /// ("aletas" de espessura zero que surgem em tangências nas booleanas).
    pub fn remove_opposite_pairs(&mut self) {
        // Chave: vértices em ordem canônica; valor: índices com orientação positiva/negativa.
        let mut groups: HashMap<[u32; 3], (Vec<usize>, Vec<usize>)> = HashMap::new();
        for (i, t) in self.triangles.iter().enumerate() {
            let m = t.iter().enumerate().min_by_key(|(_, v)| **v).map(|(k, _)| k).unwrap_or(0);
            let r = [t[m], t[(m + 1) % 3], t[(m + 2) % 3]];
            let (key, positive) = if r[1] < r[2] { ([r[0], r[1], r[2]], true) } else { ([r[0], r[2], r[1]], false) };
            let g = groups.entry(key).or_default();
            if positive { g.0.push(i) } else { g.1.push(i) }
        }
        let mut remove = vec![false; self.triangles.len()];
        for (pos, neg) in groups.values() {
            for (a, b) in pos.iter().zip(neg) {
                remove[*a] = true;
                remove[*b] = true;
            }
        }
        if remove.iter().any(|r| *r) {
            let mut k = 0;
            self.triangles.retain(|_| {
                k += 1;
                !remove[k - 1]
            });
        }
    }

    /// Malha a partir de triângulos soltos (STL/3MF), soldando vértices coincidentes.
    /// Não corrige T-junctions: arquivos importados já vêm (em geral) bem formados.
    pub fn from_triangle_soup(tris: impl IntoIterator<Item = [Vec3; 3]>) -> Mesh {
        let mut mesh = Mesh::default();
        let mut index: HashMap<(i64, i64, i64), u32> = HashMap::new();
        for tri in tris {
            let mut ids = [0u32; 3];
            for (k, v) in tri.iter().enumerate() {
                let key = ((v.x / WELD).round() as i64, (v.y / WELD).round() as i64, (v.z / WELD).round() as i64);
                ids[k] = *index.entry(key).or_insert_with(|| {
                    mesh.vertices.push(*v);
                    (mesh.vertices.len() - 1) as u32
                });
            }
            mesh.push_triangle(ids);
        }
        mesh
    }

    /// Converte em sólido para as operações booleanas (um polígono por triângulo).
    pub fn to_solid(&self) -> Solid {
        Solid::from_polygons(
            self.triangles
                .iter()
                .filter_map(|t| Polygon::new(t.iter().map(|&i| self.vertices[i as usize]).collect()))
                .collect(),
        )
    }

    /// Inverte a orientação de todos os triângulos.
    pub fn flip(&mut self) {
        for t in &mut self.triangles {
            t.swap(1, 2);
        }
    }

    fn push_triangle(&mut self, t: [u32; 3]) {
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            return;
        }
        let (a, b, c) = (self.vertices[t[0] as usize], self.vertices[t[1] as usize], self.vertices[t[2] as usize]);
        if (b - a).cross(c - a).length() < 1e-12 {
            return;
        }
        self.triangles.push(t);
    }

    /// Arestas direcionadas sem a aresta oposta correspondente.
    fn open_edges(&self) -> Vec<(u32, u32)> {
        let mut count: HashMap<(u32, u32), i32> = HashMap::with_capacity(self.triangles.len() * 3);
        for t in &self.triangles {
            for i in 0..3 {
                *count.entry((t[i], t[(i + 1) % 3])).or_default() += 1;
            }
        }
        let mut open = Vec::new();
        for (&(a, b), &n) in &count {
            let opp = count.get(&(b, a)).copied().unwrap_or(0);
            if n > opp {
                open.push((a, b));
            }
        }
        open
    }

    /// O CSG por BSP gera T-junctions (vértices de um polígono sobre a aresta de outro).
    /// Aqui as arestas abertas são subdivididas nesses vértices para fechar a malha.
    pub fn fix_t_junctions(&mut self) {
        for _ in 0..64 {
            let open = self.open_edges();
            if open.is_empty() {
                return;
            }
            let mut candidates: Vec<u32> = open.iter().flat_map(|&(a, b)| [a, b]).collect();
            candidates.sort_unstable();
            candidates.dedup();
            if open.len() as u64 * candidates.len() as u64 > 200_000_000 {
                return; // grande demais para a abordagem quadrática; o fatiador repara
            }
            // Para cada aresta aberta, o vértice candidato mais próximo de `a` sobre o segmento.
            let mut split: HashMap<(u32, u32), u32> = HashMap::new();
            for &(a, b) in &open {
                let (pa, pb) = (self.vertices[a as usize], self.vertices[b as usize]);
                let d = pb - pa;
                let len2 = d.dot(d);
                if len2 < 1e-18 {
                    continue;
                }
                let mut best: Option<(f64, u32)> = None;
                for &c in &candidates {
                    if c == a || c == b {
                        continue;
                    }
                    let pc = self.vertices[c as usize];
                    let t = (pc - pa).dot(d) / len2;
                    if t <= 1e-9 || t >= 1.0 - 1e-9 {
                        continue;
                    }
                    let dist = (pa + d * t - pc).length();
                    if dist < 1e-4 && best.is_none_or(|(bt, _)| t < bt) {
                        best = Some((t, c));
                    }
                }
                if let Some((_, c)) = best {
                    split.insert((a, b), c);
                }
            }
            if split.is_empty() {
                return;
            }
            let old = std::mem::take(&mut self.triangles);
            for t in old {
                let mut done = false;
                for i in 0..3 {
                    let (a, b, c) = (t[i], t[(i + 1) % 3], t[(i + 2) % 3]);
                    if let Some(&v) = split.get(&(a, b)) {
                        self.push_triangle([a, v, c]);
                        self.push_triangle([v, b, c]);
                        done = true;
                        break;
                    }
                }
                if !done {
                    self.triangles.push(t);
                }
            }
        }
    }

    pub fn bounds(&self) -> Aabb {
        let mut b = Aabb::empty();
        for t in &self.triangles {
            for &i in t {
                b.include(self.vertices[i as usize]);
            }
        }
        b
    }

    pub fn translate(&mut self, d: Vec3) {
        for v in &mut self.vertices {
            *v = *v + d;
        }
    }

    /// Volume com sinal pelo teorema da divergência (positivo para normais para fora).
    pub fn volume(&self) -> f64 {
        self.triangles
            .iter()
            .map(|t| {
                let (a, b, c) = (self.vertices[t[0] as usize], self.vertices[t[1] as usize], self.vertices[t[2] as usize]);
                a.dot(b.cross(c))
            })
            .sum::<f64>()
            / 6.0
    }

    /// Remove vértices não referenciados e reindexa.
    pub fn compact(&mut self) {
        let mut remap = vec![u32::MAX; self.vertices.len()];
        let mut verts = Vec::new();
        for t in &mut self.triangles {
            for i in t.iter_mut() {
                if remap[*i as usize] == u32::MAX {
                    remap[*i as usize] = verts.len() as u32;
                    verts.push(self.vertices[*i as usize]);
                }
                *i = remap[*i as usize];
            }
        }
        self.vertices = verts;
    }

    pub fn report(&self) -> MeshReport {
        MeshReport {
            triangles: self.triangles.len(),
            vertices: self.vertices.len(),
            size: self.bounds().size(),
            volume: self.volume(),
            open_edges: self.open_edges().len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::primitives::{cuboid, cylinder, sphere};

    #[test]
    fn cube_minus_cylinder_is_closed() {
        let cube = cuboid(Vec3::new(20.0, 20.0, 20.0), true);
        let hole = cylinder(5.0, 5.0, 30.0, true, 64);
        let r = cube.difference(hole);
        let mesh = Mesh::from_solid(&r);
        let rep = mesh.report();
        let expected = 8000.0 - std::f64::consts::PI * 25.0 * 20.0;
        assert!((rep.volume - expected).abs() / expected < 0.01, "volume {}", rep.volume);
        assert_eq!(rep.open_edges, 0, "malha deveria ser fechada");
    }

    #[test]
    fn union_of_overlapping_is_closed() {
        let a = cuboid(Vec3::new(10.0, 10.0, 10.0), false);
        let b = sphere(6.0, 32).transformed(&crate::geometry::Mat4::translation(Vec3::new(10.0, 10.0, 10.0)));
        let mesh = Mesh::from_solid(&a.union(b));
        assert_eq!(mesh.report().open_edges, 0);
        assert!(mesh.volume() > 1000.0);
    }

    #[test]
    fn intersection_volume() {
        let a = cuboid(Vec3::new(10.0, 10.0, 10.0), false);
        let b = cuboid(Vec3::new(10.0, 10.0, 10.0), false)
            .transformed(&crate::geometry::Mat4::translation(Vec3::new(5.0, 5.0, 5.0)));
        let v = Mesh::from_solid(&a.intersection(b)).volume();
        assert!((v - 125.0).abs() < 1e-6);
    }
}
