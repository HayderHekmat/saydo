//! OpenAI Chat Completions adapter (`POST {base}/chat/completions`) with tool calling. One
//! client serves OpenAI, OpenRouter, a local Ollama and any other compatible endpoint.

use crate::adapter::{ModelAdapter, ModelAdapterFuture, image_base64};
use crate::error::ProviderError;
use crate::stream::{DraftWriter, StatusWriter};
use crate::types::{ModelRequest, ModelResponse, Role, ThinkingLevel, ToolCall};
use saydo_core::{Provider, TokenUsage};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(120);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(600);
/// Fixed token allowance per attached image when a server omits `usage`.
const TOKENS_PER_IMAGE_ESTIMATE: u64 = 1_000;

fn build_http_client(
    connect_timeout: Duration,
    read_timeout: Duration,
    total_timeout: Duration,
) -> Result<reqwest::Client, ProviderError> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("saydo/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(connect_timeout)
        .read_timeout(read_timeout)
        .timeout(total_timeout)
        .build()?)
}

fn sanitized_endpoint(base_url: &str) -> String {
    let clean_base = if let Ok(mut url) = reqwest::Url::parse(base_url) {
        url.set_query(None);
        url.set_fragment(None);
        let _ = url.set_username("");
        let _ = url.set_password(None);
        url.to_string().trim_end_matches('/').to_owned()
    } else {
        base_url
            .split(['?', '#'])
            .next()
            .unwrap_or(base_url)
            .trim_end_matches('/')
            .to_owned()
    };
    format!("{clean_base}/chat/completions")
}

fn supports_stream_options(provider: Provider) -> bool {
    matches!(
        provider,
        Provider::OpenAi
            | Provider::OpenRouter
            | Provider::DeepSeek
            | Provider::XAi
            | Provider::VercelAiGateway
            | Provider::OpenCode
            | Provider::KiloCode
            | Provider::Ollama
            | Provider::LmStudio
            | Provider::LlamaCpp
    )
}

#[derive(Default)]
struct StreamToolCall {
    id: String,
    name: String,
    arguments: String,
}

/// Live client for an OpenAI-compatible endpoint.
#[derive(Clone)]
pub struct OpenAiCompatAdapter {
    provider: Provider,
    base_url: String,
    local_endpoint: bool,
    api_key: Option<String>,
    client: reqwest::Client,
}

impl std::fmt::Debug for OpenAiCompatAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiCompatAdapter")
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .finish_non_exhaustive()
    }
}

impl OpenAiCompatAdapter {
    /// Creates a client for `provider` at `base_url` (already normalised, ending in `/v1` or
    /// another version segment). `api_key` is sent as a bearer token when given.
    pub fn new(
        provider: Provider,
        base_url: impl Into<String>,
        api_key: Option<String>,
    ) -> Result<Self, ProviderError> {
        let base_url = base_url.into().trim_end_matches('/').to_owned();
        let local_endpoint = crate::catalog::is_local_endpoint(&base_url);
        Ok(Self {
            provider,
            base_url,
            local_endpoint,
            api_key: api_key.filter(|k| !k.trim().is_empty()),
            client: build_http_client(CONNECT_TIMEOUT, READ_TIMEOUT, TOTAL_TIMEOUT)?,
        })
    }

    #[cfg(test)]
    fn with_read_timeout(mut self, read: Duration) -> Result<Self, ProviderError> {
        let total = read.saturating_mul(4).max(Duration::from_secs(1));
        self.client = build_http_client(read, read, total)?;
        Ok(self)
    }

