//! STL binário (milímetros).

use crate::geometry::mesh::Mesh;

pub fn to_bytes(mesh: &Mesh, title: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(84 + mesh.triangles.len() * 50);
    let mut header = [b' '; 80];
    let h = format!("prompt3d: {title}");
    let n = h.len().min(80);
    header[..n].copy_from_slice(&h.as_bytes()[..n]);
    out.extend_from_slice(&header);
    out.extend_from_slice(&(mesh.triangles.len() as u32).to_le_bytes());
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
        let n = (b - a).cross(c - a).normalized();
        for v in [n, a, b, c] {
            for f in [v.x, v.y, v.z] {
                out.extend_from_slice(&(f as f32).to_le_bytes());
            }
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{primitives::cuboid, Vec3};

    #[test]
    fn size_matches_triangle_count() {
        let mesh = Mesh::from_solid(&cuboid(Vec3::new(1.0, 1.0, 1.0), false));
        assert_eq!(to_bytes(&mesh, "x").len(), 84 + 50 * mesh.triangles.len());
    }
}
