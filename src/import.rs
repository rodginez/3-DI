//! Leitura de modelos existentes: STL (binário e ASCII) e 3MF (incluindo projetos do
//! Bambu Studio, com componentes em arquivos separados e transformações).

use crate::geometry::mesh::Mesh;
use crate::geometry::Vec3;
use anyhow::{anyhow, bail, Context, Result};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;

/// Limite de triângulos aceitos na importação.
pub const MAX_TRIANGLES: usize = 3_000_000;
/// Limite de bytes descompactados por arquivo dentro de um 3MF.
const MAX_ENTRY_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelFormat {
    Stl,
    ThreeMf,
}

impl ModelFormat {
    pub fn from_name(name: &str) -> Option<ModelFormat> {
        let lower = name.to_lowercase();
        if lower.ends_with(".stl") {
            Some(ModelFormat::Stl)
        } else if lower.ends_with(".3mf") {
            Some(ModelFormat::ThreeMf)
        } else {
            None
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            ModelFormat::Stl => "stl",
            ModelFormat::ThreeMf => "3mf",
        }
    }
}

/// Modelo lido de um arquivo.
pub struct Imported {
    pub mesh: Mesh,
    /// Quantos objetos/itens foram combinados.
    pub objects: usize,
    pub warnings: Vec<String>,
}

pub fn is_model_file(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).and_then(ModelFormat::from_name).is_some()
}

pub fn load_path(path: &Path) -> Result<Imported> {
    let bytes = std::fs::read(path).with_context(|| format!("lendo {}", path.display()))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    load_bytes(&bytes, name).with_context(|| format!("arquivo {}", path.display()))
}

/// Lê STL ou 3MF. O formato é detectado pelo conteúdo (ZIP = 3MF), com a extensão como apoio.
pub fn load_bytes(bytes: &[u8], file_name: &str) -> Result<Imported> {
    let format = if bytes.starts_with(b"PK\x03\x04") {
        ModelFormat::ThreeMf
    } else {
        match ModelFormat::from_name(file_name) {
            Some(ModelFormat::ThreeMf) => bail!("o arquivo .3mf não é um pacote ZIP válido"),
            _ => ModelFormat::Stl,
        }
    };
    let (tris, objects, mut warnings) = match format {
        ModelFormat::Stl => (read_stl(bytes)?, 1, Vec::new()),
        ModelFormat::ThreeMf => read_3mf(bytes)?,
    };
    if tris.is_empty() {
        bail!("o arquivo não contém triângulos");
    }
    let mut mesh = Mesh::from_triangle_soup(tris);
    mesh.compact();
    if mesh.triangles.is_empty() {
        bail!("o arquivo só contém triângulos degenerados");
    }
    // Alguns exportadores gravam os triângulos com orientação invertida.
    if mesh.volume() < 0.0 {
        mesh.flip();
        warnings.push("as normais do arquivo estavam invertidas e foram corrigidas".into());
    }
    let size = mesh.bounds().size();
    if size.x.max(size.y).max(size.z) < 5.0 {
        warnings.push(format!(
            "o modelo é muito pequeno ({:.2} × {:.2} × {:.2} mm); se o arquivo estiver em polegadas ou metros, peça para escalá-lo (ex.: \"escale 25,4×\")",
            size.x, size.y, size.z
        ));
    }
    Ok(Imported { mesh, objects, warnings })
}

// ---------------------------------------------------------------- STL

fn read_stl(bytes: &[u8]) -> Result<Vec<[Vec3; 3]>> {
    if bytes.len() >= 84 {
        let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        let expected = 84usize.checked_add(n.checked_mul(50).unwrap_or(usize::MAX)).unwrap_or(usize::MAX);
        let looks_ascii = bytes.trim_ascii_start().starts_with(b"solid") && bytes.windows(5).take(4096).any(|w| w == b"facet");
        if expected == bytes.len() || (!looks_ascii && expected <= bytes.len() && n > 0) {
            return read_stl_binary(bytes, n);
        }
    }
    read_stl_ascii(bytes)
}

fn read_stl_binary(bytes: &[u8], n: usize) -> Result<Vec<[Vec3; 3]>> {
    if n > MAX_TRIANGLES {
        bail!("o STL tem {n} triângulos (máximo {MAX_TRIANGLES})");
    }
    let f = |o: usize| f32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) as f64;
    let mut tris = Vec::with_capacity(n);
    for i in 0..n {
        let base = 84 + i * 50 + 12; // pula a normal
        let v = |k: usize| Vec3::new(f(base + k * 12), f(base + k * 12 + 4), f(base + k * 12 + 8));
        let t = [v(0), v(1), v(2)];
        if t.iter().all(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite()) {
            tris.push(t);
        }
    }
    Ok(tris)
}