    /// Builds the JSON body of `POST /chat/completions`. These providers have no tier ladder,
    /// so a model must be chosen.
    pub fn build_payload(&self, request: &ModelRequest) -> Result<Value, ProviderError> {
        let model = request
            .choice
            .model
            .as_deref()
            .ok_or_else(|| ProviderError::NoModel(self.provider.label().to_owned()))?;
        let mut messages = Vec::new();
        if !request.system_prefix.trim().is_empty() {
            messages.push(json!({"role": "system", "content": request.system_prefix}));
        }
        for msg in &request.messages {
            match msg.role {
                Role::Model => {
                    let mut turn = json!({
                        "role": "assistant",
                        "content": if msg.text.is_empty() { Value::Null } else { json!(msg.text) },
                    });
                    if !msg.tool_calls.is_empty() {
                        turn["tool_calls"] = msg
                            .tool_calls
                            .iter()
                            .map(|call| {
                                json!({
                                    "id": call.id,
                                    "type": "function",
                                    "function": {
                                        "name": call.name,
                                        "arguments": call.arguments.to_string(),
                                    }
                                })
                            })
                            .collect();
                    }
                    messages.push(turn);
                }
                Role::Tool => {
                    let mut images = Vec::new();
                    for result in &msg.tool_results {
                        messages.push(json!({
                            "role": "tool",
                            "tool_call_id": result.call_id,
                            "content": result.output,
                        }));
                        images.extend(result.images.iter().filter_map(|img| {
                            let data = image_base64(img)?;
                            Some(json!({
                                "type": "image_url",
                                "image_url": {"url": format!("data:{};base64,{data}", img.mime_type)}
                            }))
                        }));
                    }
                    // Tool messages carry text only; screenshots follow as a user turn.
                    if !images.is_empty() {
                        messages.push(json!({"role": "user", "content": images}));
                    }
                }
                Role::User | Role::System => {
                    messages.push(json!({"role": "user", "content": msg.text}));
                }
            }
        }
        let mut payload = json!({"model": model, "messages": messages});
        if !request.hydrated_tools.is_empty() {
            payload["tools"] = request
                .hydrated_tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.parameters,
                        }
                    })
                })
                .collect();
            if request.tools_disabled {
                payload["tool_choice"] = json!("none");
            }
        }
        // Only a pinned effort is sent, and to OpenAI only for a reasoning model: any other
        // model refuses the field.
        if let Some(effort) = request.choice.effort {
            let effort = match effort {
                ThinkingLevel::Extra => "high",
                level => level.as_str(),
            };
            match self.provider {
                Provider::OpenAi if saydo_core::openai_takes_effort(model) => {
                    payload["reasoning_effort"] = json!(effort);
                }
                Provider::OpenRouter => payload["reasoning"] = json!({ "effort": effort }),
                _ => {}
            }
        }
        Ok(payload)
    }

    /// Parses a Chat Completions response body.
    pub fn parse_response(
        &self,
        requested: &str,
        body: &Value,
    ) -> Result<ModelResponse, ProviderError> {
        let choice = body
            .pointer("/choices/0")
            .ok_or_else(|| ProviderError::Decode("response has no `choices`".to_owned()))?;
        let message = &choice["message"];
        let mut text = message["content"].as_str().unwrap_or_default().to_owned();
        let reasoning = message["reasoning_content"]
            .as_str()
            .or_else(|| message["reasoning"].as_str())
            .unwrap_or_default();
        let tool_calls: Vec<ToolCall> = message["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|call| {
                let raw = call
                    .pointer("/function/arguments")
                    .and_then(Value::as_str)
                    .unwrap_or("{}");
                ToolCall {
                    id: call["id"].as_str().unwrap_or_default().to_owned(),
                    name: call
                        .pointer("/function/name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    // Arguments that do not parse reach the tool as a string and fail its
                    // schema check there.
                    arguments: serde_json::from_str(raw).unwrap_or_else(|_| json!(raw)),
                }
            })
            .collect();
        if text.trim().is_empty() && tool_calls.is_empty() {
            let reason = choice["finish_reason"]
                .as_str()
                .unwrap_or("no reason given");
            text = if !reasoning.trim().is_empty() {
                format!(
                    "[model returned reasoning only without a final answer: {reason}]\n\n{}",
                    reasoning.trim()
                )
            } else {
                format!("[model returned no content: {reason}]")
            };
        }
        let n = |path: &str| body.pointer(path).and_then(Value::as_u64).unwrap_or(0);
        let usage = TokenUsage {
            input_tokens: n("/usage/prompt_tokens"),
            cached_input_tokens: n("/usage/prompt_tokens_details/cached_tokens"),
            output_tokens: n("/usage/completion_tokens"),
            thinking_tokens: n("/usage/completion_tokens_details/reasoning_tokens"),
            ..TokenUsage::default()
        };
        let model = body["model"]
            .as_str()
            .filter(|m| !m.is_empty())
            .unwrap_or(requested);
        Ok(ModelResponse {
            text,
            tool_calls,
            usage,
            // A local or private-LAN endpoint is marked so it is priced at nothing.
            model_id: self.format_model_id(model),
        })
    }

    fn format_model_id(&self, model: &str) -> String {
        if self.local_endpoint {
            format!("{}:{model}", self.provider.id())
        } else {
            model.to_owned()
        }
    }

    async fn read_sse_stream(
        &self,
        requested: &str,
        mut resp: reqwest::Response,
        started: Instant,
        mut status_writer: StatusWriter,
    ) -> Result<ModelResponse, ProviderError> {
        let mut buf = Vec::new();
        let mut text = String::new();
        let mut reasoning = String::new();
        let mut reasoning_chars = 0usize;
        let mut chunks = 0usize;
        let mut drafts = DraftWriter::current();
        let mut calls: BTreeMap<u64, StreamToolCall> = BTreeMap::new();
        let mut model = requested.to_owned();
        let mut finish_reason: Option<String> = None;
        let mut usage = TokenUsage::default();
        let mut done = false;

        let mut process_line = |line: &str| -> Result<bool, ProviderError> {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.is_empty() || line.starts_with(':') {
                return Ok(false);
            }
            let Some(data) = line.strip_prefix("data:").map(str::trim) else {
                return Ok(false);
            };
            if data == "[DONE]" {
                return Ok(true);
            }
            let Ok(event) = serde_json::from_str::<Value>(data) else {
                return Ok(false);
            };
            if let Some(err) = event.get("error").filter(|v| !v.is_null()) {
                let msg = err["message"]
                    .as_str()
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| err.to_string());
                let body: String = msg.chars().take(500).collect();
                return Err(ProviderError::ApiStatus { status: 502, body });
            }
            if let Some(m) = event["model"].as_str().filter(|m| !m.is_empty()) {
                model = m.to_owned();
            }
            if event.get("usage").is_some_and(Value::is_object) {
                let n = |path: &str| event.pointer(path).and_then(Value::as_u64).unwrap_or(0);
                usage = TokenUsage {
                    input_tokens: n("/usage/prompt_tokens"),
                    cached_input_tokens: n("/usage/prompt_tokens_details/cached_tokens"),
                    output_tokens: n("/usage/completion_tokens"),
                    thinking_tokens: n("/usage/completion_tokens_details/reasoning_tokens"),
                    ..TokenUsage::default()
                };
            }
            if let Some(choice) = event.pointer("/choices/0") {
                if let Some(reason) = choice["finish_reason"].as_str().filter(|r| !r.is_empty()) {
                    finish_reason = Some(reason.to_owned());
                }
                let delta = &choice["delta"];
                if let Some(piece) = delta["reasoning_content"]
                    .as_str()
                    .or_else(|| delta["reasoning"].as_str())
                    .filter(|s| !s.is_empty())
                {
                    let first = reasoning_chars == 0;
                    reasoning.push_str(piece);
                    reasoning_chars += piece.chars().count();
                    let label = format!("Reasoning… ({reasoning_chars} chars)");
                    if first {
                        status_writer.set(&label);
                    } else {
                        status_writer.update(&label);
                    }
                }
                if let Some(piece) = delta["content"].as_str().filter(|s| !s.is_empty()) {
                    text.push_str(piece);
                    drafts.push(piece);
                }
                if let Some(delta_calls) = delta["tool_calls"].as_array() {
                    for (pos, call) in delta_calls.iter().enumerate() {
                        let idx = call["index"].as_u64().unwrap_or(pos as u64);
                        let entry = calls.entry(idx).or_default();
                        if let Some(id) = call["id"].as_str().filter(|s| !s.is_empty()) {
                            entry.id = id.to_owned();
                        }
                        if let Some(name) = call.pointer("/function/name").and_then(Value::as_str) {
                            entry.name.push_str(name);
                        }
                        if let Some(args) =
                            call.pointer("/function/arguments").and_then(Value::as_str)
                        {
                            entry.arguments.push_str(args);
                        }
                        if entry.name.is_empty() {
                            status_writer.set("Preparing tool call…");
                        } else {
                            status_writer.update(&format!("Preparing {}…", entry.name));
                        }
                    }
                }
            }
            Ok(false)
        };

        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    chunks += 1;
                    buf.extend_from_slice(&chunk);
                    while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                        let raw_line: Vec<u8> = buf.drain(..=pos).collect();
                        let line = String::from_utf8_lossy(&raw_line[..raw_line.len() - 1]);
                        if process_line(&line)? {
                            done = true;
                            break;
                        }
                    }
                    if done {
                        break;
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    let mapped = ProviderError::from(err);
                    eprintln!(
                        "[openai] stream error after {}ms model={model} chunks={chunks}: {mapped}",
                        started.elapsed().as_millis()
                    );
                    return Err(mapped);
                }
            }
        }
        if !done && !buf.is_empty() {
            let tail = String::from_utf8_lossy(&buf);
            let _ = process_line(&tail)?;
        }

        let tool_calls: Vec<ToolCall> = calls
            .into_values()
            .map(|call| {
                let arguments = if call.arguments.is_empty() {
                    json!({})
                } else {
                    serde_json::from_str(&call.arguments).unwrap_or_else(|_| json!(call.arguments))
                };
                ToolCall {
                    id: call.id,
                    name: call.name,
                    arguments,
                }
            })
            .collect();
        eprintln!(
            "[openai] done (sse) in {}ms model={model} chunks={chunks} reasoning_chars={reasoning_chars} content_chars={} tool_calls={} finish={}",
            started.elapsed().as_millis(),
            text.chars().count(),
            tool_calls.len(),
            finish_reason.as_deref().unwrap_or("none")
        );
        if text.trim().is_empty() && tool_calls.is_empty() {
            let reason = finish_reason.as_deref().unwrap_or("no reason given");
            text = if !reasoning.trim().is_empty() {
                format!(
                    "[model returned reasoning only without a final answer: {reason}]\n\n{}",
                    reasoning.trim()
                )
            } else {
                format!("[model returned no content: {reason}]")
            };
        }
        Ok(ModelResponse {
            text,
            tool_calls,
            usage,
            model_id: self.format_model_id(&model),
        })
    }
}

