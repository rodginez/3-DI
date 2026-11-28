//! Modelos derivados diretamente dos pixels de uma imagem (sem IA):
//!
//! - **Silhueta**: o contorno da imagem (transparência ou limiar claro/escuro) é extraído
//!   por *marching squares*, simplificado e extrudado. O resultado é uma [`Scene`] comum,
//!   que pode ser renderizada, salva e editada pela IA.
//! - **Relevo / litofania**: a luminância vira espessura numa malha fechada (heightmap).

use crate::geometry::mesh::Mesh;
use crate::geometry::triangulate::{has_self_intersection, signed_area, P2};
use crate::geometry::Vec3;
use crate::scene::{Node, Op, Scene};
use anyhow::{bail, Context, Result};
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView};
use serde::Deserialize;
use std::collections::HashMap;

/// Imagem reduzida a luminância (0 = preto, 1 = branco, já composta sobre branco) e alfa.
struct Raster {
    w: usize,
    h: usize,
    lum: Vec<f64>,
    alpha: Vec<f64>,
    has_alpha: bool,
}

pub fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    image::load_from_memory(bytes).context("não foi possível decodificar a imagem (use PNG, JPEG, GIF ou WEBP)")
}

/// Redimensiona para que o maior lado tenha `side` pixels (amplia imagens pequenas também).
fn raster(img: &DynamicImage, side: u32) -> Raster {
    let (w, h) = img.dimensions();
    let scale = side as f64 / w.max(h).max(1) as f64;
    let nw = ((w as f64 * scale).round() as u32).max(1);
    let nh = ((h as f64 * scale).round() as u32).max(1);
    let rgba = img.resize_exact(nw, nh, FilterType::Triangle).to_rgba8();
    let n = (nw * nh) as usize;
    let mut lum = Vec::with_capacity(n);
    let mut alpha = Vec::with_capacity(n);
    let mut transparent = 0usize;
    for p in rgba.pixels() {
        let [r, g, b, a] = p.0;
        let a = a as f64 / 255.0;
        let l = (0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64) / 255.0;
        lum.push(a * l + (1.0 - a));
        alpha.push(a);
        if a < 0.5 {
            transparent += 1;
        }
    }
    // Só usa a transparência como máscara se uma parte relevante da imagem for transparente.
    let has_alpha = transparent as f64 > n as f64 * 0.01;
    Raster { w: nw as usize, h: nh as usize, lum, alpha, has_alpha }
}

/// Limiar de Otsu sobre a luminância (0..1).
fn otsu(lum: &[f64]) -> f64 {
    let mut hist = [0usize; 256];
    for &l in lum {
        hist[(l * 255.0).round().clamp(0.0, 255.0) as usize] += 1;
    }
    let total = lum.len() as f64;
    let sum_all: f64 = hist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64).sum();
    let (mut w_b, mut sum_b, mut best, mut best_t) = (0.0, 0.0, -1.0, 127usize);
    for (t, &c) in hist.iter().enumerate() {
        w_b += c as f64;
        if w_b == 0.0 {
            continue;
        }
        let w_f = total - w_b;
        if w_f == 0.0 {
            break;
        }
        sum_b += t as f64 * c as f64;
        let m_b = sum_b / w_b;
        let m_f = (sum_all - sum_b) / w_f;
        let between = w_b * w_f * (m_b - m_f).powi(2);
        if between > best {
            best = between;
            best_t = t;
        }
    }
    (best_t as f64 + 0.5) / 255.0
}

// ---------------------------------------------------------------- silhueta

fn d_size() -> f64 {
    60.0
}
fn d_thickness() -> f64 {
    4.0
}

#[derive(Clone, Debug, Deserialize)]
pub struct SilhouetteOptions {
    /// Maior dimensão (X ou Y) da peça, em mm.
    #[serde(default = "d_size")]
    pub size: f64,
    /// Espessura da extrusão, em mm.
    #[serde(default = "d_thickness")]
    pub thickness: f64,
    /// Limiar de luminância 0–255 (None = automático/Otsu). Ignorado se a imagem tiver transparência.
    #[serde(default)]
    pub threshold: Option<f64>,
    /// Inverte o que é cheio e vazio.
    #[serde(default)]
    pub invert: bool,
}

