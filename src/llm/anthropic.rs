//! Cliente da Claude Messages API (HTTP direto + streaming SSE).
//! Rust não tem SDK oficial da Anthropic; ver https://platform.claude.com/docs.

use super::{backoff, AiError, Completion, CompletionRequest, ModelProvider};
use crate::config::AiConfig;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};

const API_VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const MAX_RETRIES: u32 = 2;

/// Modelos que aceitam `fallbacks: "default"` (fallback de recusa no servidor).
const FALLBACK_MODELS: &[&str] = &["claude-sonnet-5-5", "claude-opus-5-5", "claude-opus-5", "claude-fable-5-1", "claude-fable-5-2"];

pub struct AnthropicProvider {
    client: reqwest::blocking::Client,
    base_url: String,
    api_key: String,
    model: String,
    max_tokens: u32,
    effort: Option<String>,
    fallbacks: bool,
    structured: bool,
}

enum Failure {
    Retryable(String, Option<reqwest::header::HeaderValue>),
    Fatal(String),
}

impl AnthropicProvider {
    pub fn new(client: reqwest::blocking::Client, cfg: &AiConfig, api_key: String) -> Self {
        Self {
            client,
            base_url: cfg.base_url.clone(),
            api_key,
            model: cfg.model.clone(),
            max_tokens: cfg.max_tokens,
            effort: cfg.effort.clone(),
            fallbacks: cfg.fallbacks,
            structured: cfg.structured_output,
        }
    }

    fn use_fallbacks(&self) -> bool {
        self.fallbacks && FALLBACK_MODELS.contains(&self.model.as_str())
    }

    fn body(&self, req: &CompletionRequest) -> Value {
        let messages: Vec<Value> = req
            .messages
            .iter()
            .map(|m| {
                if m.images.is_empty() {
                    json!({"role": m.role.as_str(), "content": m.content})
                } else {
                    // Imagens antes do texto, como recomendado pela documentação.
                    let mut blocks: Vec<Value> = m
                        .images
                        .iter()
                        .map(|i| json!({"type": "image", "source": {"type": "base64", "media_type": i.media_type, "data": i.data_base64}}))
                        .collect();
                    blocks.push(json!({"type": "text", "text": m.content}));
                    json!({"role": m.role.as_str(), "content": blocks})
                }
            })
            .collect();
        // O prompt de sistema é estável: marcamos para cache (reduz custo nas tentativas de correção).
        let mut body = json!({
            "model": self.model,
            "max_tokens": self.max_tokens,
            "stream": true,
            "system": [{"type": "text", "text": req.system, "cache_control": {"type": "ephemeral"}}],
            "messages": messages,
        });
        let mut output_config = serde_json::Map::new();
        if let Some(e) = &self.effort {
            output_config.insert("effort".into(), json!(e));
        }
        if let (true, Some(schema)) = (self.structured, req.schema) {
            output_config.insert("format".into(), json!({"type": "json_schema", "schema": schema}));
        }
        if !output_config.is_empty() {
            body["output_config"] = Value::Object(output_config);
        }
        if self.use_fallbacks() {
            body["fallbacks"] = json!("default");
        }
        body
    }

    fn attempt(&self, body: &Value, progress: &mut dyn FnMut(usize)) -> Result<Completion, Failure> {
        let mut rb = self
            .client
            .post(format!("{}/v1/messages", self.base_url))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json")
            .header("accept", "text/event-stream")
            .json(body);
        if self.use_fallbacks() {
            rb = rb.header("anthropic-beta", FALLBACK_BETA);
        }
        let resp = rb.send().map_err(|e| Failure::Retryable(format!("falha de conexão: {e}"), None))?;
        let status = resp.status();
        if !status.is_success() {
            let retry_after = resp.headers().get("retry-after").cloned();
            let text = resp.text().unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
                .unwrap_or(text);
            let msg = format!("API Anthropic retornou {}: {msg}", status.as_u16());
            return Err(if status.as_u16() == 429 || status.as_u16() == 529 || status.is_server_error() {
                Failure::Retryable(msg, retry_after)
            } else {
                Failure::Fatal(msg)
            });
        }
        parse_stream(BufReader::new(resp), progress)
    }
}

fn parse_stream(reader: impl BufRead, progress: &mut dyn FnMut(usize)) -> Result<Completion, Failure> {
    let mut out = Completion::default();
    let mut stop_reason = String::new();
    let mut stop_details = Value::Null;
    let mut data = String::new();
    let mut lines = reader.lines();
    loop {
        let (line, eof) = match lines.next() {
            Some(Ok(l)) => (l, false),
            Some(Err(e)) => return Err(Failure::Retryable(format!("conexão interrompida durante o streaming: {e}"), None)),
            None => (String::new(), true),
        };
        if let Some(d) = line.strip_prefix("data:") {
            data.push_str(d.trim_start());
            continue;
        }
        if !line.is_empty() {
            continue; // "event:", comentários etc.
        }
        // Linha em branco (ou fim do stream) encerra um evento.
        if !data.is_empty() {
            let ev: Value = serde_json::from_str(&data).map_err(|e| Failure::Fatal(format!("evento SSE inválido: {e}")))?;
            data.clear();
            handle_event(&ev, &mut out, &mut stop_reason, &mut stop_details, progress)?;
        }
        if eof {
            break;
        }
    }
    finish(out, &stop_reason, &stop_details)
}

