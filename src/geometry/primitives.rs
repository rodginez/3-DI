//! Primitivas sólidas tesseladas em polígonos convexos (normais para fora).

use super::csg::{Polygon, Solid};
use super::triangulate::{signed_area, triangulate, P2};
use super::Vec3;
use std::f64::consts::TAU;

fn solid(polys: impl IntoIterator<Item = Vec<Vec3>>) -> Solid {
    Solid::from_polygons(polys.into_iter().filter_map(Polygon::new).collect())
}

/// Paralelepípedo com canto em (0,0,0), ou centrado na origem.
pub fn cuboid(size: Vec3, center: bool) -> Solid {
    let o = if center { size * -0.5 } else { Vec3::default() };
    let (x0, y0, z0) = (o.x, o.y, o.z);
    let (x1, y1, z1) = (o.x + size.x, o.y + size.y, o.z + size.z);
    let v = Vec3::new;
    solid([
        vec![v(x0, y0, z0), v(x0, y1, z0), v(x1, y1, z0), v(x1, y0, z0)], // -Z
        vec![v(x0, y0, z1), v(x1, y0, z1), v(x1, y1, z1), v(x0, y1, z1)], // +Z
        vec![v(x0, y0, z0), v(x1, y0, z0), v(x1, y0, z1), v(x0, y0, z1)], // -Y
        vec![v(x0, y1, z0), v(x0, y1, z1), v(x1, y1, z1), v(x1, y1, z0)], // +Y
        vec![v(x0, y0, z0), v(x0, y0, z1), v(x0, y1, z1), v(x0, y1, z0)], // -X
        vec![v(x1, y0, z0), v(x1, y1, z0), v(x1, y1, z1), v(x1, y0, z1)], // +X
    ])
}

fn ring(r: f64, z: f64, segments: usize) -> Vec<Vec3> {
    (0..segments)
        .map(|i| {
            let a = TAU * i as f64 / segments as f64;
            Vec3::new(r * a.cos(), r * a.sin(), z)
        })
        .collect()
}

/// Cilindro/cone ao longo de Z. Base em Z=0 (ou centrado em Z se `center`).
pub fn cylinder(r_bottom: f64, r_top: f64, height: f64, center: bool, segments: usize) -> Solid {
    let z0 = if center { -height / 2.0 } else { 0.0 };
    let z1 = z0 + height;
    let bottom = ring(r_bottom, z0, segments);
    let top = ring(r_top, z1, segments);
    let mut polys = Vec::with_capacity(segments + 2);
    if r_bottom > 0.0 {
        polys.push(bottom.iter().rev().copied().collect());
    }
    if r_top > 0.0 {
        polys.push(top.clone());
    }
    for i in 0..segments {
        let j = (i + 1) % segments;
        polys.push(vec![bottom[i], bottom[j], top[j], top[i]]);
    }
    solid(polys)
}

/// Esfera centrada na origem.
pub fn sphere(r: f64, segments: usize) -> Solid {
    let slices = segments.max(8);
    let stacks = (segments / 2).max(4);
    let vert = |i: usize, j: usize| {
        let theta = std::f64::consts::PI * i as f64 / stacks as f64;
        let phi = TAU * (j % slices) as f64 / slices as f64;
        Vec3::new(r * theta.sin() * phi.cos(), r * theta.sin() * phi.sin(), r * theta.cos())
    };
    let mut polys = Vec::with_capacity(slices * stacks);
    for i in 0..stacks {
        for j in 0..slices {
            polys.push(vec![vert(i, j), vert(i + 1, j), vert(i + 1, j + 1), vert(i, j + 1)]);
        }
    }
    solid(polys)
}

/// Toro no plano XY, centrado na origem.
pub fn torus(major: f64, minor: f64, segments: usize) -> Solid {
    let nu = segments.max(8);
    let nv = (segments / 2).max(8);
    let p = |i: usize, k: usize| {
        let u = TAU * (i % nu) as f64 / nu as f64;
        let v = TAU * (k % nv) as f64 / nv as f64;
        let rr = major + minor * v.cos();
        Vec3::new(rr * u.cos(), rr * u.sin(), minor * v.sin())
    };
    let mut polys = Vec::with_capacity(nu * nv);
    for i in 0..nu {
        for k in 0..nv {
            polys.push(vec![p(i, k), p(i + 1, k), p(i + 1, k + 1), p(i, k + 1)]);
        }
    }
    solid(polys)
}

fn ccw(points: &[P2]) -> Vec<P2> {
    let mut pts = points.to_vec();
    if signed_area(&pts) < 0.0 {
        pts.reverse();
    }
    pts
}

