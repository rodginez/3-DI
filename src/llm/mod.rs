//! Provedores de IA.

pub mod anthropic;
pub mod openai;

use crate::config::{AiConfig, Provider};
use anyhow::Result;
use serde_json::Value;
use std::fmt;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Message {
    pub role: Role,
    pub content: String,
    /// Imagens anexadas (apenas em mensagens do usuário).
    pub images: Vec<ImageInput>,
}

impl Message {
    pub fn user(content: impl Into<String>) -> Self {
        Message { role: Role::User, content: content.into(), images: Vec::new() }
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        Message { role: Role::Assistant, content: content.into(), images: Vec::new() }
    }
}

/// Imagem de referência (foto, esboço, desenho técnico), já em base64.
#[derive(Clone, Debug)]
pub struct ImageInput {
    pub media_type: String,
    pub data_base64: String,
}

/// Limite por imagem (tamanho em base64), abaixo do limite da API.
pub const MAX_IMAGE_BASE64: usize = 5 * 1024 * 1024;
pub const MAX_IMAGES: usize = 4;

fn sniff_media_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

impl ImageInput {
    pub fn from_bytes(bytes: &[u8], label: &str) -> anyhow::Result<ImageInput> {
        use base64::Engine;
        let media_type = sniff_media_type(bytes)
            .ok_or_else(|| anyhow::anyhow!("{label}: formato de imagem não suportado (use PNG, JPEG, GIF ou WEBP)"))?;
        let data_base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        if data_base64.len() > MAX_IMAGE_BASE64 {
            anyhow::bail!(
                "{label}: imagem grande demais ({:.1} MB); reduza para até ~3,5 MB ou 1568 px no maior lado",
                bytes.len() as f64 / 1_048_576.0
            );
        }
        Ok(ImageInput { media_type: media_type.to_string(), data_base64 })
    }

    pub fn from_path(path: &std::path::Path) -> anyhow::Result<ImageInput> {
        let bytes = std::fs::read(path).map_err(|e| anyhow::anyhow!("lendo {}: {e}", path.display()))?;
        Self::from_bytes(&bytes, &path.display().to_string())
    }

    pub fn bytes(&self) -> Vec<u8> {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.decode(&self.data_base64).unwrap_or_default()
    }

    /// Valida uma imagem recebida já em base64 (ex.: da interface).
    pub fn from_base64(data: &str, label: &str) -> anyhow::Result<ImageInput> {
        use base64::Engine;
        let data = data.trim();
        let data = data.split_once("base64,").map(|(_, d)| d).unwrap_or(data);
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| anyhow::anyhow!("{label}: base64 inválido: {e}"))?;
        Self::from_bytes(&bytes, label)
    }
}

pub struct CompletionRequest<'a> {
    pub system: &'a str,
    pub messages: &'a [Message],
    /// JSON Schema exigido para a resposta (saída estruturada), quando suportado.
    pub schema: Option<&'a Value>,
}

#[derive(Debug, Default)]
pub struct Completion {
    pub text: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub notes: Vec<String>,
}

/// Erro do provedor de IA (rede, autenticação, recusa...). Não entra no laço de autocorreção.
#[derive(Debug)]
pub struct AiError(pub String);

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for AiError {}

pub trait ModelProvider {
    /// `progress` recebe o número acumulado de caracteres gerados (para feedback visual).
    fn complete(&self, req: &CompletionRequest, progress: &mut dyn FnMut(usize)) -> Result<Completion, AiError>;
    fn describe(&self) -> String;
}

pub fn build_provider(cfg: &AiConfig) -> Result<Box<dyn ModelProvider>, AiError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(cfg.timeout_secs))
        .connect_timeout(Duration::from_secs(30))
        .user_agent(concat!("prompt3d/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| AiError(format!("falha ao criar cliente HTTP: {e}")))?;
    match cfg.provider {
        Provider::Anthropic => {
            let key = cfg.api_key.clone().ok_or_else(|| {
                AiError(format!(
                    "chave da API não configurada: informe-a na interface (prompt3d ui) ou defina a variável de ambiente {} (crie uma em https://platform.claude.com)",
                    cfg.api_key_env
                ))
            })?;
            Ok(Box::new(anthropic::AnthropicProvider::new(client, cfg, key)))
        }
        Provider::OpenAi => Ok(Box::new(openai::OpenAiProvider::new(client, cfg))),
    }
}

/// Extrai o objeto JSON de uma resposta em texto livre (cercas ```json, texto antes/depois).
pub fn extract_json(text: &str) -> &str {
    let t = text.trim();
    if let Some(start) = t.find("```") {
        let after = &t[start + 3..];
        let body_start = after.find('\n').map(|i| i + 1).unwrap_or(0);
        let body = &after[body_start..];
        if let Some(end) = body.find("```") {
            let inner = body[..end].trim();
            if inner.starts_with('{') {
                return inner;
            }
        }
    }
    match (t.find('{'), t.rfind('}')) {
        (Some(a), Some(b)) if b > a => &t[a..=b],
        _ => t,
    }
}

/// Espera antes de nova tentativa: `retry-after` (s) se presente, senão backoff exponencial.
pub(crate) fn backoff(attempt: u32, retry_after: Option<&reqwest::header::HeaderValue>) -> Duration {
    let from_header = retry_after.and_then(|v| v.to_str().ok()).and_then(|s| s.trim().parse::<u64>().ok());
    Duration::from_secs(from_header.unwrap_or(2u64.pow(attempt + 1)).min(60))
}

#[cfg(test)]
mod tests {
    use super::{extract_json, ImageInput};

    #[test]
    fn image_validation() {
        let png = b"\x89PNG\r\n\x1a\n0000";
        assert_eq!(ImageInput::from_bytes(png, "a").unwrap().media_type, "image/png");
        assert_eq!(ImageInput::from_bytes(&[0xFF, 0xD8, 0xFF, 0xE0], "b").unwrap().media_type, "image/jpeg");
        assert!(ImageInput::from_bytes(b"not an image", "c").is_err());
        let data_url = "data:image/png;base64,iVBORw0KGgowMDAw";
        assert_eq!(ImageInput::from_base64(data_url, "d").unwrap().media_type, "image/png");
    }

    #[test]
    fn extracts_from_fences_and_prose() {
        assert_eq!(extract_json("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(extract_json("Aqui está:\n{\"a\":{\"b\":2}}\nPronto."), "{\"a\":{\"b\":2}}");
        assert_eq!(extract_json("{\"a\":1}"), "{\"a\":1}");
    }
}