fn read_stl_ascii(bytes: &[u8]) -> Result<Vec<[Vec3; 3]>> {
    let text = std::str::from_utf8(bytes).map_err(|_| anyhow!("não é um STL válido (nem binário nem texto)"))?;
    let mut tokens = text.split_ascii_whitespace();
    let mut tris = Vec::new();
    let mut cur: Vec<Vec3> = Vec::with_capacity(3);
    while let Some(tok) = tokens.next() {
        if !tok.eq_ignore_ascii_case("vertex") {
            if tok.eq_ignore_ascii_case("endfacet") {
                cur.clear();
            }
            continue;
        }
        let mut num = || -> Result<f64> {
            let t = tokens.next().ok_or_else(|| anyhow!("STL truncado"))?;
            t.parse::<f64>().map_err(|_| anyhow!("número inválido no STL: {t:?}"))
        };
        cur.push(Vec3::new(num()?, num()?, num()?));
        if cur.len() == 3 {
            tris.push([cur[0], cur[1], cur[2]]);
            cur.clear();
            if tris.len() > MAX_TRIANGLES {
                bail!("o STL tem mais de {MAX_TRIANGLES} triângulos");
            }
        }
    }
    if tris.is_empty() {
        bail!("não é um STL válido: nenhum triângulo encontrado");
    }
    Ok(tris)
}

// ---------------------------------------------------------------- 3MF

/// Transformação afim no formato do 3MF: p' = A·p + t.
#[derive(Clone, Copy, Debug)]
struct Affine {
    a: [[f64; 3]; 3],
    t: [f64; 3],
}

impl Affine {
    const IDENTITY: Affine = Affine { a: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], t: [0.0; 3] };

    /// "m00 m01 m02 m10 m11 m12 m20 m21 m22 m30 m31 m32" (vetor-linha: p' = p·M).
    fn parse(s: &str) -> Result<Affine> {
        let v: Vec<f64> = s.split_ascii_whitespace().map(|x| x.parse::<f64>()).collect::<Result<_, _>>().map_err(|_| anyhow!("transformação inválida: {s:?}"))?;
        if v.len() != 12 || v.iter().any(|x| !x.is_finite()) {
            bail!("transformação inválida: {s:?}");
        }
        Ok(Affine { a: [[v[0], v[3], v[6]], [v[1], v[4], v[7]], [v[2], v[5], v[8]]], t: [v[9], v[10], v[11]] })
    }

    fn apply(&self, p: Vec3) -> Vec3 {
        let a = &self.a;
        Vec3::new(
            a[0][0] * p.x + a[0][1] * p.y + a[0][2] * p.z + self.t[0],
            a[1][0] * p.x + a[1][1] * p.y + a[1][2] * p.z + self.t[1],
            a[2][0] * p.x + a[2][1] * p.y + a[2][2] * p.z + self.t[2],
        )
    }

    /// `self` aplicada depois de `inner`.
    fn after(&self, inner: &Affine) -> Affine {
        let mut a = [[0.0; 3]; 3];
        for (r, row) in a.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell = (0..3).map(|k| self.a[r][k] * inner.a[k][c]).sum();
            }
        }
        let t = self.apply(Vec3::new(inner.t[0], inner.t[1], inner.t[2]));
        Affine { a, t: [t.x, t.y, t.z] }
    }

    fn determinant(&self) -> f64 {
        let a = &self.a;
        a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])
    }
}

struct Component {
    object: u32,
    path: Option<String>,
    transform: Affine,
}

enum ObjectKind {
    Mesh { vertices: Vec<Vec3>, triangles: Vec<[u32; 3]> },
    Components(Vec<Component>),
}

struct Object {
    kind: ObjectKind,
    printable: bool,
}

struct ModelPart {
    unit_scale: f64,
    objects: HashMap<u32, Object>,
    build: Vec<(u32, Option<String>, Affine)>,
}

fn entry_name(path: &str) -> String {
    path.trim_start_matches('/').to_string()
}

