use crate::error::ProviderError;
use crate::types::{
    GeminiApiMode, Message, ModelRequest, ModelResponse, Role, ThinkingLevel, ToolCall,
};
use saydo_core::TokenUsage;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Boxed future alias avoiding proc-macro `async-trait` dependencies.
pub type ModelAdapterFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ModelResponse, ProviderError>> + Send + 'a>>;

/// Provider-neutral seam between `saydo-orchestrator` and underlying LLM backends.
pub trait ModelAdapter: Send + Sync {
    /// Executes one reasoning turn against the model backend.
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a>;
}

/// Prefix of call ids invented locally when the provider sends none.
const LOCAL_CALL_ID: &str = "vcall_";
static NEXT_CALL_ID: AtomicU64 = AtomicU64::new(1);

/// Raw model turns keyed by the id of their first function call.
type ReplayStore = HashMap<String, Value>;
const MAX_REPLAY_TURNS: usize = 512;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

/// Live HTTP client targeting Google's Gemini 4 APIs (`Interactions` and `GenerateContent`).
#[derive(Clone)]
pub struct Gemini4Adapter {
    api_key: String,
    base_url: String,
    mode: GeminiApiMode,
    client: reqwest::Client,
    /// Model turns that called functions, exactly as the API returned them (thought signatures
    /// included). The API wants them replayed unchanged in later stateless requests.
    // ponytail: in-process map, emptied when it reaches MAX_REPLAY_TURNS. Carry the raw turn
    // inside `Message` if tasks ever resume across processes.
    replay: Arc<Mutex<ReplayStore>>,
}

impl std::fmt::Debug for Gemini4Adapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gemini4Adapter")
            .field("api_key", &"[REDACTED]")
            .field("base_url", &self.base_url)
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

impl Gemini4Adapter {
    /// Creates a new `Gemini4Adapter` using `generativelanguage.googleapis.com`.
    pub fn new(api_key: impl Into<String>, mode: GeminiApiMode) -> Result<Self, ProviderError> {
        let key = api_key.into();
        if key.trim().is_empty() {
            return Err(ProviderError::MissingApiKey);
        }
        Ok(Self {
            api_key: key,
            base_url: "https://generativelanguage.googleapis.com/v1beta".to_owned(),
            mode,
            client: reqwest::Client::builder()
                .timeout(REQUEST_TIMEOUT)
                .build()?,
            replay: Arc::default(),
        })
    }

    /// Reads `GEMINI_API_KEY` from the host environment.
    pub fn from_env(mode: GeminiApiMode) -> Result<Self, ProviderError> {
        let key = std::env::var("GEMINI_API_KEY").map_err(|_| ProviderError::MissingApiKey)?;
        Self::new(key, mode)
    }

