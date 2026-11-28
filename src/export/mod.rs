//! Exportação para formatos aceitos pelo Bambu Studio.

pub mod stl;
pub mod threemf;

use crate::geometry::mesh::Mesh;
use anyhow::Result;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    ThreeMf,
    Stl,
}

impl Format {
    pub fn parse(s: &str) -> Option<Format> {
        match s.to_ascii_lowercase().trim_start_matches('.') {
            "3mf" => Some(Format::ThreeMf),
            "stl" => Some(Format::Stl),
            _ => None,
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            Format::ThreeMf => "3mf",
            Format::Stl => "stl",
        }
    }
}

pub struct ExportMeta<'a> {
    pub title: &'a str,
    pub description: &'a str,
}

pub fn write(path: &Path, format: Format, mesh: &Mesh, meta: &ExportMeta) -> Result<()> {
    let bytes = match format {
        Format::ThreeMf => threemf::to_bytes(mesh, meta)?,
        Format::Stl => stl::to_bytes(mesh, meta.title),
    };
    std::fs::write(path, bytes)?;
    Ok(())
}
