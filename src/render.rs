//! Renderizador por software: gera uma imagem com quatro vistas de uma malha
//! (isométrica, frente, lateral direita e topo), com grade em milímetros e eixos.
//! Serve para a IA "ver" modelos importados de STL/3MF ao editá-los.

use crate::geometry::mesh::Mesh;
use crate::geometry::Vec3;
use anyhow::Result;
use image::{Rgb, RgbImage};

const P: usize = 512; // lado de cada painel em pixels
const MARGIN_L: f64 = 34.0; // espaço para rótulos à esquerda
const MARGIN_B: f64 = 22.0; // espaço para rótulos embaixo

const BG: Rgb<u8> = Rgb([246, 246, 246]);
const GRID: Rgb<u8> = Rgb([214, 214, 214]);
const TEXT: Rgb<u8> = Rgb([90, 90, 90]);
const EDGE: Rgb<u8> = Rgb([35, 35, 40]);
const AXIS_X: Rgb<u8> = Rgb([215, 50, 50]);
const AXIS_Y: Rgb<u8> = Rgb([40, 160, 60]);
const AXIS_Z: Rgb<u8> = Rgb([50, 90, 215]);

/// Eixo do mundo alinhado a uma direção de tela (vistas ortogonais).
#[derive(Clone, Copy, PartialEq)]
enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn color(self) -> Rgb<u8> {
        match self {
            Axis::X => AXIS_X,
            Axis::Y => AXIS_Y,
            Axis::Z => AXIS_Z,
        }
    }
}

struct View {
    right: Vec3,
    up: Vec3,
    /// Direção do alvo para a câmera.
    to_cam: Vec3,
    /// Eixos do mundo nas direções horizontal e vertical da tela (só vistas ortogonais).
    axes: Option<(Axis, Axis)>,
}

fn views() -> [View; 4] {
    let c = Vec3::new(1.0, -1.0, 0.9).normalized();
    let right = Vec3::new(1.0, 1.0, 0.0).normalized();
    let up = c.cross(right).normalized();
    [
        View { right, up, to_cam: c, axes: None },
        View { right: Vec3::new(1.0, 0.0, 0.0), up: Vec3::new(0.0, 0.0, 1.0), to_cam: Vec3::new(0.0, -1.0, 0.0), axes: Some((Axis::X, Axis::Z)) },
        View { right: Vec3::new(0.0, 1.0, 0.0), up: Vec3::new(0.0, 0.0, 1.0), to_cam: Vec3::new(1.0, 0.0, 0.0), axes: Some((Axis::Y, Axis::Z)) },
        View { right: Vec3::new(1.0, 0.0, 0.0), up: Vec3::new(0.0, 1.0, 0.0), to_cam: Vec3::new(0.0, 0.0, 1.0), axes: Some((Axis::X, Axis::Y)) },
    ]
}

/// Texto que explica a imagem para a IA.
pub fn legend(step: f64) -> String {
    format!(
        "The attached image shows 4 orthographic renderings of the CURRENT model in scene coordinates (mm): \
top-left = isometric view from the front-right-top (bed grid at z = 0); \
top-right = front view, looking along +Y (X to the right, Z up); \
bottom-left = right view, looking along -X (Y to the right, Z up); \
bottom-right = top view, looking down (X to the right, Y up). \
Grid lines every {step} mm, labelled in mm; red line = X axis, green = Y axis, blue = Z axis (each drawn through 0). \
Dark lines mark silhouettes and sharp edges; reddish faces are seen from the inside (holes in the mesh)."
    )
}

/// Renderiza as quatro vistas e devolve (PNG, espaçamento da grade em mm).
pub fn views_png(mesh: &Mesh) -> Result<(Vec<u8>, f64)> {
    let b = mesh.bounds();
    let size = b.size();
    let step = grid_step(size.x.max(size.y).max(size.z));
    let mut img = RgbImage::from_pixel((2 * P) as u32, (2 * P) as u32, BG);
    for (k, v) in views().iter().enumerate() {
        let ox = (k % 2) * P;
        let oy = (k / 2) * P;
        render_panel(&mut img, ox, oy, mesh, v, step);
    }
    // Separadores entre os painéis.
    for i in 0..2 * P {
        for d in 0..2 {
            img.put_pixel((P - 1 + d) as u32, i as u32, Rgb([170, 170, 170]));
            img.put_pixel(i as u32, (P - 1 + d) as u32, Rgb([170, 170, 170]));
        }
    }
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    Ok((png, step))
}