impl Default for SilhouetteOptions {
    fn default() -> Self {
        Self { size: d_size(), thickness: d_thickness(), threshold: None, invert: false }
    }
}

/// Resolução de trabalho para extrair contornos.
const SILHOUETTE_SIDE: u32 = 512;
const MAX_LOOPS: usize = 400;
const MAX_POINTS_PER_LOOP: usize = 400;

/// Extrai os contornos fechados de um campo escalar (cheio onde `v > 0`), em coordenadas
/// de grade com borda vazia. Retorna laços de pontos (x, y) com y para baixo.
fn marching_squares(v: &[f64], w: usize, h: usize) -> Vec<Vec<P2>> {
    // Grade com 1 célula de borda vazia em volta, para que todos os contornos fechem.
    let (gw, gh) = (w + 2, h + 2);
    let at = |x: usize, y: usize| -> f64 {
        if x == 0 || y == 0 || x == gw - 1 || y == gh - 1 {
            -1.0
        } else {
            let val = v[(y - 1) * w + (x - 1)];
            if val == 0.0 { -1e-9 } else { val }
        }
    };
    // Chaves de aresta: (x, y, 0) horizontal (x,y)-(x+1,y); (x, y, 1) vertical (x,y)-(x,y+1).
    type Key = (usize, usize, u8);
    let point = |k: Key| -> P2 {
        let (x, y, dir) = k;
        let (va, vb) = if dir == 0 { (at(x, y), at(x + 1, y)) } else { (at(x, y), at(x, y + 1)) };
        let t = (va / (va - vb)).clamp(0.0, 1.0);
        if dir == 0 { [x as f64 + t, y as f64] } else { [x as f64, y as f64 + t] }
    };
    let mut adj: HashMap<Key, Vec<Key>> = HashMap::new();
    let mut link = |a: Key, b: Key| {
        adj.entry(a).or_default().push(b);
        adj.entry(b).or_default().push(a);
    };
    for y in 0..gh - 1 {
        for x in 0..gw - 1 {
            let (a, b, c, d) = (at(x, y) > 0.0, at(x + 1, y) > 0.0, at(x + 1, y + 1) > 0.0, at(x, y + 1) > 0.0);
            let (t, r, bo, l) = ((x, y, 0u8), (x + 1, y, 1u8), (x, y + 1, 0u8), (x, y, 1u8));
            let crossings: Vec<Key> = [(a != b, t), (b != c, r), (c != d, bo), (d != a, l)]
                .iter()
                .filter(|(cross, _)| *cross)
                .map(|(_, k)| *k)
                .collect();
            match crossings.len() {
                2 => link(crossings[0], crossings[1]),
                4 => {
                    let center = (at(x, y) + at(x + 1, y) + at(x + 1, y + 1) + at(x, y + 1)) / 4.0 > 0.0;
                    // a e c cheios (ou b e d): decide pela média do centro.
                    let ac_solid = a;
                    if ac_solid == center {
                        // separa os cantos b e d
                        link(t, r);
                        link(l, bo);
                    } else {
                        // separa os cantos a e c
                        link(t, l);
                        link(r, bo);
                    }
                }
                _ => {}
            }
        }
    }
    // Percorre os laços.
    let mut loops = Vec::new();
    let mut visited: std::collections::HashSet<Key> = std::collections::HashSet::new();
    let keys: Vec<Key> = adj.keys().copied().collect();
    for start in keys {
        if visited.contains(&start) {
            continue;
        }
        let mut lp = Vec::new();
        let mut prev: Option<Key> = None;
        let mut cur = start;
        loop {
            visited.insert(cur);
            lp.push(point(cur));
            let next = adj[&cur].iter().copied().find(|n| Some(*n) != prev && !visited.contains(n));
            match next {
                Some(n) => {
                    prev = Some(cur);
                    cur = n;
                }
                None => break,
            }
        }
        if lp.len() >= 3 {
            loops.push(lp);
        }
    }
    loops
}

fn perp_dist(p: P2, a: P2, b: P2) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-12 {
        return ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt();
    }
    ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx).abs() / len
}