fn handle_event(
    ev: &Value,
    out: &mut Completion,
    stop_reason: &mut String,
    stop_details: &mut Value,
    progress: &mut dyn FnMut(usize),
) -> Result<(), Failure> {
    match ev["type"].as_str().unwrap_or("") {
        "message_start" => {
            out.model = ev["message"]["model"].as_str().unwrap_or_default().to_string();
            // Tokens lidos/gravados no cache do prompt são contados à parte pela API.
            let u = &ev["message"]["usage"];
            out.input_tokens = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
                .iter()
                .filter_map(|k| u[*k].as_u64())
                .sum();
        }
        "content_block_start" => {
            let block = &ev["content_block"];
            if block["type"] == "fallback" {
                // O modelo original recusou; o modelo de fallback refaz a resposta.
                out.text.clear();
                out.notes.push(format!(
                    "{} recusou; {} continuou a resposta",
                    block["from"]["model"].as_str().unwrap_or("?"),
                    block["to"]["model"].as_str().unwrap_or("?")
                ));
                if let Some(m) = block["to"]["model"].as_str() {
                    out.model = m.to_string();
                }
            }
        }
        "content_block_delta" => {
            if ev["delta"]["type"] == "text_delta" {
                out.text.push_str(ev["delta"]["text"].as_str().unwrap_or_default());
                progress(out.text.len());
            }
        }
        "message_delta" => {
            if let Some(r) = ev["delta"]["stop_reason"].as_str() {
                *stop_reason = r.to_string();
            }
            for d in [&ev["delta"]["stop_details"], &ev["stop_details"]] {
                if !d.is_null() {
                    *stop_details = d.clone();
                }
            }
            if let Some(n) = ev["usage"]["output_tokens"].as_u64() {
                out.output_tokens = n;
            }
        }
        "error" => {
            let kind = ev["error"]["type"].as_str().unwrap_or("error");
            let msg = format!("erro da API durante o streaming ({kind}): {}", ev["error"]["message"].as_str().unwrap_or(""));
            return Err(if kind == "overloaded_error" || kind == "api_error" {
                Failure::Retryable(msg, None)
            } else {
                Failure::Fatal(msg)
            });
        }
        _ => {}
    }
    Ok(())
}

fn finish(out: Completion, stop_reason: &str, stop_details: &Value) -> Result<Completion, Failure> {
    match stop_reason {
        "refusal" => {
            let cat = stop_details["category"].as_str().unwrap_or("não informada");
            let expl = stop_details["explanation"].as_str().unwrap_or("");
            Err(Failure::Fatal(format!("o modelo recusou o pedido (categoria: {cat}). {expl}")))
        }
        "max_tokens" => Err(Failure::Fatal(
            "a resposta atingiu o limite de tokens; aumente --max-tokens ou simplifique o pedido".into(),
        )),
        "" => Err(Failure::Retryable("o stream terminou sem stop_reason (resposta incompleta)".into(), None)),
        _ => Ok(out),
    }
}

impl ModelProvider for AnthropicProvider {
    fn complete(&self, req: &CompletionRequest, progress: &mut dyn FnMut(usize)) -> Result<Completion, AiError> {
        let body = self.body(req);
        let mut attempt = 0;
        loop {
            match self.attempt(&body, progress) {
                Ok(c) => return Ok(c),
                Err(Failure::Fatal(m)) => return Err(AiError(m)),
                Err(Failure::Retryable(m, retry_after)) => {
                    if attempt >= MAX_RETRIES {
                        return Err(AiError(m));
                    }
                    let wait = backoff(attempt, retry_after.as_ref());
                    eprintln!("  ! {m} — nova tentativa em {}s", wait.as_secs());
                    std::thread::sleep(wait);
                    attempt += 1;
                }
            }
        }
    }

    fn describe(&self) -> String {
        format!("anthropic / {}", self.model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sse_stream() {
        let sse = "event: message_start\n\
data: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-sonnet-5-5\",\"usage\":{\"input_tokens\":10}}}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"{\\\"a\\\":\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"1}\"}}\n\n\
event: message_delta\n\
data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":5}}\n\n\
event: message_stop\n\
data: {\"type\":\"message_stop\"}\n\n";
        let c = match parse_stream(sse.as_bytes(), &mut |_| {}) {
            Ok(c) => c,
            Err(_) => panic!("stream deveria ser válido"),
        };
        assert_eq!(c.text, "{\"a\":1}");
        assert_eq!(c.model, "claude-sonnet-5-5");
        assert_eq!((c.input_tokens, c.output_tokens), (10, 5));
    }

    #[test]
    fn refusal_is_fatal() {
        let sse = "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"refusal\",\"stop_details\":{\"category\":\"cyber\"}}}\n\n";
        match parse_stream(sse.as_bytes(), &mut |_| {}) {
            Err(Failure::Fatal(m)) => assert!(m.contains("cyber")),
            _ => panic!("esperava recusa"),
        }
    }
}