/// Espaçamento "redondo" que dá de 4 a 12 linhas na maior dimensão.
fn grid_step(extent: f64) -> f64 {
    for s in [0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0, 200.0, 500.0] {
        if extent / s <= 10.0 {
            return s;
        }
    }
    1000.0
}

struct Panel<'a> {
    img: &'a mut RgbImage,
    ox: usize,
    oy: usize,
}

impl Panel<'_> {
    fn set(&mut self, x: i64, y: i64, c: Rgb<u8>) {
        if x >= 0 && y >= 0 && (x as usize) < P - 1 && (y as usize) < P - 1 {
            self.img.put_pixel((self.ox + x as usize) as u32, (self.oy + y as usize) as u32, c);
        }
    }

    fn line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, c: Rgb<u8>, width: i64) {
        let n = ((x1 - x0).abs().max((y1 - y0).abs()).ceil() as i64).clamp(1, 4 * P as i64);
        for i in 0..=n {
            let t = i as f64 / n as f64;
            let (x, y) = ((x0 + (x1 - x0) * t).round() as i64, (y0 + (y1 - y0) * t).round() as i64);
            for d in 0..width {
                self.set(x + d, y, c);
                self.set(x, y + d, c);
            }
        }
    }

    fn text(&mut self, x: i64, y: i64, s: &str, c: Rgb<u8>) {
        let mut cx = x;
        for ch in s.chars() {
            if let Some(rows) = glyph(ch) {
                for (ry, row) in rows.iter().enumerate() {
                    for (rx, bit) in row.bytes().enumerate() {
                        if bit == b'#' {
                            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                                self.set(cx + rx as i64 * 2 + dx, y + ry as i64 * 2 + dy, c);
                            }
                        }
                    }
                }
            }
            cx += 8;
        }
    }
}

fn fmt_mm(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    if (r - r.round()).abs() < 1e-9 {
        format!("{}", r.round() as i64)
    } else {
        format!("{r:.1}")
    }
}

