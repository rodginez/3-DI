//! Nomes de arquivos de saída.

use std::path::{Path, PathBuf};

/// Converte o nome do modelo num nome de arquivo seguro.
pub fn sanitize(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let s = s.trim_matches('_');
    if s.is_empty() {
        "modelo".into()
    } else {
        s.chars().take(60).collect()
    }
}

/// Caminho em `dir` que não sobrescreve arquivos existentes: nome.ext, nome-2.ext, ...
pub fn unique_path(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let base = sanitize(name);
    let first = dir.join(format!("{base}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|i| dir.join(format!("{base}-{i}.{ext}")))
        .find(|p| !p.exists())
        .expect("sempre há um nome livre")
}

/// `modelo.3mf` → `modelo.scene.json`
pub fn scene_path_for(output: &Path) -> PathBuf {
    let stem = output.file_stem().and_then(|s| s.to_str()).unwrap_or("modelo");
    output.with_file_name(format!("{stem}.scene.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_names() {
        assert_eq!(sanitize("  suporte de fone! "), "suporte_de_fone");
        assert_eq!(sanitize("../../etc"), "etc");
        assert_eq!(sanitize("///"), "modelo");
    }
}
