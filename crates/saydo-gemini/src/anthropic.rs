//! Anthropic Messages API adapter (`POST /v1/messages`) with client tool use.

use crate::adapter::{ModelAdapter, ModelAdapterFuture, image_base64};
use crate::error::ProviderError;
use crate::retry::{DEFAULT_RETRY_BASE, send_with_retry};
use crate::stream::StatusWriter;
use crate::types::{ModelRequest, ModelResponse, Role, ThinkingLevel, ToolCall};
use saydo_core::{Provider, TokenUsage};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Anthropic API version sent on every request.
pub const API_VERSION: &str = "2026-10-21";
/// Public Anthropic API root.
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1";
const MAX_TOKENS: u32 = 16_000;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// Live client for Claude models.
#[derive(Clone)]
pub struct AnthropicAdapter {
    api_key: String,
    base_url: String,
    client: reqwest::Client,
    retry_base: Duration,
}

impl std::fmt::Debug for AnthropicAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnthropicAdapter")
            .field("api_key", &"[REDACTED]")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl AnthropicAdapter {
    /// Creates a client for `api.anthropic.com`.
    pub fn new(api_key: impl Into<String>) -> Result<Self, ProviderError> {
        let api_key = api_key.into();
        if api_key.trim().is_empty() {
            return Err(ProviderError::MissingApiKey);
        }
        Ok(Self {
            api_key,
            base_url: DEFAULT_BASE_URL.to_owned(),
            client: reqwest::Client::builder()
                .timeout(REQUEST_TIMEOUT)
                .build()?,
            retry_base: DEFAULT_RETRY_BASE,
        })
    }

    #[cfg(test)]
    fn with_retry_base(mut self, base: Duration) -> Self {
        self.retry_base = base;
        self
    }

    /// Overrides the API root (a proxy or a local test server).
    #[must_use]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_owned();
        self
    }

    /// The model this request runs on: the pinned one, else the tier's Claude model.
    #[must_use]
    pub fn model_for(request: &ModelRequest) -> &str {
        request.choice.model.as_deref().unwrap_or_else(|| {
            Provider::Anthropic
                .tier_model(request.tier)
                .unwrap_or("claude-sonnet-5-5")
        })
    }

    /// Builds the JSON body of `POST /v1/messages`.
    ///
    /// Thinking blocks are not replayed: Saydo rebuilds the tail of the prompt on every turn,
    /// which fails the API's history check for them, and a history without any of them is
    /// always accepted.
    // ponytail: earlier reasoning is dropped between tool calls. Replay the raw assistant
    // content once the prompt tail is append-only.
    #[must_use]
    pub fn build_payload(request: &ModelRequest) -> Value {
        let model = Self::model_for(request);
        let mut payload = json!({
            "model": model,
            "max_tokens": crate::stream::current_max_tokens().unwrap_or(MAX_TOKENS),
            "system": [{
                "type": "text",
                "text": request.system_prefix,
                "cache_control": {"type": "ephemeral"}
            }],
            "messages": messages(request),
            "cache_control": {"type": "ephemeral"},
        });
        if request.system_prefix.trim().is_empty() {
            payload.as_object_mut().map(|body| body.remove("system"));
        }
        if !request.hydrated_tools.is_empty() {
            let tools: Vec<Value> = request
                .hydrated_tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.parameters,
                    })
                })
                .collect();
            payload["tools"] = Value::Array(tools);
            if request.tools_disabled {
                payload["tool_choice"] = json!({"type": "none"});
            }
        }
        if saydo_core::claude_takes_effort(model) {
            let effort = match request.thinking_level {
                // `xhigh` arrived with Claude Opus 4.7.
                ThinkingLevel::Extra if model.contains("-4-6") => "high",
                level => level.as_str(),
            };
            payload["output_config"] = json!({"effort": effort});
        }
        if wants_fallback(model) {
            payload["fallbacks"] = json!("default");
        }
        payload
    }

    /// Parses a Messages API response body.
    pub fn parse_response(requested: &str, body: &Value) -> Result<ModelResponse, ProviderError> {
        let blocks = body
            .get("content")
            .and_then(Value::as_array)
            .ok_or_else(|| ProviderError::Decode("response has no `content`".to_owned()))?;
        let mut text_parts = Vec::new();
        let mut tool_calls = Vec::new();
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(text) = block.get("text").and_then(Value::as_str) {
                        text_parts.push(text.to_owned());
                    }
                }
                Some("tool_use") => tool_calls.push(ToolCall {
                    id: block["id"].as_str().unwrap_or_default().to_owned(),
                    name: block["name"].as_str().unwrap_or_default().to_owned(),
                    arguments: block.get("input").cloned().unwrap_or_else(|| json!({})),
                }),
                _ => {}
            }
        }
        let stop = body.get("stop_reason").and_then(Value::as_str);
        if stop == Some("refusal") {
            let category = body
                .pointer("/stop_details/category")
                .and_then(Value::as_str)
                .unwrap_or("policy");
            tool_calls.clear();
            text_parts.push(format!("[the model declined this request: {category}]"));
        } else if text_parts.iter().all(|t| t.trim().is_empty()) && tool_calls.is_empty() {
            text_parts.push(format!(
                "[model returned no content: {}]",
                stop.unwrap_or("no reason given")
            ));
        }

        let usage = body
            .get("usage")
            .map(parse_anthropic_usage)
            .unwrap_or_default();
        Ok(ModelResponse {
            text: text_parts.join("\n"),
            tool_calls,
            usage,
            model_id: body
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or(requested)
                .to_owned(),
        })
    }
}