fn render_panel(img: &mut RgbImage, ox: usize, oy: usize, mesh: &Mesh, v: &View, step: f64) {
    let proj = |p: Vec3| (p.dot(v.right), p.dot(v.up), p.dot(v.to_cam));
    // Enquadramento: extensão projetada da malha (mais a origem, para os eixos aparecerem).
    let (mut min_u, mut max_u, mut min_v, mut max_v) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for t in &mesh.triangles {
        for &i in t {
            let (u, w, _) = proj(mesh.vertices[i as usize]);
            min_u = min_u.min(u);
            max_u = max_u.max(u);
            min_v = min_v.min(w);
            max_v = max_v.max(w);
        }
    }
    let avail_w = P as f64 - MARGIN_L - 16.0;
    let avail_h = P as f64 - MARGIN_B - 16.0;
    let span_u = (max_u - min_u).max(1e-6);
    let span_v = (max_v - min_v).max(1e-6);
    let scale = (avail_w / span_u).min(avail_h / span_v);
    let cx = MARGIN_L + 8.0 + avail_w / 2.0;
    let cy = 8.0 + avail_h / 2.0;
    let (mu, mv) = ((min_u + max_u) / 2.0, (min_v + max_v) / 2.0);
    let to_screen = |u: f64, w: f64| (cx + (u - mu) * scale, cy - (w - mv) * scale);
    let mut panel = Panel { img, ox, oy };

    // Grade e eixos.
    match v.axes {
        Some((ha, va)) => {
            let (u0, u1) = (mu - (cx - MARGIN_L) / scale, mu + (P as f64 - cx) / scale);
            let (v0, v1) = (mv - (P as f64 - MARGIN_B - cy) / scale, mv + cy / scale);
            let label_every = if step * scale >= 34.0 { 1 } else { 2 };
            let mut k = (u0 / step).ceil() as i64;
            while (k as f64) * step <= u1 {
                let u = k as f64 * step;
                let (x, _) = to_screen(u, 0.0);
                let axis = k == 0;
                panel.line(x, 0.0, x, P as f64 - MARGIN_B, if axis { va.color() } else { GRID }, if axis { 2 } else { 1 });
                if k % label_every == 0 {
                    let s = fmt_mm(u);
                    panel.text(x as i64 - (s.len() as i64 * 8) / 2, (P as f64 - MARGIN_B + 5.0) as i64, &s, TEXT);
                }
                k += 1;
            }
            let mut k = (v0 / step).ceil() as i64;
            while (k as f64) * step <= v1 {
                let w = k as f64 * step;
                let (_, y) = to_screen(0.0, w);
                let axis = k == 0;
                if y <= P as f64 - MARGIN_B {
                    panel.line(MARGIN_L, y, P as f64, y, if axis { ha.color() } else { GRID }, if axis { 2 } else { 1 });
                    if k % label_every == 0 {
                        let s = fmt_mm(w);
                        panel.text(MARGIN_L as i64 - 4 - s.len() as i64 * 8, y as i64 - 5, &s, TEXT);
                    }
                }
                k += 1;
            }
        }
        None => {
            // Vista isométrica: grade da mesa em z = 0 cobrindo a base do modelo.
            let b = mesh.bounds();
            let x0 = (b.min.x.min(0.0) / step).floor() * step - step;
            let x1 = (b.max.x.max(0.0) / step).ceil() * step + step;
            let y0 = (b.min.y.min(0.0) / step).floor() * step - step;
            let y1 = (b.max.y.max(0.0) / step).ceil() * step + step;
            let sp = |p: Vec3| {
                let (u, w, _) = proj(p);
                to_screen(u, w)
            };
            let mut x = x0;
            while x <= x1 + 1e-9 {
                let (a, c) = (sp(Vec3::new(x, y0, 0.0)), sp(Vec3::new(x, y1, 0.0)));
                let axis = x.abs() < 1e-9;
                panel.line(a.0, a.1, c.0, c.1, if axis { AXIS_Y } else { GRID }, if axis { 2 } else { 1 });
                x += step;
            }
            let mut y = y0;
            while y <= y1 + 1e-9 {
                let (a, c) = (sp(Vec3::new(x0, y, 0.0)), sp(Vec3::new(x1, y, 0.0)));
                let axis = y.abs() < 1e-9;
                panel.line(a.0, a.1, c.0, c.1, if axis { AXIS_X } else { GRID }, if axis { 2 } else { 1 });
                y += step;
            }
            let (a, c) = (sp(Vec3::default()), sp(Vec3::new(0.0, 0.0, b.max.z.max(step))));
            panel.line(a.0, a.1, c.0, c.1, AXIS_Z, 2);
        }
    }

    // Rasterização com z-buffer; guarda normal e profundidade por pixel para as arestas.
    let n = P * P;
    let mut depth = vec![f64::NEG_INFINITY; n];
    let mut normal = vec![Vec3::default(); n];
    let mut color = vec![BG; n];
    let light = (v.to_cam * 0.8 + v.up * 0.45 - v.right * 0.25).normalized();
    for t in &mesh.triangles {
        let p = [mesh.vertices[t[0] as usize], mesh.vertices[t[1] as usize], mesh.vertices[t[2] as usize]];
        let nrm = (p[1] - p[0]).cross(p[2] - p[0]);
        if nrm.length() < 1e-18 {
            continue;
        }
        let nrm = nrm.normalized();
        let facing = nrm.dot(v.to_cam) >= 0.0;
        let shade = 0.38 + 0.62 * nrm.dot(light).abs();
        let base = if facing { [160.0, 178.0, 198.0] } else { [205.0, 120.0, 110.0] };
        let c = Rgb([(base[0] * shade) as u8, (base[1] * shade) as u8, (base[2] * shade) as u8]);
        let s: Vec<(f64, f64, f64)> = p
            .iter()
            .map(|q| {
                let (u, w, d) = proj(*q);
                let (x, y) = to_screen(u, w);
                (x, y, d)
            })
            .collect();
        let area = (s[1].0 - s[0].0) * (s[2].1 - s[0].1) - (s[2].0 - s[0].0) * (s[1].1 - s[0].1);
        if area.abs() < 1e-12 {
            continue;
        }
        let xmin = s.iter().map(|q| q.0).fold(f64::INFINITY, f64::min).floor().max(0.0) as usize;
        let xmax = s.iter().map(|q| q.0).fold(f64::NEG_INFINITY, f64::max).ceil().min((P - 1) as f64) as i64;
        let ymin = s.iter().map(|q| q.1).fold(f64::INFINITY, f64::min).floor().max(0.0) as usize;
        let ymax = s.iter().map(|q| q.1).fold(f64::NEG_INFINITY, f64::max).ceil().min((P - 1) as f64) as i64;
        if xmax < 0 || ymax < 0 {
            continue;
        }
        for py in ymin..=ymax as usize {
            for px in xmin..=xmax as usize {
                let (x, y) = (px as f64 + 0.5, py as f64 + 0.5);
                let w0 = ((s[1].0 - x) * (s[2].1 - y) - (s[2].0 - x) * (s[1].1 - y)) / area;
                let w1 = ((s[2].0 - x) * (s[0].1 - y) - (s[0].0 - x) * (s[2].1 - y)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                    continue;
                }
                let d = w0 * s[0].2 + w1 * s[1].2 + w2 * s[2].2;
                let i = py * P + px;
                if d > depth[i] {
                    depth[i] = d;
                    normal[i] = nrm;
                    color[i] = c;
                }
            }
        }
    }
    // Arestas: silhueta (vizinho vazio ou salto de profundidade) e quinas (mudança de normal).
    let jump = 6.0 / scale; // ~6 px em mm
    for py in 0..P - 1 {
        for px in 0..P - 1 {
            let i = py * P + px;
            if depth[i] == f64::NEG_INFINITY {
                continue;
            }
            let mut edge = false;
            for j in [i + 1, i + P] {
                let dj = depth[j];
                if dj == f64::NEG_INFINITY || (dj - depth[i]).abs() > jump || normal[i].dot(normal[j]) < 0.82 {
                    edge = true;
                }
            }
            if px == 0 || py == 0 || depth[i - 1] == f64::NEG_INFINITY || depth[i - P] == f64::NEG_INFINITY {
                edge = true;
            }
            panel.set(px as i64, py as i64, if edge { EDGE } else { color[i] });
        }
    }
}

