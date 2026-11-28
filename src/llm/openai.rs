//! Cliente para APIs compatíveis com OpenAI Chat Completions
//! (OpenAI, OpenRouter, Ollama, LM Studio, vLLM...).

use super::{backoff, AiError, Completion, CompletionRequest, ModelProvider};
use crate::config::AiConfig;
use serde_json::{json, Value};

const MAX_RETRIES: u32 = 2;

pub struct OpenAiProvider {
    client: reqwest::blocking::Client,
    base_url: String,
    api_key: Option<String>,
    model: String,
    structured: bool,
}

impl OpenAiProvider {
    pub fn new(client: reqwest::blocking::Client, cfg: &AiConfig) -> Self {
        Self {
            client,
            base_url: cfg.base_url.clone(),
            api_key: cfg.api_key.clone(),
            model: cfg.model.clone(),
            structured: cfg.structured_output,
        }
    }

    fn body(&self, req: &CompletionRequest) -> Value {
        let mut messages = vec![json!({"role": "system", "content": req.system})];
        messages.extend(req.messages.iter().map(|m| {
            if m.images.is_empty() {
                json!({"role": m.role.as_str(), "content": m.content})
            } else {
                let mut parts = vec![json!({"type": "text", "text": m.content})];
                parts.extend(m.images.iter().map(|i| {
                    json!({"type": "image_url", "image_url": {"url": format!("data:{};base64,{}", i.media_type, i.data_base64)}})
                }));
                json!({"role": m.role.as_str(), "content": parts})
            }
        }));
        let mut body = json!({"model": self.model, "messages": messages});
        if let (true, Some(schema)) = (self.structured, req.schema) {
            body["response_format"] = json!({
                "type": "json_schema",
                "json_schema": {"name": "scene", "schema": schema, "strict": true}
            });
        }
        body
    }
}

impl ModelProvider for OpenAiProvider {
    fn complete(&self, req: &CompletionRequest, progress: &mut dyn FnMut(usize)) -> Result<Completion, AiError> {
        let body = self.body(req);
        let mut attempt = 0;
        loop {
            let mut rb = self.client.post(format!("{}/chat/completions", self.base_url)).json(&body);
            if let Some(k) = &self.api_key {
                rb = rb.bearer_auth(k);
            }
            let (retryable, msg, retry_after) = match rb.send() {
                Err(e) => (true, format!("falha de conexão: {e}"), None),
                Ok(resp) => {
                    let status = resp.status();
                    let retry_after = resp.headers().get("retry-after").cloned();
                    let text = resp.text().unwrap_or_default();
                    if status.is_success() {
                        return parse_response(&text, progress);
                    }
                    let msg = serde_json::from_str::<Value>(&text)
                        .ok()
                        .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
                        .unwrap_or(text);
                    let retry = status.as_u16() == 429 || status.is_server_error();
                    (retry, format!("API retornou {}: {msg}", status.as_u16()), retry_after)
                }
            };
            if !retryable || attempt >= MAX_RETRIES {
                return Err(AiError(msg));
            }
            let wait = backoff(attempt, retry_after.as_ref());
            eprintln!("  ! {msg} — nova tentativa em {}s", wait.as_secs());
            std::thread::sleep(wait);
            attempt += 1;
        }
    }

    fn describe(&self) -> String {
        format!("openai-compatível / {} ({})", self.model, self.base_url)
    }
}

fn parse_response(text: &str, progress: &mut dyn FnMut(usize)) -> Result<Completion, AiError> {
    let v: Value = serde_json::from_str(text).map_err(|e| AiError(format!("resposta inválida da API: {e}")))?;
    let choice = &v["choices"][0];
    let msg = &choice["message"];
    if let Some(r) = msg["refusal"].as_str().filter(|s| !s.is_empty()) {
        return Err(AiError(format!("o modelo recusou o pedido: {r}")));
    }
    if choice["finish_reason"] == "length" {
        return Err(AiError("a resposta atingiu o limite de tokens do modelo".into()));
    }
    let content = msg["content"].as_str().unwrap_or_default().to_string();
    if content.is_empty() {
        return Err(AiError("a API retornou uma resposta vazia".into()));
    }
    progress(content.len());
    Ok(Completion {
        text: content,
        model: v["model"].as_str().unwrap_or_default().to_string(),
        input_tokens: v["usage"]["prompt_tokens"].as_u64().unwrap_or(0),
        output_tokens: v["usage"]["completion_tokens"].as_u64().unwrap_or(0),
        notes: vec![],
    })
}