/// Parses an Anthropic `usage` object (shared by `AnthropicAdapter` and Claude Code BYOA),
/// folding cache reads and 5m/1h cache writes into `input_tokens` while tracking each tier.
pub(crate) fn parse_anthropic_usage(usage: &Value) -> TokenUsage {
    let n = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
    let cached = n("cache_read_input_tokens");
    let cache_write_total = n("cache_creation_input_tokens");
    let write_1h = usage
        .pointer("/cache_creation/ephemeral_1h_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let write_5m = usage
        .pointer("/cache_creation/ephemeral_5m_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| cache_write_total.saturating_sub(write_1h));
    TokenUsage {
        input_tokens: n("input_tokens")
            + cached
            + cache_write_total.max(write_5m.saturating_add(write_1h)),
        cached_input_tokens: cached,
        cache_write_5m_tokens: write_5m,
        cache_write_1h_tokens: write_1h,
        output_tokens: n("output_tokens"),
        thinking_tokens: 0,
    }
}

impl ModelAdapter for AnthropicAdapter {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        Box::pin(async move {
            let model = Self::model_for(request);
            let payload = Self::build_payload(request);
            let started = Instant::now();
            let mut status_writer = StatusWriter::current();
            let resp = send_with_retry(
                "anthropic",
                model,
                self.retry_base,
                started,
                Some(&mut status_writer),
                |idempotency_key| {
                    let mut call = self
                        .client
                        .post(format!("{}/messages", self.base_url))
                        .header("x-api-key", &self.api_key)
                        .header("anthropic-version", API_VERSION)
                        .header("Idempotency-Key", idempotency_key);
                    if wants_fallback(model) {
                        call = call.header("anthropic-beta", FALLBACK_BETA);
                    }
                    call.json(&payload)
                },
            )
            .await?;
            let status = resp.status();
            let raw = resp.text().await?;
            if !status.is_success() {
                return Err(ProviderError::ApiStatus {
                    status: status.as_u16(),
                    body: raw,
                });
            }
            Self::parse_response(model, &serde_json::from_str(&raw)?)
        })
    }
}

/// Saydo turns as Messages API turns. Adjacent turns of one role are merged, and in a user
/// turn the tool results come first, as the API requires.
fn messages(request: &ModelRequest) -> Vec<Value> {
    let mut turns: Vec<(&str, Vec<Value>)> = Vec::new();
    for msg in &request.messages {
        let text = (!msg.text.trim().is_empty()).then(|| json!({"type": "text", "text": msg.text}));
        let (role, blocks): (&str, Vec<Value>) = match msg.role {
            Role::Model => (
                "assistant",
                text.into_iter()
                    .chain(msg.tool_calls.iter().map(|call| {
                        json!({
                            "type": "tool_use",
                            "id": call.id,
                            "name": call.name,
                            "input": call.arguments,
                        })
                    }))
                    .collect(),
            ),
            Role::Tool => (
                "user",
                msg.tool_results
                    .iter()
                    .map(|result| {
                        let mut content = vec![json!({"type": "text", "text": result.output})];
                        content.extend(result.images.iter().filter_map(|img| {
                            Some(json!({
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": img.mime_type,
                                    "data": image_base64(img)?,
                                }
                            }))
                        }));
                        let mut block = json!({
                            "type": "tool_result",
                            "tool_use_id": result.call_id,
                            "content": content,
                        });
                        if !result.ok {
                            block["is_error"] = json!(true);
                        }
                        block
                    })
                    .collect(),
            ),
            Role::User | Role::System => ("user", text.into_iter().collect()),
        };
        if blocks.is_empty() {
            continue;
        }
        match turns.last_mut() {
            Some((last, merged)) if *last == role => merged.extend(blocks),
            _ => turns.push((role, blocks)),
        }
    }
    turns
        .into_iter()
        .map(|(role, mut blocks)| {
            blocks.sort_by_key(|b| b["type"] != "tool_result");
            json!({"role": role, "content": blocks})
        })
        .collect()
}