impl ModelAdapter for OpenAiCompatAdapter {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        Box::pin(async move {
            let mut payload = self.build_payload(request)?;
            payload["stream"] = json!(true);
            if supports_stream_options(self.provider) {
                payload["stream_options"] = json!({ "include_usage": true });
            }
            let model = request.model_id();
            let endpoint = sanitized_endpoint(&self.base_url);
            let started = Instant::now();
            let mut status_writer = StatusWriter::current();
            eprintln!(
                "[openai] POST {endpoint} model={model} tools={} stream=true",
                request.hydrated_tools.len()
            );
            let mut call = self
                .client
                .post(format!("{}/chat/completions", self.base_url))
                .header("Accept", "text/event-stream")
                .json(&payload);
            if let Some(key) = &self.api_key {
                call = call.bearer_auth(key);
            }
            let resp = match call.send().await {
                Ok(resp) => resp,
                Err(err) => {
                    let mapped = ProviderError::from(err);
                    eprintln!(
                        "[openai] error after {}ms model={model}: {mapped}",
                        started.elapsed().as_millis()
                    );
                    return Err(mapped);
                }
            };
            let status = resp.status();
            let content_type = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("unknown")
                .to_owned();
            eprintln!(
                "[openai] HTTP {} {content_type} in {}ms model={model}",
                status.as_u16(),
                started.elapsed().as_millis()
            );
            if !status.is_success() {
                let raw = resp.text().await?;
                let snippet: String = raw
                    .chars()
                    .take(200)
                    .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
                    .collect();
                eprintln!("[openai] HTTP {} body_snippet={snippet}", status.as_u16());
                return Err(ProviderError::ApiStatus {
                    status: status.as_u16(),
                    body: raw,
                });
            }
            let is_sse = content_type
                .to_ascii_lowercase()
                .contains("text/event-stream");
            let mut response = if is_sse {
                status_writer.set("Connected · waiting for model…");
                self.read_sse_stream(model, resp, started, status_writer)
                    .await?
            } else {
                status_writer.set("Connected · receiving response…");
                let raw = resp.text().await?;
                let parsed = self.parse_response(model, &serde_json::from_str(&raw)?)?;
                eprintln!(
                    "[openai] done (json) in {}ms model={} content_chars={} tool_calls={}",
                    started.elapsed().as_millis(),
                    parsed.model_id,
                    parsed.text.chars().count(),
                    parsed.tool_calls.len()
                );
                parsed
            };
            if response.usage.total_tokens() == 0 {
                // No usage block (some local servers): estimate from text + fixed allowance per image.
                response.usage.input_tokens = estimate_input_tokens(request);
                response.usage.output_tokens = estimate_output_tokens(&response);
            }
            Ok(response)
        })
    }
}

