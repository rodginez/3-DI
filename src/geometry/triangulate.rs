//! Triangulação de polígonos simples 2D por "ear clipping" e utilitários 2D.

pub type P2 = [f64; 2];

/// Área com sinal (positiva = anti-horário).
pub fn signed_area(pts: &[P2]) -> f64 {
    let n = pts.len();
    (0..n)
        .map(|i| {
            let a = pts[i];
            let b = pts[(i + 1) % n];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        * 0.5
}

fn cross(o: P2, a: P2, b: P2) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn point_in_triangle(p: P2, a: P2, b: P2, c: P2) -> bool {
    let d1 = cross(a, b, p);
    let d2 = cross(b, c, p);
    let d3 = cross(c, a, p);
    d1 >= -1e-12 && d2 >= -1e-12 && d3 >= -1e-12
}

/// Triangula um polígono simples (côncavo ou convexo). Os triângulos retornados estão em
/// ordem anti-horária, com índices referentes a `pts`. Retorna `None` se falhar
/// (polígono degenerado ou com auto-interseção).
pub fn triangulate(pts: &[P2]) -> Option<Vec<[usize; 3]>> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let mut idx: Vec<usize> = (0..n).collect();
    if signed_area(pts) < 0.0 {
        idx.reverse();
    }
    let area_eps = 1e-12;
    let mut tris = Vec::with_capacity(n - 2);
    while idx.len() > 3 {
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (a, b, c) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            if cross(pts[a], pts[b], pts[c]) <= area_eps {
                continue; // vértice reflexo ou colinear
            }
            let blocked = idx.iter().any(|&p| {
                p != a
                    && p != b
                    && p != c
                    && pts[p] != pts[a]
                    && pts[p] != pts[b]
                    && pts[p] != pts[c]
                    && point_in_triangle(pts[p], pts[a], pts[b], pts[c])
            });
            if blocked {
                continue;
            }
            tris.push([a, b, c]);
            idx.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            // Remove um vértice colinear, se houver; senão o polígono é inválido.
            let pos = (0..m).find(|&i| {
                let (a, b, c) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
                cross(pts[a], pts[b], pts[c]).abs() <= area_eps
            })?;
            idx.remove(pos);
        }
    }
    if idx.len() == 3 && cross(pts[idx[0]], pts[idx[1]], pts[idx[2]]) > area_eps {
        tris.push([idx[0], idx[1], idx[2]]);
    }
    if tris.is_empty() {
        None
    } else {
        Some(tris)
    }
}

fn segments_intersect(p1: P2, p2: P2, q1: P2, q2: P2) -> bool {
    let d1 = cross(q1, q2, p1);
    let d2 = cross(q1, q2, p2);
    let d3 = cross(p1, p2, q1);
    let d4 = cross(p1, p2, q2);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

/// Verifica se arestas não adjacentes do polígono se cruzam.
pub fn has_self_intersection(pts: &[P2]) -> bool {
    let n = pts.len();
    for i in 0..n {
        let (a1, a2) = (pts[i], pts[(i + 1) % n]);
        for j in (i + 1)..n {
            if j == i || (j + 1) % n == i || (i + 1) % n == j {
                continue;
            }
            let (b1, b2) = (pts[j], pts[(j + 1) % n]);
            if segments_intersect(a1, a2, b1, b2) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concave_l_shape() {
        let pts = [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [1.0, 1.0], [1.0, 2.0], [0.0, 2.0]];
        let tris = triangulate(&pts).unwrap();
        assert_eq!(tris.len(), 4);
        let area: f64 = tris.iter().map(|t| signed_area(&[pts[t[0]], pts[t[1]], pts[t[2]]])).sum();
        assert!((area - 3.0).abs() < 1e-9);
    }

    #[test]
    fn clockwise_input_gives_ccw_output() {
        let pts = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
        for t in triangulate(&pts).unwrap() {
            assert!(signed_area(&[pts[t[0]], pts[t[1]], pts[t[2]]]) > 0.0);
        }
    }

    #[test]
    fn detects_bowtie() {
        let pts = [[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]];
        assert!(has_self_intersection(&pts));
        let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        assert!(!has_self_intersection(&square));
    }
}
