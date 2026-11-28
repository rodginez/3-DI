//! Configuração: arquivo TOML + variáveis de ambiente + flags da CLI.
//! Precedência: CLI > ambiente > arquivo > padrões.

use crate::export::Format;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-sonnet-5-5";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAi,
}

impl Provider {
    pub fn parse(s: &str) -> Result<Provider> {
        match s.trim().to_ascii_lowercase().as_str() {
            "anthropic" | "claude" => Ok(Provider::Anthropic),
            "openai" | "openai-compatible" | "openai_compatible" => Ok(Provider::OpenAi),
            other => bail!("provedor desconhecido '{other}' (use 'anthropic' ou 'openai')"),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Provider::Anthropic => "anthropic",
            Provider::OpenAi => "openai",
        }
    }
    fn default_base_url(self) -> &'static str {
        match self {
            Provider::Anthropic => "https://api.anthropic.com",
            Provider::OpenAi => "https://api.openai.com/v1",
        }
    }
    fn default_key_env(self) -> &'static str {
        match self {
            Provider::Anthropic => "ANTHROPIC_API_KEY",
            Provider::OpenAi => "OPENAI_API_KEY",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySource {
    Env,
    Saved,
    None,
}

#[derive(Clone, Debug)]
pub struct AiConfig {
    pub provider: Provider,
    pub model: String,
    pub base_url: String,
    pub api_key_env: String,
    pub api_key: Option<String>,
    pub key_source: KeySource,
    pub max_tokens: u32,
    pub timeout_secs: u64,
    pub effort: Option<String>,
    pub fallbacks: bool,
    pub structured_output: bool,
    pub attempts: u32,
}

#[derive(Clone, Debug)]
pub struct OutputConfig {
    pub format: Format,
    pub segments: usize,
    pub center: bool,
    pub printer_name: String,
    /// Volume de impressão (X, Y, Z) em mm.
    pub printer: [f64; 3],
    /// Todos os perfis disponíveis (embutidos + personalizados).
    pub printers: Vec<(String, [f64; 3])>,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub ai: AiConfig,
    pub output: OutputConfig,
    pub source: Option<PathBuf>,
}

/// Valores vindos da linha de comando (todos opcionais).
#[derive(Clone, Debug, Default)]
pub struct Overrides {
    pub config_path: Option<PathBuf>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub effort: Option<String>,
    pub max_tokens: Option<u32>,
    pub attempts: Option<u32>,
    pub format: Option<String>,
    pub segments: Option<usize>,
    pub no_center: bool,
    pub printer: Option<String>,
}

#[derive(Deserialize, Default, Debug)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    #[serde(default)]
    ai: FileAi,
    #[serde(default)]
    output: FileOutput,
    #[serde(default)]
    printers: BTreeMap<String, FilePrinter>,
}

#[derive(Deserialize, Default, Debug)]
#[serde(deny_unknown_fields)]
struct FileAi {
    provider: Option<String>,
    model: Option<String>,
    base_url: Option<String>,
    api_key_env: Option<String>,
    max_tokens: Option<u32>,
    timeout_secs: Option<u64>,
    effort: Option<String>,
    fallbacks: Option<bool>,
    structured_output: Option<bool>,
    attempts: Option<u32>,
}

#[derive(Deserialize, Default, Debug)]
#[serde(deny_unknown_fields)]
struct FileOutput {
    format: Option<String>,
    segments: Option<usize>,
    center: Option<bool>,
    printer: Option<String>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct FilePrinter {
    size: [f64; 3],
}

pub const BUILTIN_PRINTERS: &[(&str, [f64; 3])] = &[
    ("x1c", [256.0, 256.0, 256.0]),
    ("x1e", [256.0, 256.0, 256.0]),
    ("p1s", [256.0, 256.0, 256.0]),
    ("p1p", [256.0, 256.0, 256.0]),
    ("p2s", [256.0, 256.0, 256.0]),
    ("a1", [256.0, 256.0, 256.0]),
    ("a1mini", [180.0, 180.0, 180.0]),
    ("h2d", [350.0, 320.0, 325.0]),
];

pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// Diretório de configuração do usuário: `%APPDATA%\prompt3d` no Windows;
/// `$XDG_CONFIG_HOME/prompt3d` ou `~/.config/prompt3d` nos demais sistemas.
pub fn user_config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        return dirs::config_dir().map(|d| d.join("prompt3d"));
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")))?;
    Some(base.join("prompt3d"))
}