fn estimate_input_tokens(request: &ModelRequest) -> u64 {
    let mut text_bytes = request.system_prefix.len();
    let mut images = 0u64;
    for msg in &request.messages {
        text_bytes += msg.text.len();
        for call in &msg.tool_calls {
            text_bytes += call.name.len() + call.arguments.to_string().len();
        }
        for result in &msg.tool_results {
            text_bytes += result.output.len();
            images += result.images.len() as u64;
        }
    }
    for tool in &request.hydrated_tools {
        text_bytes += tool.name.len() + tool.description.len() + tool.parameters.to_string().len();
    }
    (text_bytes as u64).div_ceil(4) + images * TOKENS_PER_IMAGE_ESTIMATE
}

fn estimate_output_tokens(response: &ModelResponse) -> u64 {
    let mut text_bytes = response.text.len();
    for call in &response.tool_calls {
        text_bytes += call.name.len() + call.arguments.to_string().len();
    }
    (text_bytes as u64).div_ceil(4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Message, ToolResult, ToolSchema};
    use saydo_core::{ElementTier, ModelChoice, ThinkingLevel};

    #[test]
    fn a_tool_loop_round_trips_and_a_missing_model_is_refused() {
        let adapter =
            OpenAiCompatAdapter::new(Provider::Ollama, "http://127.0.0.1:11434/v1/", None).unwrap();
        let mut model_turn = Message::text(Role::Model, "");
        model_turn.tool_calls.push(ToolCall {
            id: "call_1".to_owned(),
            name: "read_file".to_owned(),
            arguments: json!({"path": "a"}),
        });
        let mut req = ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Medium,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: String::new(),
            messages: vec![
                Message::text(Role::User, "hi"),
                model_turn,
                Message {
                    role: Role::Tool,
                    text: String::new(),
                    tool_calls: Vec::new(),
                    tool_results: vec![ToolResult {
                        call_id: "call_1".to_owned(),
                        name: "read_file".to_owned(),
                        ok: true,
                        output: "text".to_owned(),
                        images: Vec::new(),
                    }],
                },
            ],
            hydrated_tools: vec![ToolSchema {
                name: "read_file".to_owned(),
                description: "Read".to_owned(),
                parameters: json!({"type": "object"}),
            }],
            tools_disabled: true,
            choice: ModelChoice::default(),
        };
        assert!(matches!(
            adapter.build_payload(&req),
            Err(ProviderError::NoModel(_))
        ));
        req.choice.model = Some("llama3.2".to_owned());
        let body = adapter.build_payload(&req).unwrap();
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs[0]["role"], "system");
        assert!(msgs[2]["content"].is_null());
        assert_eq!(
            msgs[2]["tool_calls"][0]["function"]["arguments"],
            r#"{"path":"a"}"#
        );
        assert_eq!(msgs[3]["tool_call_id"], "call_1");
        assert_eq!(body["tool_choice"], "none");

        // A pinned effort reaches OpenAI reasoning models and OpenRouter only, `xhigh` as `high`.
        req.choice.effort = Some(ThinkingLevel::Extra);
        let effort_of = |provider, req: &ModelRequest| {
            OpenAiCompatAdapter::new(provider, "https://example.invalid/v1", None)
                .unwrap()
                .build_payload(req)
                .unwrap()
        };
        req.choice.model = Some("gpt-4o".to_owned());
        assert!(
            effort_of(Provider::OpenAi, &req)
                .get("reasoning_effort")
                .is_none()
        );
        req.choice.model = Some("o4-mini".to_owned());
        assert_eq!(
            effort_of(Provider::OpenAi, &req)["reasoning_effort"],
            "high"
        );
        assert_eq!(
            effort_of(Provider::OpenRouter, &req)["reasoning"]["effort"],
            "high"
        );
        assert!(
            effort_of(Provider::Ollama, &req)
                .get("reasoning_effort")
                .is_none()
        );
        req.choice.effort = None;
        assert!(
            effort_of(Provider::OpenAi, &req)
                .get("reasoning_effort")
                .is_none()
        );

        let reply = json!({
            "model": "llama3.2",
            "choices": [{"finish_reason": "tool_calls", "message": {"content": null,
                "tool_calls": [{"id": "c2", "type": "function",
                    "function": {"name": "read_file", "arguments": "{\"path\":\"b\"}"}}]}}],
            "usage": {"prompt_tokens": 50, "completion_tokens": 7,
                      "prompt_tokens_details": {"cached_tokens": 40}}
        });
        let r = adapter.parse_response("llama3.2", &reply).unwrap();
        assert_eq!(r.tool_calls[0].arguments["path"], "b");
        assert_eq!(r.model_id, "ollama:llama3.2");
        assert_eq!(
            (r.usage.input_tokens, r.usage.cached_input_tokens),
            (50, 40)
        );
    }

    #[tokio::test]
    async fn locality_controls_pricing_prefix_and_fallback_estimate_skips_base64() {
        use crate::types::{ImageAttachment, Message, ToolResult};
        use saydo_core::{ElementTier, ModelChoice, ThinkingLevel, rates_for_model};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let reply = json!({
            "model": "qwen3-coder",
            "choices": [{"finish_reason": "stop", "message": {"content": "ok"}}]
        });
        let local_compat =
            OpenAiCompatAdapter::new(Provider::Compatible, "http://127.0.0.1:1234/v1", None)
                .unwrap()
                .parse_response("qwen3-coder", &reply)
                .unwrap();
        assert_eq!(local_compat.model_id, "compatible:qwen3-coder");
        assert_eq!(
            rates_for_model(&local_compat.model_id, ElementTier::Hydrogen).output_per_million,
            0.0
        );

        let lan_ollama =
            OpenAiCompatAdapter::new(Provider::Ollama, "http://192.168.1.9:11434/v1", None)
                .unwrap()
                .parse_response("qwen3-coder", &reply)
                .unwrap();
        assert_eq!(lan_ollama.model_id, "ollama:qwen3-coder");
        assert_eq!(
            rates_for_model(&lan_ollama.model_id, ElementTier::Hydrogen).output_per_million,
            0.0
        );

        let remote_lm = OpenAiCompatAdapter::new(
            Provider::LmStudio,
            "https://my-gpu.example.com/v1",
            Some("sk-remote".to_owned()), // gitleaks:allow (fake test value)
        )
        .unwrap()
        .parse_response("qwen3-coder", &reply)
        .unwrap();
        assert_eq!(remote_lm.model_id, "qwen3-coder");
        assert!(
            rates_for_model(&remote_lm.model_id, ElementTier::Hydrogen).output_per_million > 0.0
        );

        let remote_compat = OpenAiCompatAdapter::new(
            Provider::Compatible,
            "https://gw.example.com/v1",
            Some("sk-remote".to_owned()), // gitleaks:allow (fake test value)
        )
        .unwrap()
        .parse_response("qwen3-coder", &reply)
        .unwrap();
        assert_eq!(remote_compat.model_id, "qwen3-coder");
        assert!(
            rates_for_model(&remote_compat.model_id, ElementTier::Hydrogen).output_per_million
                > 0.0
        );

        // Fallback estimator ignores base64 image size and uses a fixed 1,000-token allowance.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = json!({
            "model": "vision-local",
            "choices": [{"finish_reason": "stop", "message": {"content": "I see a desktop."}}]
        })
        .to_string();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 256 * 1024];
            let _ = sock.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        });

        let img_path = std::env::temp_dir().join(format!("saydo-img-{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&img_path, vec![0x89u8; 120 * 1024]).unwrap();
        let req = ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: String::new(),
            messages: vec![Message {
                role: Role::Tool,
                text: String::new(),
                tool_calls: Vec::new(),
                tool_results: vec![ToolResult {
                    call_id: "c1".to_owned(),
                    name: "computer".to_owned(),
                    ok: true,
                    output: "captured".to_owned(),
                    images: vec![ImageAttachment {
                        path: img_path.clone(),
                        mime_type: "image/png".to_owned(),
                    }],
                }],
            }],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(Provider::Compatible),
                model: Some("vision-local".to_owned()),
                effort: None,
            },
        };
        let adapter =
            OpenAiCompatAdapter::new(Provider::Compatible, format!("http://{addr}/v1"), None)
                .unwrap();
        let res = adapter.generate(&req).await.unwrap();
        let _ = std::fs::remove_file(&img_path);
        assert_eq!(res.model_id, "compatible:vision-local");
        assert_eq!(res.usage.input_tokens, 3 + 1_000);
        assert_eq!(res.usage.output_tokens, 4);
    }

    #[tokio::test]
    async fn streams_sse_utf8_tools_usage_and_stream_options_per_provider() {
        use crate::stream::{DraftSink, with_draft_sink};
        use crate::types::Message;
        use saydo_core::{ElementTier, ModelChoice, ThinkingLevel};
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let make_req = |provider| ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: String::new(),
            messages: vec![Message::text(Role::User, "hi")],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(provider),
                model: Some("demo-model".to_owned()),
                effort: None,
            },
        };

        async fn serve_once(
            chunks: Vec<Vec<u8>>,
        ) -> (std::net::SocketAddr, tokio::task::JoinHandle<String>) {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let handle = tokio::spawn(async move {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 64 * 1024];
                let n = sock.read(&mut buf).await.unwrap();
                let req_text = String::from_utf8_lossy(&buf[..n]).into_owned();
                let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                sock.write_all(header.as_bytes()).await.unwrap();
                for chunk in chunks {
                    sock.write_all(&chunk).await.unwrap();
                    sock.flush().await.unwrap();
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                req_text
            });
            (addr, handle)
        }

        // Split multi-byte UTF-8 ("café 🚀") right inside 'é' (0xC3 0xA9) and '🚀'.
        let full_event = "data: {\"model\":\"demo-model\",\"choices\":[{\"delta\":{\"content\":\"café 🚀\"}}]}\n\n".as_bytes();
        let split_at = full_event.iter().position(|&b| b == 0xC3).unwrap() + 1;
        let part1 = full_event[..split_at].to_vec();
        let part2 = full_event[split_at..].to_vec();

        let chunks = vec![
            b": keepalive\n\n".to_vec(),
            part1,
            part2,
            b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"type\":\"function\",\"function\":{\"name\":\"read_\",\"arguments\":\"{\\\"path\\\":\"}},{\"index\":1,\"id\":\"c2\",\"type\":\"function\",\"function\":{\"name\":\"ping\",\"arguments\":\"{}\"}}]}}]}\n\n".to_vec(),
            b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"file\",\"arguments\":\"\\\"a.rs\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n".to_vec(),
            b"data: {\"model\":\"demo-model\",\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"prompt_tokens_details\":{\"cached_tokens\":4},\"completion_tokens\":8,\"completion_tokens_details\":{\"reasoning_tokens\":3}}}\n\n".to_vec(),
            b"data: [DONE]\n\n".to_vec(),
        ];

        for (provider, expects_stream_options) in [
            (Provider::OpenAi, true),
            (Provider::Mistral, false),
            (Provider::Compatible, false),
        ] {
            let (addr, handle) = serve_once(chunks.clone()).await;
            let adapter =
                OpenAiCompatAdapter::new(provider, format!("http://{addr}/v1"), None).unwrap();
            let seen = Arc::new(Mutex::new(Vec::<String>::new()));
            let log = Arc::clone(&seen);
            let sink: DraftSink = Arc::new(move |s| log.lock().unwrap().push(s.to_owned()));
            let res = with_draft_sink(sink, adapter.generate(&make_req(provider)))
                .await
                .unwrap();
            let raw_req = handle.await.unwrap();
            let raw_headers = raw_req
                .split("\r\n\r\n")
                .next()
                .unwrap()
                .to_ascii_lowercase();
            assert!(
                raw_headers.contains("accept: text/event-stream\r\n"),
                "expected exact Accept: text/event-stream header, got:\n{raw_headers}"
            );
            assert!(
                raw_headers.contains("user-agent: saydo/"),
                "expected saydo User-Agent header, got:\n{raw_headers}"
            );
            let body: Value =
                serde_json::from_str(raw_req.split("\r\n\r\n").nth(1).unwrap()).unwrap();
            assert_eq!(body["stream"], json!(true));
            assert_eq!(
                body.get("stream_options").is_some(),
                expects_stream_options,
                "provider={provider:?}"
            );
            assert_eq!(res.text, "café 🚀");
            assert!(
                !seen.lock().unwrap().is_empty(),
                "expected draft sink update for {provider:?}"
            );
            assert_eq!(res.tool_calls.len(), 2);
            assert_eq!(res.tool_calls[0].id, "c1");
            assert_eq!(res.tool_calls[0].name, "read_file");
            assert_eq!(res.tool_calls[0].arguments, json!({"path": "a.rs"}));
            assert_eq!(res.tool_calls[1].name, "ping");
            assert_eq!(res.tool_calls[1].arguments, json!({}));
            assert_eq!(
                (
                    res.usage.input_tokens,
                    res.usage.cached_input_tokens,
                    res.usage.output_tokens,
                    res.usage.thinking_tokens
                ),
                (10, 4, 8, 3)
            );
        }
    }

    #[tokio::test]
    async fn streams_reasoning_status_and_handles_reasoning_only_fallback() {
        use crate::stream::{DraftSink, StatusSink, with_draft_sink, with_status_sink};
        use crate::types::Message;
        use saydo_core::{ElementTier, ModelChoice, ThinkingLevel};
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let req = ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: String::new(),
            messages: vec![Message::text(Role::User, "hi")],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(Provider::Compatible),
                model: Some("moonshotai/kimi-k3.1-pro".to_owned()),
                effort: None,
            },
        };

        async fn serve_sse(body: &'static str) -> std::net::SocketAddr {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 16 * 1024];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
            addr
        }

        // Case 1: reasoning followed by content.
        let addr = serve_sse(concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Checking context.\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hello from NIM.\"}}]}\n\n",
            "data: [DONE]\n\n"
        ))
        .await;
        let adapter =
            OpenAiCompatAdapter::new(Provider::Compatible, format!("http://{addr}/v1"), None)
                .unwrap();
        let statuses = Arc::new(Mutex::new(Vec::<String>::new()));
        let drafts = Arc::new(Mutex::new(Vec::<String>::new()));
        let status_log = Arc::clone(&statuses);
        let draft_log = Arc::clone(&drafts);
        let status_sink: StatusSink =
            Arc::new(move |s| status_log.lock().unwrap().push(s.to_owned()));
        let draft_sink: DraftSink = Arc::new(move |s| draft_log.lock().unwrap().push(s.to_owned()));
        let res = with_status_sink(
            status_sink,
            with_draft_sink(draft_sink, adapter.generate(&req)),
        )
        .await
        .unwrap();
        assert_eq!(res.text, "Hello from NIM.");
        let seen_statuses = statuses.lock().unwrap().clone();
        assert!(
            seen_statuses
                .iter()
                .any(|s| s == "Connected · waiting for model…"),
            "statuses={seen_statuses:?}"
        );
        assert!(
            seen_statuses.iter().any(|s| s.starts_with("Reasoning…")),
            "statuses={seen_statuses:?}"
        );
        let seen_drafts = drafts.lock().unwrap().clone();
        assert!(
            seen_drafts.iter().any(|d| d.contains("Hello from NIM.")),
            "drafts={seen_drafts:?}"
        );

        // Case 2: reasoning-only completion with finish_reason="length".
        let addr = serve_sse(concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Still thinking through the steps.\"},\"finish_reason\":\"length\"}]}\n\n",
            "data: [DONE]\n\n"
        ))
        .await;
        let adapter =
            OpenAiCompatAdapter::new(Provider::Compatible, format!("http://{addr}/v1"), None)
                .unwrap();
        let res = adapter.generate(&req).await.unwrap();
        assert!(res.text.contains("reasoning only"), "got: {}", res.text);
        assert!(
            res.text.contains("Still thinking through the steps."),
            "got: {}",
            res.text
        );
    }

    #[tokio::test]
    async fn sse_mid_stream_error_timeout_and_connect_error_are_reported_clearly() {
        use crate::types::Message;
        use saydo_core::{ElementTier, ModelChoice, ThinkingLevel};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let req = |provider| ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: String::new(),
            messages: vec![Message::text(Role::User, "hi")],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(provider),
                model: Some("demo-model".to_owned()),
                effort: None,
            },
        };

        // 1. Mid-stream error event.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 16 * 1024];
            let _ = sock.read(&mut buf).await;
            let body = "data: {\"error\":{\"message\":\"rate limited\"}}\n\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        });
        let adapter =
            OpenAiCompatAdapter::new(Provider::Compatible, format!("http://{addr}/v1"), None)
                .unwrap();
        let err = adapter
            .generate(&req(Provider::Compatible))
            .await
            .unwrap_err();
        assert!(
            matches!(err, ProviderError::ApiStatus { status: 502, ref body } if body.contains("rate limited")),
            "unexpected error: {err}"
        );

        // 2. Silent socket idle timeout strips query string secrets from the error.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 16 * 1024];
            let _ = sock.read(&mut buf).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
        });
        let adapter = OpenAiCompatAdapter::new(
            Provider::Compatible,
            format!("http://{addr}/v1?api_key=secret-value"), // gitleaks:allow (fake test value)
            None,
        )
        .unwrap()
        .with_read_timeout(Duration::from_millis(200))
        .unwrap();
        let msg = adapter
            .generate(&req(Provider::Compatible))
            .await
            .unwrap_err()
            .to_string();
        server.abort();
        assert!(msg.contains("request timed out"), "got: {msg}");
        assert!(!msg.contains("secret-value"), "secret leaked: {msg}");

        // 3. Connection refused (keep default connect timeout so Windows returns WSAECONNREFUSED).
        let closed_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_addr = closed_listener.local_addr().unwrap();
        drop(closed_listener);
        let adapter = OpenAiCompatAdapter::new(
            Provider::Compatible,
            format!("http://{closed_addr}/v1"),
            None,
        )
        .unwrap();
        let msg = adapter
            .generate(&req(Provider::Compatible))
            .await
            .unwrap_err()
            .to_string();
        assert!(msg.contains("could not connect"), "got: {msg}");
    }
}