/// Extrusão linear de um polígono simples ao longo de Z, com torção (graus, anti-horário)
/// e escala do topo opcionais.
pub fn extrude(
    points: &[P2],
    height: f64,
    twist_deg: f64,
    scale_top: f64,
    center: bool,
    segments: usize,
) -> Result<Solid, String> {
    let pts = ccw(points);
    let tris = triangulate(&pts).ok_or("perfil 2D inválido: não foi possível triangular")?;
    let z0 = if center { -height / 2.0 } else { 0.0 };
    let slices = if twist_deg == 0.0 {
        1
    } else {
        ((twist_deg.abs() / 360.0 * segments as f64).ceil() as usize).max(1)
    };
    let layer = |k: usize| -> Vec<Vec3> {
        let t = k as f64 / slices as f64;
        let (s, c) = (twist_deg * t).to_radians().sin_cos();
        let sc = 1.0 + (scale_top - 1.0) * t;
        pts.iter()
            .map(|p| {
                let (x, y) = (p[0] * sc, p[1] * sc);
                Vec3::new(x * c - y * s, x * s + y * c, z0 + height * t)
            })
            .collect()
    };
    let layers: Vec<Vec<Vec3>> = (0..=slices).map(layer).collect();
    let n = pts.len();
    let mut polys: Vec<Vec<Vec3>> = Vec::new();
    let bottom = &layers[0];
    let top = &layers[slices];
    for t in &tris {
        polys.push(vec![bottom[t[0]], bottom[t[2]], bottom[t[1]]]);
        if scale_top > 0.0 {
            polys.push(vec![top[t[0]], top[t[1]], top[t[2]]]);
        }
    }
    for k in 0..slices {
        let (lo, hi) = (&layers[k], &layers[k + 1]);
        for i in 0..n {
            let j = (i + 1) % n;
            if twist_deg == 0.0 {
                polys.push(vec![lo[i], lo[j], hi[j], hi[i]]);
            } else {
                polys.push(vec![lo[i], lo[j], hi[j]]);
                polys.push(vec![lo[i], hi[j], hi[i]]);
            }
        }
    }
    Ok(solid(polys))
}

/// Revolução de um perfil (x = raio ≥ 0, y = altura) em torno do eixo Z.
pub fn revolve(points: &[P2], angle_deg: f64, segments: usize) -> Result<Solid, String> {
    let pts = ccw(points);
    let full = angle_deg >= 360.0 - 1e-9;
    let steps = if full {
        segments.max(8)
    } else {
        ((segments as f64 * angle_deg / 360.0).ceil() as usize).max(1)
    };
    let at = |p: P2, k: usize| -> Vec3 {
        let a = if full {
            TAU * (k % steps) as f64 / steps as f64
        } else {
            angle_deg.to_radians() * k as f64 / steps as f64
        };
        Vec3::new(p[0] * a.cos(), p[0] * a.sin(), p[1])
    };
    let n = pts.len();
    let mut polys: Vec<Vec<Vec3>> = Vec::new();
    for k in 0..steps {
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            polys.push(vec![at(a, k), at(a, k + 1), at(b, k + 1), at(b, k)]);
        }
    }
    if !full {
        let tris = triangulate(&pts).ok_or("perfil 2D inválido: não foi possível triangular")?;
        for t in &tris {
            polys.push(vec![at(pts[t[0]], 0), at(pts[t[1]], 0), at(pts[t[2]], 0)]);
            polys.push(vec![at(pts[t[0]], steps), at(pts[t[2]], steps), at(pts[t[1]], steps)]);
        }
    }
    Ok(solid(polys))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::mesh::Mesh;

    fn volume(s: &Solid) -> f64 {
        Mesh::from_solid(s).volume()
    }

    #[test]
    fn primitive_volumes() {
        assert!((volume(&cuboid(Vec3::new(10.0, 20.0, 30.0), false)) - 6000.0).abs() < 1e-6);
        let cyl = volume(&cylinder(5.0, 5.0, 10.0, true, 128));
        assert!((cyl - std::f64::consts::PI * 250.0).abs() / cyl < 0.01);
        let sph = volume(&sphere(10.0, 96));
        assert!((sph - 4.0 / 3.0 * std::f64::consts::PI * 1000.0).abs() / sph < 0.02);
        let tor = volume(&torus(10.0, 2.0, 96));
        assert!((tor - 2.0 * std::f64::consts::PI.powi(2) * 10.0 * 4.0).abs() / tor < 0.02);
    }

    #[test]
    fn extrude_and_revolve_volumes() {
        let sq = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let e = extrude(&sq, 5.0, 0.0, 1.0, false, 64).unwrap();
        assert!((volume(&e) - 500.0).abs() < 1e-6);
        let tw = extrude(&sq, 5.0, 90.0, 1.0, true, 64).unwrap();
        // a facetagem da torção perde um pouco de volume
        assert!((volume(&tw) - 500.0).abs() / 500.0 < 0.05);
        // Anel: raio 5..10, altura 2 → π(100-25)·2
        let r = revolve(&[[5.0, 0.0], [10.0, 0.0], [10.0, 2.0], [5.0, 2.0]], 360.0, 256).unwrap();
        assert!((volume(&r) - std::f64::consts::PI * 150.0).abs() / volume(&r) < 0.01);
        let half = revolve(&[[5.0, 0.0], [10.0, 0.0], [10.0, 2.0], [5.0, 2.0]], 180.0, 256).unwrap();
        assert!((volume(&half) - std::f64::consts::PI * 75.0).abs() / volume(&half) < 0.01);
    }
}
