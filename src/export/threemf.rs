//! 3MF (3D Manufacturing Format) — formato nativo do Bambu Studio.

use super::ExportMeta;
use crate::geometry::mesh::Mesh;
use anyhow::Result;
use std::fmt::Write as _;
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>
"#;

const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>
"#;

fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

/// Formata um número sem notação científica e sem zeros supérfluos.
fn num(v: f64) -> String {
    let s = format!("{:.6}", if v.abs() < 5e-7 { 0.0 } else { v });
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" { "0".into() } else { s.to_string() }
}

pub fn model_xml(mesh: &Mesh, meta: &ExportMeta) -> String {
    let mut x = String::with_capacity(64 + mesh.vertices.len() * 60 + mesh.triangles.len() * 50);
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str("<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n");
    let _ = writeln!(x, "  <metadata name=\"Title\">{}</metadata>", escape(meta.title));
    let _ = writeln!(x, "  <metadata name=\"Application\">prompt3d {}</metadata>", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(x, "  <metadata name=\"Description\">{}</metadata>", escape(meta.description));
    x.push_str("  <resources>\n");
    let _ = writeln!(x, "    <object id=\"1\" type=\"model\" name=\"{}\">", escape(meta.title));
    x.push_str("      <mesh>\n        <vertices>\n");
    for v in &mesh.vertices {
        let _ = writeln!(x, "          <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>", num(v.x), num(v.y), num(v.z));
    }
    x.push_str("        </vertices>\n        <triangles>\n");
    for t in &mesh.triangles {
        let _ = writeln!(x, "          <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>", t[0], t[1], t[2]);
    }
    x.push_str("        </triangles>\n      </mesh>\n    </object>\n  </resources>\n");
    x.push_str("  <build>\n    <item objectid=\"1\"/>\n  </build>\n</model>\n");
    x
}

pub fn to_bytes(mesh: &Mesh, meta: &ExportMeta) -> Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("[Content_Types].xml", opts)?;
    zip.write_all(CONTENT_TYPES.as_bytes())?;
    zip.start_file("_rels/.rels", opts)?;
    zip.write_all(RELS.as_bytes())?;
    zip.start_file("3D/3dmodel.model", opts)?;
    zip.write_all(model_xml(mesh, meta).as_bytes())?;
    Ok(zip.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{primitives::cuboid, Vec3};

    #[test]
    fn xml_contains_mesh() {
        let mesh = Mesh::from_solid(&cuboid(Vec3::new(1.0, 2.0, 3.0), false));
        let meta = ExportMeta { title: "a<b", description: "x & y" };
        let xml = model_xml(&mesh, &meta);
        assert_eq!(xml.matches("<vertex ").count(), mesh.vertices.len());
        assert_eq!(xml.matches("<triangle ").count(), mesh.triangles.len());
        assert!(xml.contains("a&lt;b") && xml.contains("x &amp; y"));
        assert!(to_bytes(&mesh, &meta).unwrap().starts_with(b"PK"));
    }

    #[test]
    fn number_format() {
        assert_eq!(num(1.5), "1.5");
        assert_eq!(num(2.0), "2");
        assert_eq!(num(-0.0000001), "0");
        assert_eq!(num(128.123456789), "128.123457");
    }
}