    /// Overrides the base endpoint URL (useful for proxies or local test servers).
    #[must_use]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_owned();
        self
    }

    /// Builds the JSON payload for a stateless `POST /v1beta/interactions`.
    #[must_use]
    pub fn build_interactions_payload(request: &ModelRequest) -> Value {
        interactions_payload(request, &ReplayStore::new())
    }

    /// Builds the JSON payload for `POST /v1beta/models/{model}:generateContent`.
    #[must_use]
    pub fn build_generate_content_payload(request: &ModelRequest) -> Value {
        generate_content_payload(request, &ReplayStore::new())
    }

    /// Parses a Gemini 4 JSON response from either `Interactions` (`steps` + `usage`) or
    /// `generateContent` (`candidates` + `usageMetadata`).
    ///
    /// A response that carries no text and no function call (safety stop, token limit) is
    /// returned as a short bracketed note so its usage is still accounted for.
    pub fn parse_response(model_id: &str, body: &Value) -> Result<ModelResponse, ProviderError> {
        let mut text_parts = Vec::new();
        let mut tool_calls = Vec::new();
        let usage;
        let stop_reason;

        if let Some(steps) = body.get("steps").and_then(Value::as_array) {
            usage = parse_interaction_usage(body.get("usage"));
            stop_reason = body.get("status").and_then(Value::as_str);
            for step in steps {
                match step.get("type").and_then(Value::as_str) {
                    Some("function_call") => tool_calls.extend(parse_function_call(step)),
                    Some("model_output") => match step.get("content") {
                        Some(Value::String(text)) => text_parts.push(text.clone()),
                        Some(Value::Array(blocks)) => text_parts.extend(
                            blocks
                                .iter()
                                .filter_map(|b| b.get("text").and_then(Value::as_str))
                                .map(ToOwned::to_owned),
                        ),
                        _ => {}
                    },
                    _ => {}
                }
            }
        } else if let Some(candidate) = body.get("candidates").and_then(|c| c.get(0)) {
            usage = parse_usage_metadata(body.get("usageMetadata"));
            stop_reason = candidate.get("finishReason").and_then(Value::as_str);
            let parts = candidate
                .get("content")
                .and_then(|content| content.get("parts"))
                .and_then(Value::as_array);
            for part in parts.into_iter().flatten() {
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    text_parts.push(text.to_owned());
                }
                tool_calls.extend(part.get("functionCall").and_then(parse_function_call));
            }
        } else {
            return Err(ProviderError::Decode(format!(
                "response has neither `steps` nor `candidates`: {body}"
            )));
        }

        if text_parts.is_empty() && tool_calls.is_empty() {
            text_parts.push(format!(
                "[model returned no content: {}]",
                stop_reason.unwrap_or("no reason given")
            ));
        }

        Ok(ModelResponse {
            text: text_parts.join("\n"),
            tool_calls,
            usage,
            model_id: model_id.to_owned(),
        })
    }

    /// Remembers the raw model turn of a response that called functions.
    fn remember_turn(&self, body: &Value, response: &ModelResponse) {
        let Some(first_call) = response.tool_calls.first() else {
            return;
        };
        let raw = if let Some(steps) = body.get("steps").and_then(Value::as_array) {
            let model_steps: Vec<Value> = steps
                .iter()
                .filter(|step| {
                    matches!(
                        step.get("type").and_then(Value::as_str),
                        Some("thought" | "function_call" | "model_output")
                    )
                })
                .cloned()
                .collect();
            Value::Array(model_steps)
        } else if let Some(content) = body
            .get("candidates")
            .and_then(|c| c.get(0))
            .and_then(|c0| c0.get("content"))
        {
            let mut content = content.clone();
            content["role"] = json!("model");
            content
        } else {
            return;
        };
        if let Ok(mut store) = self.replay.lock() {
            if store.len() >= MAX_REPLAY_TURNS {
                store.clear();
            }
            store.insert(first_call.id.clone(), raw);
        }
    }
}

impl ModelAdapter for Gemini4Adapter {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        Box::pin(async move {
            let model_id = request.model_id();
            let (url, payload) = {
                let empty = ReplayStore::new();
                let guard = self.replay.lock();
                let store = guard.as_deref().unwrap_or(&empty);
                match self.mode {
                    GeminiApiMode::Interactions => (
                        format!("{}/interactions", self.base_url),
                        interactions_payload(request, store),
                    ),
                    GeminiApiMode::GenerateContent => (
                        format!("{}/models/{model_id}:generateContent", self.base_url),
                        generate_content_payload(request, store),
                    ),
                }
            };

            let resp = self
                .client
                .post(url)
                .header("x-goog-api-key", &self.api_key)
                .json(&payload)
                .send()
                .await?;

            let status = resp.status();
            let raw_body = resp.text().await?;
            if !status.is_success() {
                return Err(ProviderError::ApiStatus {
                    status: status.as_u16(),
                    body: raw_body,
                });
            }

            let json_val: Value = serde_json::from_str(&raw_body)?;
            let mut response = Self::parse_response(model_id, &json_val)?;
            if response.usage.total_tokens() == 0 {
                // No usage block: charge an estimate (~4 chars per token) rather than nothing,
                // so the budget breaker never runs blind.
                response.usage.input_tokens = (payload.to_string().len() as u64).div_ceil(4);
                response.usage.output_tokens = (response.text.len() as u64).div_ceil(4);
            }
            self.remember_turn(&json_val, &response);
            Ok(response)
        })
    }
}