/// Models that decline some requests by policy; the API then retries on a fallback model.
fn wants_fallback(model: &str) -> bool {
    [
        "claude-opus-5",
        "claude-sonnet-5-5",
        "claude-fable-5-",
        "claude-mythos-5-",
    ]
    .iter()
    .any(|prefix| model.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Message, ToolResult, ToolSchema};
    use saydo_core::{ElementTier, ModelChoice};

    fn request(messages: Vec<Message>) -> ModelRequest {
        ModelRequest {
            tier: ElementTier::Carbon,
            thinking_level: ThinkingLevel::High,
            system_prefix: "You are Saydo.".to_owned(),
            prefix_fingerprint: String::new(),
            messages,
            hydrated_tools: vec![ToolSchema {
                name: "read_file".to_owned(),
                description: "Read a file".to_owned(),
                parameters: json!({"type": "object", "properties": {}}),
            }],
            tools_disabled: false,
            choice: ModelChoice::default(),
        }
    }

    #[test]
    fn a_tool_loop_maps_to_messages_with_results_first_and_the_tier_model() {
        let mut model_turn = Message::text(Role::Model, "Let me look.");
        model_turn.tool_calls.push(ToolCall {
            id: "toolu_1".to_owned(),
            name: "read_file".to_owned(),
            arguments: json!({"path": "a.txt"}),
        });
        let tool_turn = Message {
            role: Role::Tool,
            text: String::new(),
            tool_calls: Vec::new(),
            tool_results: vec![ToolResult {
                call_id: "toolu_1".to_owned(),
                name: "read_file".to_owned(),
                ok: false,
                output: "not found".to_owned(),
                images: Vec::new(),
            }],
        };
        let req = request(vec![
            Message::text(Role::User, "Read a.txt"),
            model_turn,
            Message::text(Role::System, "Budget note"),
            tool_turn,
        ]);
        let body = AnthropicAdapter::build_payload(&req);
        assert_eq!(body["model"], "claude-sonnet-5-5");
        assert_eq!(body["output_config"]["effort"], "high");
        assert_eq!(body["fallbacks"], "default");
        assert!(body.get("temperature").is_none() && body.get("thinking").is_none());
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[1]["content"][1]["type"], "tool_use");
        // The steering note and the tool result share one user turn, result first.
        assert_eq!(msgs[2]["content"][0]["type"], "tool_result");
        assert_eq!(msgs[2]["content"][0]["is_error"], true);
        assert_eq!(msgs[2]["content"][1]["text"], "Budget note");
        assert_eq!(body["tools"][0]["input_schema"]["type"], "object");

        let mut off = req.clone();
        off.tools_disabled = true;
        off.choice.model = Some("claude-haiku-4-5".to_owned());
        let body = AnthropicAdapter::build_payload(&off);
        assert_eq!(body["tool_choice"]["type"], "none");
        assert!(body.get("output_config").is_none() && body.get("fallbacks").is_none());
    }

    #[test]
    fn a_response_with_cache_reads_counts_them_as_input_and_a_refusal_drops_calls() {
        let body = json!({
            "model": "claude-sonnet-5-5",
            "stop_reason": "tool_use",
            "content": [
                {"type": "thinking", "thinking": ""},
                {"type": "text", "text": "Checking."},
                {"type": "tool_use", "id": "toolu_9", "name": "read_file", "input": {"path": "b"}}
            ],
            "usage": {"input_tokens": 10, "cache_read_input_tokens": 90,
                      "cache_creation_input_tokens": 0, "output_tokens": 5}
        });
        let r = AnthropicAdapter::parse_response("x", &body).unwrap();
        assert_eq!(r.text, "Checking.");
        assert_eq!(r.tool_calls[0].arguments["path"], "b");
        assert_eq!(
            (r.usage.input_tokens, r.usage.cached_input_tokens),
            (100, 90)
        );
        assert_eq!(r.model_id, "claude-sonnet-5-5");

        let refused = json!({"stop_reason": "refusal", "stop_details": {"category": "cyber"},
                             "content": [{"type": "tool_use", "id": "t", "name": "n", "input": {}}]});
        let r = AnthropicAdapter::parse_response("claude-opus-5-5", &refused).unwrap();
        assert!(r.tool_calls.is_empty() && r.text.contains("cyber"));
    }

    #[test]
    fn only_current_models_get_effort() {
        assert!(
            saydo_core::claude_takes_effort("claude-opus-5-5")
                && saydo_core::claude_takes_effort("claude-sonnet-4-6")
        );
        assert!(
            !saydo_core::claude_takes_effort("claude-sonnet-4-5-20250929")
                && !saydo_core::claude_takes_effort("claude-sonnet-4-20250514")
        );
        assert!(!saydo_core::claude_takes_effort(
            "claude-3-5-haiku-20241022"
        ));
    }

    #[test]
    fn parse_response_tracks_1h_and_5m_cache_creation_tokens() {
        let body = json!({
            "model": "claude-sonnet-4-6",
            "stop_reason": "end_turn",
            "content": [{"type": "text", "text": "Done."}],
            "usage": {
                "input_tokens": 100,
                "cache_read_input_tokens": 500,
                "cache_creation_input_tokens": 1400,
                "cache_creation": {
                    "ephemeral_5m_input_tokens": 400,
                    "ephemeral_1h_input_tokens": 1000
                },
                "output_tokens": 50
            }
        });
        let r = AnthropicAdapter::parse_response("claude-sonnet-4-6", &body).unwrap();
        assert_eq!(r.usage.input_tokens, 2000);
        assert_eq!(r.usage.cached_input_tokens, 500);
        assert_eq!(r.usage.cache_write_5m_tokens, 400);
        assert_eq!(r.usage.cache_write_1h_tokens, 1000);
        assert_eq!(r.usage.output_tokens, 50);
    }

    #[tokio::test]
    async fn retries_transient_503_with_same_idempotency_key() {
        let err_body = r#"{"error":{"type":"overloaded_error","message":"try again"}}"#;
        let first_resp = format!(
            "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nRetry-After: 0\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{err_body}",
            err_body.len()
        );
        let ok_body = r#"{"model":"claude-sonnet-5-5","stop_reason":"end_turn","content":[{"type":"text","text":"Recovered."}],"usage":{"input_tokens":5,"output_tokens":2}}"#;
        let second_resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ok_body}",
            ok_body.len()
        );
        let (addr, seen_keys, server) =
            crate::retry::test_helpers::spawn_503_then_ok_server(first_resp, second_resp).await;

        let adapter = AnthropicAdapter::new("test-key")
            .unwrap()
            .with_base_url(format!("http://{addr}"))
            .with_retry_base(Duration::from_millis(5));
        let req = ModelRequest {
            tier: ElementTier::Carbon,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "Be brief.".to_owned(),
            prefix_fingerprint: "fp-test".to_owned(),
            messages: vec![Message::text(Role::User, "Hello")],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(Provider::Anthropic),
                model: Some("claude-sonnet-5-5".to_owned()),
                effort: None,
            },
        };

        let resp = adapter.generate(&req).await.unwrap();
        server.await.unwrap();

        assert_eq!(resp.text, "Recovered.");
        let keys = seen_keys.lock().unwrap().clone();
        assert_eq!(keys.len(), 2);
        assert_eq!(
            keys[0], keys[1],
            "Anthropic retries must reuse the same Idempotency-Key"
        );
        assert!(keys[0].starts_with("saydo-"));
    }
}