fn read_entry(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Vec<u8>> {
    // Nomes no ZIP são sensíveis a maiúsculas; o 3MF não. Tenta exato e depois ignorando o caso.
    let actual = if zip.index_for_name(name).is_some() {
        name.to_string()
    } else {
        zip.file_names().find(|n| n.eq_ignore_ascii_case(name)).map(str::to_string).ok_or_else(|| anyhow!("o 3MF não contém {name}"))?
    };
    let entry = zip.by_name(&actual)?;
    let mut out = Vec::new();
    entry.take(MAX_ENTRY_BYTES + 1).read_to_end(&mut out)?;
    if out.len() as u64 > MAX_ENTRY_BYTES {
        bail!("{name} é grande demais");
    }
    Ok(out)
}

fn read_3mf(bytes: &[u8]) -> Result<(Vec<[Vec3; 3]>, usize, Vec<String>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).context("o arquivo 3MF não é um ZIP válido")?;
    let root = root_model_path(&mut zip).unwrap_or_else(|| "3D/3dmodel.model".to_string());
    let mut parts: HashMap<String, ModelPart> = HashMap::new();
    let root_part = parse_model(&read_entry(&mut zip, &root)?).with_context(|| format!("lendo {root}"))?;
    let unit = root_part.unit_scale;
    let mut items = root_part.build.clone();
    if items.is_empty() {
        // Sem <build>: usa todos os objetos de malha.
        let mut ids: Vec<u32> = root_part.objects.keys().copied().collect();
        ids.sort_unstable();
        items = ids.into_iter().map(|id| (id, None, Affine::IDENTITY)).collect();
    }
    parts.insert(root.clone(), root_part);

    let mut warnings = Vec::new();
    let mut tris = Vec::new();
    let mut skipped = 0usize;
    for (id, path, transform) in &items {
        let part = path.as_deref().map(entry_name).unwrap_or_else(|| root.clone());
        collect(&mut zip, &mut parts, &part, *id, transform, 0, &mut tris, &mut skipped)?;
    }
    if skipped > 0 {
        warnings.push(format!("{skipped} objeto(s) marcado(s) como não imprimível(is) foram ignorados"));
    }
    if (unit - 1.0).abs() > 1e-12 {
        for t in &mut tris {
            for v in t.iter_mut() {
                *v = *v * unit;
            }
        }
        warnings.push(format!("unidades do 3MF convertidas para milímetros (×{unit})"));
    }
    if items.len() > 1 {
        warnings.push(format!(
            "o 3MF tem {} objetos; eles foram combinados num só modelo (cores, materiais e configurações de impressão não são importados)",
            items.len()
        ));
    } else {
        warnings.push("cores, materiais e configurações de impressão do 3MF não são importados".into());
    }
    Ok((tris, items.len(), warnings))
}

/// Caminho do modelo principal, indicado em `_rels/.rels`.
fn root_model_path(zip: &mut zip::ZipArchive<Cursor<&[u8]>>) -> Option<String> {
    let rels = read_entry(zip, "_rels/.rels").ok()?;
    let mut reader = Reader::from_reader(rels.as_slice());
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).ok()? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"Relationship" => {
                let ty = attr(&e, b"Type").unwrap_or_default();
                if ty.ends_with("/3dmodel") {
                    return attr(&e, b"Target").map(|t| entry_name(&t));
                }
            }
            Event::Eof => return None,
            _ => {}
        }
        buf.clear();
    }
}

/// Valor de um atributo pelo nome local (ignora prefixos de namespace como `p:`).
fn attr(e: &BytesStart, name: &[u8]) -> Option<String> {
    e.attributes().flatten().find(|a| a.key.local_name().as_ref() == name).map(|a| String::from_utf8_lossy(&a.value).into_owned())
}

fn num_attr(e: &BytesStart, name: &[u8]) -> Result<f64> {
    let s = attr(e, name).ok_or_else(|| anyhow!("atributo {} ausente", String::from_utf8_lossy(name)))?;
    let v: f64 = s.trim().parse().map_err(|_| anyhow!("número inválido: {s:?}"))?;
    if !v.is_finite() {
        bail!("número inválido: {s:?}");
    }
    Ok(v)
}

/// Objeto em leitura.
struct Pending {
    id: u32,
    printable: bool,
    vertices: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    components: Vec<Component>,
}