fn text_block(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(char::from(TABLE[((triple >> 18) & 0x3f) as usize]));
        out.push(char::from(TABLE[((triple >> 12) & 0x3f) as usize]));
        out.push(if chunk.len() > 1 {
            char::from(TABLE[((triple >> 6) & 0x3f) as usize])
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            char::from(TABLE[(triple & 0x3f) as usize])
        } else {
            '='
        });
    }
    out
}

pub(crate) fn image_base64(img: &crate::types::ImageAttachment) -> Option<String> {
    let bytes = std::fs::read(&img.path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some(encode_base64(&bytes))
}

/// Raw provider turn recorded for this model message, if any.
fn replayed<'a>(msg: &Message, replay: &'a ReplayStore) -> Option<&'a Value> {
    replay.get(&msg.tool_calls.first()?.id)
}

fn tool_declarations(request: &ModelRequest) -> Vec<Value> {
    request
        .hydrated_tools
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "parameters": t.parameters
            })
        })
        .collect()
}

/// Stateless Interactions request: the whole history is sent as typed steps and nothing is
/// stored server-side (`store: false`).
fn interactions_payload(request: &ModelRequest, replay: &ReplayStore) -> Value {
    let mut steps: Vec<Value> = Vec::new();
    for msg in &request.messages {
        match msg.role {
            Role::Model => {
                if let Some(raw) = replayed(msg, replay).and_then(Value::as_array) {
                    steps.extend(raw.iter().cloned());
                    continue;
                }
                if !msg.text.is_empty() {
                    steps.push(json!({
                        "type": "model_output",
                        "content": [text_block(&msg.text)]
                    }));
                }
                for call in &msg.tool_calls {
                    steps.push(json!({
                        "type": "function_call",
                        "id": call.id,
                        "name": call.name,
                        "arguments": call.arguments
                    }));
                }
            }
            Role::Tool => {
                for result in &msg.tool_results {
                    let mut result_blocks = vec![text_block(&result.output)];
                    for img in &result.images {
                        if let Some(data) = image_base64(img) {
                            result_blocks.push(json!({
                                "type": "image",
                                "mime_type": img.mime_type,
                                "data": data,
                            }));
                        }
                    }
                    steps.push(json!({
                        "type": "function_result",
                        "name": result.name,
                        "call_id": result.call_id,
                        "result": result_blocks
                    }));
                }
            }
            Role::User | Role::System => {
                // Consecutive user texts (prompt, steering, runtime tail) share one step.
                let merged = steps
                    .last_mut()
                    .filter(|last| last["type"] == "user_input")
                    .and_then(|last| last["content"].as_array_mut())
                    .map(|content| content.push(text_block(&msg.text)))
                    .is_some();
                if !merged {
                    steps.push(json!({
                        "type": "user_input",
                        "content": [text_block(&msg.text)]
                    }));
                }
            }
        }
    }

    let mut payload = json!({
        "model": request.model_id(),
        "system_instruction": request.system_prefix,
        "input": steps,
        "store": false,
        "generation_config": {
            "thinking_level": match request.thinking_level {
                ThinkingLevel::Low => "low",
                ThinkingLevel::Medium => "medium",
                ThinkingLevel::High => "high",
                ThinkingLevel::Extra => "xhigh",
            }
        },
    });
    if let Some(max_tokens) = crate::stream::current_max_tokens() {
        payload["generation_config"]["max_output_tokens"] = json!(max_tokens);
    }
    if !request.hydrated_tools.is_empty() {
        let tools: Vec<Value> = tool_declarations(request)
            .into_iter()
            .map(|mut tool| {
                tool["type"] = json!("function");
                tool
            })
            .collect();
        payload["tools"] = Value::Array(tools);
        if request.tools_disabled {
            payload["generation_config"]["tool_choice"] = json!("none");
        }
    }
    payload
}