pub fn user_config_path() -> Option<PathBuf> {
    user_config_dir().map(|d| d.join("config.toml"))
}

/// Pasta padrão dos modelos gerados pela interface: `Documentos/prompt3d`.
pub fn default_output_dir() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .map(|d| d.join("prompt3d"))
        .unwrap_or_else(|| PathBuf::from("saida"))
}

// ---------- Chaves salvas pela interface ----------
//
// Ficam separadas da configuração, em `credentials.toml` no diretório do usuário
// (permissão 600 em sistemas Unix). Variáveis de ambiente têm precedência.

fn credentials_path() -> Option<PathBuf> {
    user_config_dir().map(|d| d.join("credentials.toml"))
}

fn read_credentials() -> BTreeMap<String, String> {
    credentials_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| toml::from_str::<BTreeMap<String, String>>(&t).ok())
        .unwrap_or_default()
}

/// Salva (ou remove, se `key` for vazia) a chave associada ao nome da variável `env_name`.
pub fn store_key(env_name: &str, key: &str) -> Result<PathBuf> {
    let path = credentials_path().context("não foi possível determinar o diretório do usuário")?;
    let mut creds = read_credentials();
    let key = key.trim();
    if key.is_empty() {
        creds.remove(env_name);
    } else {
        creds.insert(env_name.to_string(), key.to_string());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = format!("# Chaves de API salvas pelo prompt3d. Não compartilhe este arquivo.\n{}", toml::to_string(&creds)?);
    write_private(&path, text.as_bytes())?;
    Ok(path)
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    f.write_all(bytes)?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    // No Windows, %APPDATA% já é restrito ao usuário.
    std::fs::write(path, bytes)?;
    Ok(())
}

fn find_config(explicit: Option<&Path>) -> Result<Option<PathBuf>> {
    if let Some(p) = explicit {
        if !p.exists() {
            bail!("arquivo de configuração não encontrado: {}", p.display());
        }
        return Ok(Some(p.to_path_buf()));
    }
    let local = PathBuf::from("prompt3d.toml");
    if local.exists() {
        return Ok(Some(local));
    }
    Ok(user_config_path().filter(|p| p.exists()))
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn load(ov: &Overrides) -> Result<Config> {
    let source = find_config(ov.config_path.as_deref())?;
    let file: FileConfig = match &source {
        Some(p) => {
            let text = std::fs::read_to_string(p).with_context(|| format!("lendo {}", p.display()))?;
            toml::from_str(&text).with_context(|| format!("configuração inválida em {}", p.display()))?
        }
        None => FileConfig::default(),
    };

    // --- IA ---
    let file_provider = file.ai.provider.as_deref().map(Provider::parse).transpose()?.unwrap_or(Provider::Anthropic);
    let provider = match ov.provider.clone().or_else(|| env("PROMPT3D_PROVIDER")) {
        Some(p) => Provider::parse(&p)?,
        None => file_provider,
    };
    // Modelo/endpoint/chave do arquivo só valem se o provedor efetivo for o do arquivo.
    let same = provider == file_provider;
    let pick = |v: &Option<String>| if same { v.clone() } else { None };

    let model = ov
        .model
        .clone()
        .or_else(|| env("PROMPT3D_MODEL"))
        .or_else(|| pick(&file.ai.model))
        .or_else(|| (provider == Provider::Anthropic).then(|| DEFAULT_ANTHROPIC_MODEL.to_string()));
    let Some(model) = model else {
        bail!("defina o modelo com --model (ou PROMPT3D_MODEL / [ai].model) para o provedor '{}'", provider.name());
    };
    let base_url = ov
        .base_url
        .clone()
        .or_else(|| env("PROMPT3D_BASE_URL"))
        .or_else(|| pick(&file.ai.base_url))
        .unwrap_or_else(|| provider.default_base_url().to_string())
        .trim_end_matches('/')
        .to_string();
    let api_key_env = pick(&file.ai.api_key_env).unwrap_or_else(|| provider.default_key_env().to_string());
    let (api_key, key_source) = match env(&api_key_env) {
        Some(k) => (Some(k), KeySource::Env),
        None => match read_credentials().remove(&api_key_env).filter(|k| !k.trim().is_empty()) {
            Some(k) => (Some(k), KeySource::Saved),
            None => (None, KeySource::None),
        },
    };

    let effort = ov.effort.clone().or_else(|| env("PROMPT3D_EFFORT")).or(file.ai.effort.clone());
    if let Some(e) = &effort {
        if !EFFORTS.contains(&e.as_str()) {
            bail!("effort inválido '{e}' (use: {})", EFFORTS.join(", "));
        }
    }
    let attempts = ov.attempts.or(file.ai.attempts).unwrap_or(3).max(1);

    let ai = AiConfig {
        provider,
        model,
        base_url,
        api_key_env,
        api_key,
        key_source,
        max_tokens: ov.max_tokens.or(file.ai.max_tokens).unwrap_or(32_000),
        timeout_secs: file.ai.timeout_secs.unwrap_or(600),
        effort,
        fallbacks: file.ai.fallbacks.unwrap_or(true),
        structured_output: file.ai.structured_output.unwrap_or(true),
        attempts,
    };

    // --- Saída ---
    let format_s = ov.format.clone().or(file.output.format).unwrap_or_else(|| "3mf".into());
    let format = Format::parse(&format_s).with_context(|| format!("formato inválido '{format_s}' (use 3mf ou stl)"))?;
    let printer_name = ov.printer.clone().or(file.output.printer).unwrap_or_else(|| "x1c".into()).to_ascii_lowercase();
    let printer = match file.printers.get(&printer_name) {
        Some(p) => p.size,
        None => BUILTIN_PRINTERS
            .iter()
            .find(|(n, _)| *n == printer_name)
            .map(|(_, s)| *s)
            .with_context(|| {
                let names: Vec<&str> = BUILTIN_PRINTERS.iter().map(|(n, _)| *n).chain(file.printers.keys().map(|k| k.as_str())).collect();
                format!("impressora desconhecida '{printer_name}' (disponíveis: {})", names.join(", "))
            })?,
    };
    if printer.iter().any(|v| !v.is_finite() || *v <= 0.0) {
        bail!("volume da impressora '{printer_name}' inválido: {printer:?}");
    }
    let segments = ov.segments.or(file.output.segments).unwrap_or(64);
    if !(8..=1024).contains(&segments) {
        bail!("segments deve estar entre 8 e 1024");
    }
    let mut printers: Vec<(String, [f64; 3])> = BUILTIN_PRINTERS.iter().map(|(n, s)| (n.to_string(), *s)).collect();
    for (name, p) in &file.printers {
        match printers.iter_mut().find(|(n, _)| n == name) {
            Some(existing) => existing.1 = p.size,
            None => printers.push((name.clone(), p.size)),
        }
    }
    let output = OutputConfig {
        printers,
        format,
        segments,
        center: !ov.no_center && file.output.center.unwrap_or(true),
        printer_name,
        printer,
    };
    Ok(Config { ai, output, source })
}

pub const DEFAULT_CONFIG_TOML: &str = r#"# Configuração do prompt3d
# Precedência: flags da CLI > variáveis de ambiente > este arquivo > padrões.

[ai]
provider    = "anthropic"            # "anthropic" | "openai" (qualquer API compatível com OpenAI)
model       = "claude-sonnet-5-5"
# base_url  = "https://api.anthropic.com"
api_key_env = "ANTHROPIC_API_KEY"    # nome da variável de ambiente com a chave (a chave nunca fica aqui)
max_tokens  = 32000
timeout_secs = 600
# effort    = "high"                 # Anthropic: low | medium | high | xhigh | max (omitido = padrão do modelo)
fallbacks   = true                   # Anthropic: fallback de recusa no servidor, nos modelos que suportam
structured_output = true             # força a saída no JSON Schema da cena
attempts    = 3                      # tentativas de geração + autocorreção

# Exemplo com Ollama local:
# provider = "openai"
# model    = "qwen2.5-coder:32b"
# base_url = "http://localhost:11434/v1"

[output]
format   = "3mf"                     # 3mf | stl
segments = 64                        # segmentos por volta em superfícies curvas
center   = true                      # centraliza o modelo na mesa
printer  = "x1c"                     # x1c, x1e, p1s, p1p, p2s, a1, a1mini, h2d ou um perfil abaixo

# [printers.minha]
# size = [220, 220, 250]
"#;

/// Mascara a chave para exibição: `sk-ant-…abcd`.
pub fn mask_key(k: &str) -> String {
    let n = k.chars().count();
    if n <= 12 {
        return "****".into();
    }
    let head: String = k.chars().take(7).collect();
    let tail: String = k.chars().skip(n - 4).collect();
    format!("{head}…{tail}")
}