/// Fonte 3×5 para números da grade.
fn glyph(c: char) -> Option<[&'static str; 5]> {
    Some(match c {
        '0' => ["###", "#.#", "#.#", "#.#", "###"],
        '1' => [".#.", "##.", ".#.", ".#.", "###"],
        '2' => ["###", "..#", "###", "#..", "###"],
        '3' => ["###", "..#", "###", "..#", "###"],
        '4' => ["#.#", "#.#", "###", "..#", "..#"],
        '5' => ["###", "#..", "###", "..#", "###"],
        '6' => ["###", "#..", "###", "#.#", "###"],
        '7' => ["###", "..#", ".#.", ".#.", ".#."],
        '8' => ["###", "#.#", "###", "#.#", "###"],
        '9' => ["###", "#.#", "###", "..#", "###"],
        '-' => ["...", "...", "###", "...", "..."],
        '.' => ["...", "...", "...", "...", ".#."],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::primitives::cuboid;

    #[test]
    fn renders_png_with_model_pixels() {
        let mesh = Mesh::from_solid(&cuboid(Vec3::new(40.0, 20.0, 10.0), true));
        let (png, step) = views_png(&mesh).unwrap();
        assert_eq!(step, 5.0);
        let img = image::load_from_memory(&png).unwrap().to_rgb8();
        assert_eq!(img.width() as usize, 2 * P);
        // Algum pixel do painel de topo tem a cor do modelo (azul-acinzentado).
        let model_px = img.pixels().filter(|p| p.0[2] > p.0[0] + 15 && p.0[2] < 220 && p.0[0] > 60).count();
        assert!(model_px > 10_000, "pixels do modelo: {model_px}");
    }
}