fn generate_content_payload(request: &ModelRequest, replay: &ReplayStore) -> Value {
    let contents: Vec<Value> = request
        .messages
        .iter()
        .map(|msg| {
            replayed(msg, replay)
                .filter(|raw| raw.is_object())
                .cloned()
                .unwrap_or_else(|| message_to_gemini_content(msg))
        })
        .collect();
    let mut payload = json!({
        "system_instruction": {
            "parts": [{ "text": request.system_prefix }]
        },
        "contents": contents,
        "generationConfig": {
            "thinkingConfig": {
                "thinkingBudget": match request.thinking_level {
                    ThinkingLevel::Low => 1024,
                    ThinkingLevel::Medium => 4096,
                    ThinkingLevel::High => 16384,
                    ThinkingLevel::Extra => 32768,
                }
            }
        }
    });
    if let Some(max_tokens) = crate::stream::current_max_tokens() {
        payload["generationConfig"]["maxOutputTokens"] = json!(max_tokens);
    }

    if !request.hydrated_tools.is_empty() {
        payload["tools"] = json!([{ "functionDeclarations": tool_declarations(request) }]);
        if request.tools_disabled {
            payload["toolConfig"] = json!({ "functionCallingConfig": { "mode": "NONE" } });
        }
    }
    payload
}

fn message_to_gemini_content(msg: &Message) -> Value {
    let role = match msg.role {
        Role::System | Role::User | Role::Tool => "user",
        Role::Model => "model",
    };
    // Only ids the provider issued are sent back; locally invented ones mean nothing to it.
    let with_id = |mut part: Value, id: &str| {
        if !id.starts_with(LOCAL_CALL_ID) {
            part["id"] = json!(id);
        }
        part
    };

    let mut parts: Vec<Value> = Vec::new();
    if !msg.text.is_empty() {
        parts.push(json!({ "text": msg.text }));
    }
    for call in &msg.tool_calls {
        parts.push(json!({
            "functionCall": with_id(json!({ "name": call.name, "args": call.arguments }), &call.id)
        }));
    }
    for result in &msg.tool_results {
        parts.push(json!({
            "functionResponse": with_id(
                json!({
                    "name": result.name,
                    "response": { "ok": result.ok, "output": result.output }
                }),
                &result.call_id,
            )
        }));
        for img in &result.images {
            if let Some(data) = image_base64(img) {
                parts.push(json!({
                    "inlineData": {
                        "mimeType": img.mime_type,
                        "data": data,
                    }
                }));
            }
        }
    }

    if parts.is_empty() {
        parts.push(json!({ "text": "" }));
    }

    json!({
        "role": role,
        "parts": parts
    })
}