fn parse_model(xml: &[u8]) -> Result<ModelPart> {
    let mut reader = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut part = ModelPart { unit_scale: 1.0, objects: HashMap::new(), build: Vec::new() };
    let mut cur: Option<Pending> = None;
    let mut total_tris = 0usize;
    loop {
        let ev = reader.read_event_into(&mut buf).map_err(|e| anyhow!("XML inválido: {e}"))?;
        match &ev {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"model" => {
                    part.unit_scale = match attr(e, b"unit").as_deref().unwrap_or("millimeter") {
                        "micron" => 0.001,
                        "millimeter" => 1.0,
                        "centimeter" => 10.0,
                        "inch" => 25.4,
                        "foot" => 304.8,
                        "meter" => 1000.0,
                        other => bail!("unidade desconhecida no 3MF: {other}"),
                    };
                }
                b"object" => {
                    let id: u32 = attr(e, b"id").and_then(|s| s.parse().ok()).ok_or_else(|| anyhow!("objeto sem id"))?;
                    let ty = attr(e, b"type").unwrap_or_else(|| "model".into());
                    let printable = matches!(ty.as_str(), "model" | "solidsupport");
                    cur = Some(Pending { id, printable, vertices: Vec::new(), triangles: Vec::new(), components: Vec::new() });
                    if matches!(ev, Event::Empty(_)) {
                        cur = None;
                    }
                }
                b"vertex" => {
                    if let Some(o) = cur.as_mut() {
                        o.vertices.push(Vec3::new(num_attr(e, b"x")?, num_attr(e, b"y")?, num_attr(e, b"z")?));
                    }
                }
                b"triangle" => {
                    if let Some(o) = cur.as_mut() {
                        let idx = |n: &[u8]| -> Result<u32> {
                            attr(e, n).and_then(|s| s.trim().parse().ok()).ok_or_else(|| anyhow!("triângulo com índice inválido"))
                        };
                        o.triangles.push([idx(b"v1")?, idx(b"v2")?, idx(b"v3")?]);
                        total_tris += 1;
                        if total_tris > MAX_TRIANGLES {
                            bail!("o 3MF tem mais de {MAX_TRIANGLES} triângulos");
                        }
                    }
                }
                b"component" => {
                    if let Some(o) = cur.as_mut() {
                        let object = attr(e, b"objectid").and_then(|s| s.parse().ok()).ok_or_else(|| anyhow!("componente sem objectid"))?;
                        let transform = match attr(e, b"transform") {
                            Some(t) => Affine::parse(&t)?,
                            None => Affine::IDENTITY,
                        };
                        o.components.push(Component { object, path: attr(e, b"path"), transform });
                    }
                }
                b"item" => {
                    let object = attr(e, b"objectid").and_then(|s| s.parse().ok()).ok_or_else(|| anyhow!("item sem objectid"))?;
                    let transform = match attr(e, b"transform") {
                        Some(t) => Affine::parse(&t)?,
                        None => Affine::IDENTITY,
                    };
                    if attr(e, b"printable").as_deref() != Some("0") {
                        part.build.push((object, attr(e, b"path"), transform));
                    }
                }
                _ => {}
            },
            Event::End(e) if e.local_name().as_ref() == b"object" => {
                if let Some(Pending { id, printable, vertices, triangles, components }) = cur.take() {
                    let kind = if components.is_empty() {
                        ObjectKind::Mesh { vertices, triangles }
                    } else {
                        ObjectKind::Components(components)
                    };
                    part.objects.insert(id, Object { kind, printable });
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(part)
}

#[allow(clippy::too_many_arguments)]
fn collect(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    parts: &mut HashMap<String, ModelPart>,
    part_name: &str,
    id: u32,
    transform: &Affine,
    depth: usize,
    out: &mut Vec<[Vec3; 3]>,
    skipped: &mut usize,
) -> Result<()> {
    if depth > 16 {
        bail!("componentes do 3MF aninhados demais (ou cíclicos)");
    }
    if !parts.contains_key(part_name) {
        let xml = read_entry(zip, part_name)?;
        let part = parse_model(&xml).with_context(|| format!("lendo {part_name}"))?;
        parts.insert(part_name.to_string(), part);
    }
    // Copia o necessário para liberar o empréstimo de `parts` antes da recursão.
    let children: Vec<(u32, String, Affine)> = {
        let part = &parts[part_name];
        let obj = part.objects.get(&id).ok_or_else(|| anyhow!("objeto {id} não encontrado em {part_name}"))?;
        if !obj.printable {
            *skipped += 1;
            return Ok(());
        }
        match &obj.kind {
            ObjectKind::Mesh { vertices, triangles } => {
                let mirror = transform.determinant() < 0.0;
                for t in triangles {
                    let get = |i: u32| vertices.get(i as usize).copied().ok_or_else(|| anyhow!("índice de vértice {i} fora do intervalo"));
                    let (a, b, c) = (transform.apply(get(t[0])?), transform.apply(get(t[1])?), transform.apply(get(t[2])?));
                    out.push(if mirror { [a, c, b] } else { [a, b, c] });
                }
                if out.len() > MAX_TRIANGLES {
                    bail!("o 3MF tem mais de {MAX_TRIANGLES} triângulos");
                }
                return Ok(());
            }
            ObjectKind::Components(cs) => cs
                .iter()
                .map(|c| (c.object, c.path.as_deref().map(entry_name).unwrap_or_else(|| part_name.to_string()), transform.after(&c.transform)))
                .collect(),
        }
    };
    for (object, path, t) in children {
        collect(zip, parts, &path, object, &t, depth + 1, out, skipped)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{self, ExportMeta, Format};
    use crate::geometry::primitives::cuboid;

    fn cube_mesh() -> Mesh {
        Mesh::from_solid(&cuboid(Vec3::new(10.0, 20.0, 30.0), false))
    }

    #[test]
    fn roundtrip_stl_and_3mf() {
        let mesh = cube_mesh();
        let dir = std::env::temp_dir().join(format!("prompt3d-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let meta = ExportMeta { title: "cubo", description: "" };
        for (fmt, ext) in [(Format::Stl, "stl"), (Format::ThreeMf, "3mf")] {
            let p = dir.join(format!("cubo.{ext}"));
            export::write(&p, fmt, &mesh, &meta).unwrap();
            let imp = load_path(&p).unwrap();
            let r = imp.mesh.report();
            assert_eq!(r.open_edges, 0, "{ext}");
            assert!((r.volume - 6000.0).abs() < 1e-3, "{ext}: volume {}", r.volume);
            assert!((r.size.z - 30.0).abs() < 1e-6);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ascii_stl_with_inverted_normals() {
        // Tetraedro com orientação invertida (volume negativo).
        let v = ["0 0 0", "10 0 0", "0 10 0", "0 0 10"];
        let faces = [[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]];
        let mut s = String::from("solid t\n");
        for f in faces {
            s.push_str("facet normal 0 0 0\nouter loop\n");
            for i in f {
                s.push_str(&format!("vertex {}\n", v[i]));
            }
            s.push_str("endloop\nendfacet\n");
        }
        s.push_str("endsolid t\n");
        let imp = load_bytes(s.as_bytes(), "t.stl").unwrap();
        assert!((imp.mesh.volume() - 1000.0 / 6.0).abs() < 1e-6);
        assert!(imp.warnings.iter().any(|w| w.contains("invertidas")));
    }

    #[test]
    fn threemf_components_transforms_and_units() {
        // Estilo Bambu Studio: objeto com componente em outro arquivo, unidade em centímetros.
        let root = r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="centimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06">
 <resources>
  <object id="2" type="model"><components>
   <component p:path="/3D/Objects/object_1.model" objectid="1" transform="1 0 0 0 1 0 0 0 1 1 0 0"/>
   <component p:path="/3D/Objects/object_1.model" objectid="1" transform="-1 0 0 0 1 0 0 0 1 -1 0 0"/>
  </components></object>
 </resources>
 <build><item objectid="2" transform="2 0 0 0 2 0 0 0 2 10 10 0"/></build>
</model>"#;
        let obj = r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="centimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
 <resources><object id="1" type="model"><mesh>
  <vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/><vertex x="0" y="0" z="1"/></vertices>
  <triangles><triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/><triangle v1="0" v2="3" v3="2"/><triangle v1="1" v2="2" v3="3"/></triangles>
 </mesh></object></resources>
</model>"#;
        let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
 <Relationship Target="/3D/3dmodel.model" Id="rel-1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>"#;
        let mut buf = Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            for (name, data) in [("_rels/.rels", rels), ("3D/3dmodel.model", root), ("3D/Objects/object_1.model", obj)] {
                z.start_file(name, o).unwrap();
                std::io::Write::write_all(&mut z, data.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        let imp = load_bytes(buf.get_ref(), "projeto.3mf").unwrap();
        let r = imp.mesh.report();
        // Dois tetraedros (um espelhado) de aresta 1 cm, escalados 2×: volume 2 × (20³/6) mm³.
        let expected = 2.0 * 8000.0 / 6.0;
        assert!((r.volume - expected).abs() < 1e-6, "volume {}", r.volume);
        assert_eq!(r.open_edges, 0);
        assert!((r.size.x - 80.0).abs() < 1e-9, "largura {}", r.size.x);
    }
}