/// Douglas–Peucker para polilinha aberta.
fn dp_open(pts: &[P2], tol: f64) -> Vec<P2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((s, e)) = stack.pop() {
        let (mut best, mut idx) = (0.0, 0);
        for i in s + 1..e {
            let d = perp_dist(pts[i], pts[s], pts[e]);
            if d > best {
                best = d;
                idx = i;
            }
        }
        if best > tol {
            keep[idx] = true;
            stack.push((s, idx));
            stack.push((idx, e));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// Douglas–Peucker para laço fechado (divide no ponto mais distante do primeiro).
fn dp_closed(pts: &[P2], tol: f64) -> Vec<P2> {
    let n = pts.len();
    let far = (1..n)
        .max_by(|&i, &j| {
            let di = (pts[i][0] - pts[0][0]).powi(2) + (pts[i][1] - pts[0][1]).powi(2);
            let dj = (pts[j][0] - pts[0][0]).powi(2) + (pts[j][1] - pts[0][1]).powi(2);
            di.total_cmp(&dj)
        })
        .unwrap_or(n / 2);
    let mut a = dp_open(&pts[..=far], tol);
    let mut second: Vec<P2> = pts[far..].to_vec();
    second.push(pts[0]);
    let b = dp_open(&second, tol);
    a.pop(); // `far` repetido
    a.extend_from_slice(&b[..b.len() - 1]); // sem repetir o primeiro
    a
}

fn point_in_polygon(p: P2, poly: &[P2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    inside
}

fn simplify_loop(lp: &[P2], base_tol: f64) -> Option<Vec<P2>> {
    let mut tol = base_tol;
    // Aumenta a tolerância até caber no limite de pontos...
    let mut s = dp_closed(lp, tol);
    while s.len() > MAX_POINTS_PER_LOOP {
        tol *= 1.5;
        s = dp_closed(lp, tol);
    }
    // ...e diminui se a simplificação criar auto-interseção.
    for _ in 0..4 {
        if s.len() >= 3 && !has_self_intersection(&s) && signed_area(&s).abs() > 1e-6 {
            return Some(s);
        }
        tol /= 2.0;
        s = dp_closed(lp, tol);
    }
    None
}

fn node(id: String, op: Op, dims: Vec<f64>, points: Vec<[f64; 2]>, children: Vec<String>, translate: [f64; 3]) -> Node {
    Node { id, op, dims, points, children, center: false, translate, rotate: [0.0; 3], scale: [1.0; 3], mesh: String::new() }
}

/// Gera uma cena com a silhueta da imagem extrudada. `name` vira o nome do modelo.
pub fn silhouette_scene(img: &DynamicImage, name: &str, opts: &SilhouetteOptions) -> Result<(Scene, Vec<String>)> {
    if !(opts.size > 0.0 && opts.thickness > 0.0) {
        bail!("tamanho e espessura devem ser maiores que zero");
    }
    let r = raster(img, SILHOUETTE_SIDE);
    let mut warnings = Vec::new();
    let field: Vec<f64> = if r.has_alpha {
        warnings.push("usando a transparência da imagem como contorno".to_string());
        r.alpha.iter().map(|a| a - 0.5).collect()
    } else {
        let t = opts.threshold.map(|t| t / 255.0).unwrap_or_else(|| otsu(&r.lum));
        // Escuro = cheio (logo escuro em fundo claro).
        r.lum.iter().map(|l| t - l).collect()
    };
    let field: Vec<f64> = if opts.invert { field.into_iter().map(|v| -v).collect() } else { field };

    let mut loops = marching_squares(&field, r.w, r.h);
    if loops.is_empty() {
        bail!("nenhum contorno encontrado na imagem; ajuste o limiar ou use \"inverter\"");
    }
    // Descarta ruído (laços muito pequenos) e limita a quantidade.
    let min_area = 6.0; // px²
    loops.retain(|l| signed_area(l).abs() >= min_area);
    loops.sort_by(|a, b| signed_area(b).abs().total_cmp(&signed_area(a).abs()));
    if loops.len() > MAX_LOOPS {
        warnings.push(format!("imagem com muitos detalhes: mantidos os {MAX_LOOPS} maiores contornos de {}", loops.len()));
        loops.truncate(MAX_LOOPS);
    }
    if loops.is_empty() {
        bail!("os contornos encontrados são pequenos demais; use uma imagem mais nítida ou ajuste o limiar");
    }
    // Profundidade de aninhamento: par = contorno externo (cheio), ímpar = furo.
    let depth: Vec<usize> = (0..loops.len())
        .map(|i| (0..loops.len()).filter(|&j| j != i && point_in_polygon(loops[i][0], &loops[j])).count())
        .collect();
    // Detecta silhueta que cobre a imagem toda (fundo foi tomado como cheio).
    let outer_area: f64 = loops.iter().zip(&depth).filter(|(_, d)| **d == 0).map(|(l, _)| signed_area(l).abs()).sum();
    if outer_area > 0.97 * (r.w * r.h) as f64 && !r.has_alpha {
        warnings.push("o contorno ocupa a imagem inteira; talvez seja preciso marcar \"inverter\"".to_string());
    }

    // Simplifica e converte para mm (y para cima).
    let simplified: Vec<Option<Vec<P2>>> = loops.iter().map(|l| simplify_loop(l, 0.35)).collect();
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for p in simplified.iter().flatten().flatten() {
        min = [min[0].min(p[0]), min[1].min(p[1])];
        max = [max[0].max(p[0]), max[1].max(p[1])];
    }
    let span = (max[0] - min[0]).max(max[1] - min[1]);
    if span.is_nan() || span <= 0.0 {
        bail!("contorno degenerado");
    }
    let k = opts.size / span;
    let to_mm = |p: &P2| -> [f64; 2] {
        let x = (p[0] - min[0]) * k;
        let y = (max[1] - p[1]) * k;
        [(x * 1000.0).round() / 1000.0, (y * 1000.0).round() / 1000.0]
    };

    let mut nodes = Vec::new();
    let mut pieces = Vec::new();
    let mut skipped = 0;
    let t = opts.thickness;
    for (i, s) in simplified.iter().enumerate() {
        if depth[i] % 2 != 0 {
            continue;
        }
        let Some(outer) = s else {
            skipped += 1;
            continue;
        };
        let outer_id = format!("contorno_{}", pieces.len() + 1);
        nodes.push(node(outer_id.clone(), Op::Extrude, vec![t], outer.iter().map(to_mm).collect(), vec![], [0.0; 3]));
        // Furos cujo pai imediato é este contorno.
        let mut cutters = Vec::new();
        for (j, hs) in simplified.iter().enumerate() {
            if depth[j] != depth[i] + 1 || !point_in_polygon(loops[j][0], &loops[i]) {
                continue;
            }
            let Some(hole) = hs else {
                skipped += 1;
                continue;
            };
            let id = format!("{outer_id}_vazado_{}", cutters.len() + 1);
            nodes.push(node(id.clone(), Op::Extrude, vec![t + 2.0], hole.iter().map(to_mm).collect(), vec![], [0.0, 0.0, -1.0]));
            cutters.push(id);
        }
        if cutters.is_empty() {
            pieces.push(outer_id);
        } else {
            let id = format!("peca_{}", pieces.len() + 1);
            let mut children = vec![outer_id];
            children.extend(cutters);
            nodes.push(node(id.clone(), Op::Difference, vec![], vec![], children, [0.0; 3]));
            pieces.push(id);
        }
    }
    if skipped > 0 {
        warnings.push(format!("{skipped} contorno(s) muito irregulares foram ignorados"));
    }
    if pieces.is_empty() {
        bail!("não foi possível gerar contornos válidos a partir da imagem");
    }
    let root = if pieces.len() == 1 {
        pieces[0].clone()
    } else {
        nodes.push(node("silhueta".into(), Op::Union, vec![], vec![], pieces.clone(), [0.0; 3]));
        "silhueta".into()
    };
    let w_mm = (max[0] - min[0]) * k;
    let h_mm = (max[1] - min[1]) * k;
    let scene = Scene {
        name: format!("{}_silhueta", crate::output::sanitize(name)),
        description: format!(
            "Silhueta extrudada da imagem \"{name}\": {w_mm:.1} × {h_mm:.1} mm, espessura {t:.1} mm ({} parte(s)).",
            pieces.len()
        ),
        root,
        nodes,
        sources: Default::default(),
    };
    Ok((scene, warnings))
}

// ---------------------------------------------------------------- relevo / litofania

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ReliefKind {
    /// Escuro = mais grosso (para ver contra a luz).
    Lithophane,
    /// Claro = mais alto.
    Relief,
}

fn d_relief_size() -> f64 {
    100.0
}
fn d_min() -> f64 {
    0.8
}
fn d_max() -> f64 {
    3.0
}
fn d_border() -> f64 {
    3.0
}
fn d_res() -> f64 {
    0.3
}
fn d_kind() -> ReliefKind {
    ReliefKind::Lithophane
}

#[derive(Clone, Debug, Deserialize)]
pub struct ReliefOptions {
    #[serde(default = "d_kind")]
    pub kind: ReliefKind,
    /// Maior lado da imagem (sem a borda), em mm.
    #[serde(default = "d_relief_size")]
    pub size: f64,
    /// Espessura mínima e máxima, em mm.
    #[serde(default = "d_min")]
    pub min: f64,
    #[serde(default = "d_max")]
    pub max: f64,
    /// Largura da moldura (espessura máxima) em volta, em mm. 0 = sem moldura.
    #[serde(default = "d_border")]
    pub border: f64,
    /// Tamanho de cada pixel da malha, em mm.
    #[serde(default = "d_res")]
    pub resolution: f64,
    #[serde(default)]
    pub invert: bool,
}

impl Default for ReliefOptions {
    fn default() -> Self {
        Self {
            kind: d_kind(),
            size: d_relief_size(),
            min: d_min(),
            max: d_max(),
            border: d_border(),
            resolution: d_res(),
            invert: false,
        }
    }
}

const MAX_RELIEF_SIDE: u32 = 700;

/// Gera a malha fechada do relevo/litofania. Retorna (malha, nome, descrição, avisos).
pub fn relief_mesh(img: &DynamicImage, name: &str, opts: &ReliefOptions) -> Result<(Mesh, String, String, Vec<String>)> {
    if !(opts.size > 0.0 && opts.min > 0.0 && opts.max > opts.min && opts.border >= 0.0 && opts.resolution > 0.0) {
        bail!("parâmetros inválidos: é preciso tamanho > 0, 0 < mínima < máxima, borda ≥ 0 e resolução > 0");
    }
    let mut warnings = Vec::new();
    let mut side = (opts.size / opts.resolution).round() as u32;
    if side > MAX_RELIEF_SIDE {
        warnings.push(format!(
            "resolução limitada a {MAX_RELIEF_SIDE} pixels no maior lado ({:.2} mm/pixel)",
            opts.size / MAX_RELIEF_SIDE as f64
        ));
        side = MAX_RELIEF_SIDE;
    }
    let side = side.max(16);
    let r = raster(img, side);
    // O maior lado da imagem (de centro a centro dos pixels extremos) mede exatamente `size`.
    let res = opts.size / (r.w.max(r.h) - 1).max(1) as f64;
    let b = (opts.border / res).round() as usize;
    let (nx, ny) = (r.w + 2 * b, r.h + 2 * b);

    // Espessura por ponto da grade.
    let mut hgt = vec![opts.max; nx * ny];
    for y in 0..r.h {
        for x in 0..r.w {
            let l = r.lum[y * r.w + x];
            let mut f = match opts.kind {
                ReliefKind::Lithophane => 1.0 - l,
                ReliefKind::Relief => l,
            };
            if opts.invert {
                f = 1.0 - f;
            }
            hgt[(y + b) * nx + (x + b)] = opts.min + (opts.max - opts.min) * f;
        }
    }

    let mut mesh = Mesh::default();
    let top = |i: usize, j: usize| (j * nx + i) as u32;
    for j in 0..ny {
        for i in 0..nx {
            mesh.vertices.push(Vec3::new(i as f64 * res, (ny - 1 - j) as f64 * res, hgt[j * nx + i]));
        }
    }
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let (a, bb, c, d) = (top(i, j), top(i + 1, j), top(i + 1, j + 1), top(i, j + 1));
            mesh.triangles.push([a, d, c]);
            mesh.triangles.push([a, c, bb]);
        }
    }
    // Contorno em sentido anti-horário visto de cima.
    let mut ring: Vec<(usize, usize)> = Vec::new();
    for i in 0..nx - 1 {
        ring.push((i, ny - 1));
    }
    for j in (1..ny).rev() {
        ring.push((nx - 1, j));
    }
    for i in (1..nx).rev() {
        ring.push((i, 0));
    }
    for j in 0..ny - 1 {
        ring.push((0, j));
    }
    let base = mesh.vertices.len() as u32;
    for &(i, j) in &ring {
        mesh.vertices.push(Vec3::new(i as f64 * res, (ny - 1 - j) as f64 * res, 0.0));
    }
    let center = mesh.vertices.len() as u32;
    mesh.vertices.push(Vec3::new((nx - 1) as f64 * res / 2.0, (ny - 1) as f64 * res / 2.0, 0.0));
    let n = ring.len();
    for k in 0..n {
        let k2 = (k + 1) % n;
        let (bp, bq) = (base + k as u32, base + k2 as u32);
        let (tp, tq) = (top(ring[k].0, ring[k].1), top(ring[k2].0, ring[k2].1));
        mesh.triangles.push([bp, bq, tq]);
        mesh.triangles.push([bp, tq, tp]);
        mesh.triangles.push([center, bq, bp]);
    }

    let kind = match opts.kind {
        ReliefKind::Lithophane => "Litofania",
        ReliefKind::Relief => "Relevo",
    };
    let model_name = format!(
        "{}_{}",
        crate::output::sanitize(name),
        if opts.kind == ReliefKind::Lithophane { "litofania" } else { "relevo" }
    );
    let description = format!(
        "{kind} da imagem \"{name}\": {:.1} × {:.1} mm, espessura {:.1}–{:.1} mm{}.",
        (nx - 1) as f64 * res,
        (ny - 1) as f64 * res,
        opts.min,
        opts.max,
        if b > 0 { format!(", moldura de {:.1} mm", opts.border) } else { String::new() }
    );
    if opts.kind == ReliefKind::Lithophane {
        warnings.push("litofania: imprima em filamento branco, preenchimento 100% e, de preferência, na vertical".into());
    }
    Ok((mesh, model_name, description, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    /// Quadrado preto de 60 px com furo branco de 20 px, em fundo branco.
    fn square_with_hole() -> DynamicImage {
        let mut img = RgbaImage::from_pixel(100, 100, Rgba([255, 255, 255, 255]));
        for y in 20..80 {
            for x in 20..80 {
                if !(40..60).contains(&x) || !(40..60).contains(&y) {
                    img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
                }
            }
        }
        DynamicImage::ImageRgba8(img)
    }

    #[test]
    fn silhouette_with_hole() {
        let opts = SilhouetteOptions { size: 30.0, thickness: 3.0, ..Default::default() };
        let (scene, _) = silhouette_scene(&square_with_hole(), "teste", &opts).unwrap();
        assert!(scene.validate().errors.is_empty(), "{:?}", scene.validate().errors);
        let mesh = Mesh::from_solid(&scene.evaluate(32, &Default::default()).unwrap());
        let rep = mesh.report();
        // 30×30 mm com furo de 10×10 → (900 − 100) × 3 = 2400 mm³
        assert!((rep.volume - 2400.0).abs() / 2400.0 < 0.03, "volume {}", rep.volume);
        assert!((rep.size.x - 30.0).abs() < 0.5 && (rep.size.z - 3.0).abs() < 1e-6);
        assert_eq!(rep.open_edges, 0);
    }

    #[test]
    fn silhouette_from_alpha() {
        let mut img = RgbaImage::from_pixel(50, 50, Rgba([255, 255, 255, 0]));
        for y in 10..40 {
            for x in 10..40 {
                img.put_pixel(x, y, Rgba([255, 255, 255, 255])); // branco opaco em fundo transparente
            }
        }
        let (scene, warnings) = silhouette_scene(&DynamicImage::ImageRgba8(img), "a", &SilhouetteOptions::default()).unwrap();
        assert!(warnings.iter().any(|w| w.contains("transparência")));
        assert_eq!(scene.nodes.len(), 1);
    }

    #[test]
    fn relief_is_closed() {
        let opts = ReliefOptions { size: 40.0, resolution: 1.0, ..Default::default() };
        let (mesh, name, _, _) = relief_mesh(&square_with_hole(), "foto", &opts).unwrap();
        let rep = mesh.report();
        assert_eq!(rep.open_edges, 0);
        assert!(rep.volume > 40.0 * 40.0 * opts.min);
        assert!((rep.size.z - opts.max).abs() < 1e-9);
        assert!(name.ends_with("_litofania"));
    }
}