/// Reads a function call from a generateContent `functionCall` object or an Interactions
/// `function_call` step. A missing id gets a process-unique local one.
fn parse_function_call(fc: &Value) -> Option<ToolCall> {
    let name = fc.get("name")?.as_str()?.to_owned();
    let arguments = fc
        .get("args")
        .or_else(|| fc.get("arguments"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let id = fc.get("id").and_then(Value::as_str).map_or_else(
        || {
            format!(
                "{LOCAL_CALL_ID}{}",
                NEXT_CALL_ID.fetch_add(1, Ordering::Relaxed)
            )
        },
        ToOwned::to_owned,
    );
    Some(ToolCall {
        id,
        name,
        arguments,
    })
}

fn count(meta: &Value, key: &str) -> u64 {
    meta.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn parse_usage_metadata(meta: Option<&Value>) -> TokenUsage {
    let Some(m) = meta else {
        return TokenUsage::default();
    };
    TokenUsage {
        input_tokens: count(m, "promptTokenCount"),
        cached_input_tokens: count(m, "cachedContentTokenCount"),
        output_tokens: count(m, "candidatesTokenCount"),
        thinking_tokens: count(m, "thoughtsTokenCount"),
        ..TokenUsage::default()
    }
}

fn parse_interaction_usage(usage: Option<&Value>) -> TokenUsage {
    let Some(u) = usage else {
        return TokenUsage::default();
    };
    TokenUsage {
        input_tokens: count(u, "total_input_tokens"),
        cached_input_tokens: count(u, "total_cached_tokens"),
        output_tokens: count(u, "total_output_tokens"),
        thinking_tokens: count(u, "total_thought_tokens"),
        ..TokenUsage::default()
    }
}

// Deterministic queue-backed mock `ModelAdapter` for offline TDD and `--simulate` runs.
#[derive(Debug, Default)]
pub struct MockScriptedAdapter {
    responses: Mutex<VecDeque<ModelResponse>>,
    recorded_requests: Mutex<Vec<ModelRequest>>,
}

impl MockScriptedAdapter {
    /// Creates a mock adapter seeded with ordered responses.
    #[must_use]
    pub fn new(responses: Vec<ModelResponse>) -> Self {
        Self {
            responses: Mutex::new(VecDeque::from(responses)),
            recorded_requests: Mutex::new(Vec::new()),
        }
    }

    /// Returns a snapshot of every `ModelRequest` observed so far.
    #[must_use]
    pub fn recorded_requests(&self) -> Vec<ModelRequest> {
        self.recorded_requests
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

impl ModelAdapter for MockScriptedAdapter {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        Box::pin(async move {
            if let Ok(mut guard) = self.recorded_requests.lock() {
                guard.push(request.clone());
            }
            let next = self
                .responses
                .lock()
                .map_err(|_| ProviderError::MockQueueEmpty)?
                .pop_front();
            next.ok_or(ProviderError::MockQueueEmpty)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Message, ThinkingLevel, ToolSchema};
    use saydo_core::{ElementTier, ModelChoice};

    #[test]
    fn builds_and_parses_gemini4_interactions_and_generate_content() {
        let req = ModelRequest {
            tier: ElementTier::Carbon,
            thinking_level: ThinkingLevel::High,
            system_prefix: "Constitution".to_owned(),
            prefix_fingerprint: "abc".to_owned(),
            messages: vec![Message::text(Role::User, "Check Cargo.toml")],
            hydrated_tools: vec![ToolSchema {
                name: "fs".to_owned(),
                description: "Jailed fs".to_owned(),
                parameters: json!({"type": "object"}),
            }],
            tools_disabled: false,
            choice: ModelChoice::default(),
        };

        // The answer turn keeps the tool list and switches calling off.
        let answer_turn = ModelRequest {
            tools_disabled: true,
            choice: ModelChoice::default(),
            ..req.clone()
        };
        let inter_off = Gemini4Adapter::build_interactions_payload(&answer_turn);
        assert_eq!(inter_off["tools"][0]["name"], "fs");
        assert_eq!(inter_off["generation_config"]["tool_choice"], "none");
        let gc_off = Gemini4Adapter::build_generate_content_payload(&answer_turn);
        assert_eq!(gc_off["tools"][0]["functionDeclarations"][0]["name"], "fs");
        assert_eq!(
            gc_off["toolConfig"]["functionCallingConfig"]["mode"],
            "NONE"
        );

        let inter = Gemini4Adapter::build_interactions_payload(&req);
        assert!(inter["generation_config"].get("tool_choice").is_none());
        assert_eq!(inter["model"], "gemini-4-carbon");
        assert_eq!(inter["system_instruction"], "Constitution");
        assert_eq!(inter["store"], false);
        assert_eq!(inter["generation_config"]["thinking_level"], "high");
        assert_eq!(inter["input"][0]["type"], "user_input");
        assert_eq!(inter["tools"][0]["type"], "function");
        assert_eq!(inter["tools"][0]["name"], "fs");

        let gc = Gemini4Adapter::build_generate_content_payload(&req);
        assert!(gc.get("toolConfig").is_none());
        assert_eq!(
            gc["generationConfig"]["thinkingConfig"]["thinkingBudget"],
            16384
        );

        let raw = json!({
            "candidates": [{
                "content": {
                    "parts": [
                        { "text": "Calling fs" },
                        { "functionCall": { "name": "fs", "args": { "action": "read", "path": "Cargo.toml" } } }
                    ]
                }
            }],
            "usageMetadata": {
                "promptTokenCount": 5000,
                "cachedContentTokenCount": 4200,
                "candidatesTokenCount": 60,
                "thoughtsTokenCount": 120
            }
        });
        let parsed = Gemini4Adapter::parse_response("gemini-4-carbon", &raw).unwrap();
        assert_eq!(parsed.tool_calls.len(), 1);
        assert_eq!(parsed.usage.cached_input_tokens, 4200);
        assert!((parsed.usage.cache_hit_ratio() - 0.84).abs() < 1e-9);
    }

    #[test]
    fn interactions_round_trip_replays_the_raw_model_turn_and_matches_results_by_call_id() {
        let body = json!({
            "status": "requires_action",
            "steps": [
                { "type": "thought", "signature": "sig-1" },
                { "type": "function_call", "id": "fc_1", "name": "fs",
                  "arguments": { "action": "list", "path": "." } }
            ],
            "usage": {
                "total_input_tokens": 900, "total_cached_tokens": 600,
                "total_output_tokens": 20, "total_thought_tokens": 30
            }
        });
        let parsed = Gemini4Adapter::parse_response("gemini-4-hydrogen", &body).unwrap();
        assert_eq!(parsed.tool_calls[0].id, "fc_1");
        assert_eq!(parsed.usage.cached_input_tokens, 600);
        assert_eq!(parsed.usage.thinking_tokens, 30);

        let adapter = Gemini4Adapter::new("k-secret", GeminiApiMode::Interactions).unwrap();
        adapter.remember_turn(&body, &parsed);
        assert!(!format!("{adapter:?}").contains("k-secret"));

        let req = ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "C".to_owned(),
            prefix_fingerprint: "abc".to_owned(),
            messages: vec![
                Message::text(Role::User, "List files"),
                Message {
                    role: Role::Model,
                    text: String::new(),
                    tool_calls: parsed.tool_calls.clone(),
                    tool_results: Vec::new(),
                },
                Message {
                    role: Role::Tool,
                    text: String::new(),
                    tool_calls: Vec::new(),
                    tool_results: vec![crate::types::ToolResult {
                        call_id: "fc_1".to_owned(),
                        name: "fs".to_owned(),
                        ok: true,
                        output: "a.txt".to_owned(),
                        images: Vec::new(),
                    }],
                },
                Message::text(Role::User, "steer"),
                Message::text(Role::User, "tail"),
            ],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice::default(),
        };
        let store = adapter.replay.lock().unwrap();
        let input = &interactions_payload(&req, &store)["input"];
        let kinds: Vec<&str> = input
            .as_array()
            .unwrap()
            .iter()
            .map(|step| step["type"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            [
                "user_input",
                "thought",
                "function_call",
                "function_result",
                "user_input"
            ]
        );
        assert_eq!(input[1]["signature"], "sig-1");
        assert_eq!(input[3]["call_id"], "fc_1");
        assert_eq!(input[4]["content"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn empty_response_keeps_usage_and_garbage_is_a_decode_error() {
        let blocked = json!({
            "candidates": [{ "finishReason": "SAFETY" }],
            "usageMetadata": { "promptTokenCount": 400 }
        });
        let parsed = Gemini4Adapter::parse_response("gemini-4-neon", &blocked).unwrap();
        assert!(parsed.text.contains("SAFETY"));
        assert_eq!(parsed.usage.input_tokens, 400);
        assert!(Gemini4Adapter::parse_response("gemini-4-neon", &json!({})).is_err());
    }
}
