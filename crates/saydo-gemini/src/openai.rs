//! OpenAI Chat Completions adapter (`POST {base}/chat/completions`) with tool calling. One
//! client serves OpenAI, OpenRouter, a local Ollama and any other compatible endpoint.

use crate::adapter::{ModelAdapter, ModelAdapterFuture, image_base64};
use crate::error::ProviderError;
use crate::retry::{DEFAULT_RETRY_BASE, send_with_retry};
use crate::stream::{DraftWriter, StatusWriter};
use crate::types::{ModelRequest, ModelResponse, Role, ThinkingLevel, ToolCall};
use saydo_core::{Provider, TokenUsage};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(120);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(600);
/// Fixed token allowance per attached image when a server omits `usage`.
const TOKENS_PER_IMAGE_ESTIMATE: u64 = 1_000;
/// Maximum number of assistant tool-call turns retained for signed thinking-block replay.
const MAX_REPLAY_TURNS: usize = 256;
/// Prefix matching `adapter.rs` for locally synthesized tool-call IDs so they never collide
/// with common backend IDs like `call_1` or `call_2`.
const LOCAL_CALL_ID_PREFIX: &str = "vcall_";

/// Wire key used by a backend for plain-text reasoning on assistant turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReasoningField {
    ReasoningContent,
    Reasoning,
}

impl ReasoningField {
    const fn as_str(self) -> &'static str {
        match self {
            Self::ReasoningContent => "reasoning_content",
            Self::Reasoning => "reasoning",
        }
    }
}

/// Signed reasoning/thinking payloads preserved per assistant tool-call turn.
/// Kept strictly separate from display-only reasoning text so signed blocks replay verbatim
/// across OpenRouter / gateway multi-turn tool loops.
#[derive(Debug, Clone, Default)]
struct ReplayReasoning {
    /// Opaque `reasoning_details` array (OpenRouter / Anthropic / Gemini signed blocks).
    reasoning_details: Vec<Value>,
    /// Opaque `thinking_blocks` array (LiteLLM / Anthropic-over-gateway signed blocks).
    thinking_blocks: Vec<Value>,
    /// Plain reasoning text + original wire key replayed for providers/local servers that expect
    /// it on multi-turn tool loops (DeepSeek, llama.cpp, Ollama, LM Studio, vLLM/Compatible, NIM).
    reasoning_content: Option<(ReasoningField, String)>,
}

#[derive(Default)]
struct ReplayCache {
    entries: HashMap<String, ReplayReasoning>,
    order: VecDeque<String>,
}

type ReplayStore = Arc<Mutex<ReplayCache>>;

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

fn replays_reasoning_content(provider: Provider) -> bool {
    matches!(
        provider,
        Provider::DeepSeek
            | Provider::NvidiaNim
            | Provider::Ollama
            | Provider::LmStudio
            | Provider::LlamaCpp
            | Provider::Compatible
    )
}

fn next_tool_call_id() -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    format!("{LOCAL_CALL_ID_PREFIX}{}", &raw[..12])
}

fn resolve_tool_call_id(raw: Option<&str>) -> String {
    raw.map(str::trim)
        .filter(|id| !id.is_empty())
        .map_or_else(next_tool_call_id, ToOwned::to_owned)
}

fn api_error_from_value(err: &Value) -> ProviderError {
    let msg = err["message"]
        .as_str()
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| err.to_string());
    let body: String = msg.chars().take(500).collect();
    ProviderError::ApiStatus { status: 502, body }
}

/// Extracts text from either a plain string or an OpenAI content-part array.
fn extract_content_text(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Array(parts) => {
            let mut out = String::new();
            for part in parts {
                if let Some(s) = part.as_str() {
                    out.push_str(s);
                } else if part
                    .get("type")
                    .and_then(Value::as_str)
                    .is_none_or(|t| t == "text")
                    && let Some(s) = part.get("text").and_then(Value::as_str)
                {
                    out.push_str(s);
                }
            }
            out
        }
        _ => String::new(),
    }
}

/// Parses OpenAI `function.arguments`, accepting either a JSON-encoded string (standard OpenAI)
/// or an already-structured JSON value (returned directly by some Ollama / llama.cpp backends).
fn parse_tool_arguments(val: Option<&Value>) -> Value {
    match val {
        None | Some(Value::Null) => json!({}),
        Some(Value::String(raw)) => {
            if raw.trim().is_empty() {
                json!({})
            } else {
                // Arguments that do not parse reach the tool as a string and fail its
                // schema check there.
                serde_json::from_str(raw).unwrap_or_else(|_| json!(raw))
            }
        }
        Some(other) => other.clone(),
    }
}

#[derive(Default)]
struct StreamToolCall {
    id: String,
    name: String,
    arguments: String,
    structured_arguments: Option<Value>,
}

impl StreamToolCall {
    fn has_complete_arguments(&self) -> bool {
        self.structured_arguments.is_some()
            || (!self.arguments.trim().is_empty()
                && serde_json::from_str::<Value>(&self.arguments).is_ok())
    }
}

/// Live client for an OpenAI-compatible endpoint.
#[derive(Clone)]
pub struct OpenAiCompatAdapter {
    provider: Provider,
    base_url: String,
    local_endpoint: bool,
    api_key: Option<String>,
    client: reqwest::Client,
    replay: ReplayStore,
    retry_base: Duration,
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
            replay: Arc::new(Mutex::new(ReplayCache::default())),
            retry_base: DEFAULT_RETRY_BASE,
        })
    }

    #[cfg(test)]
    fn with_retry_base(mut self, base: Duration) -> Self {
        self.retry_base = base;
        self
    }

    fn remember_reasoning(&self, tool_calls: &[ToolCall], entry: ReplayReasoning) {
        let Some(first_call) = tool_calls.first() else {
            return;
        };
        if first_call.id.is_empty() {
            return;
        }
        if entry.reasoning_details.is_empty()
            && entry.thinking_blocks.is_empty()
            && entry.reasoning_content.is_none()
        {
            return;
        }
        if let Ok(mut store) = self.replay.lock() {
            if !store.entries.contains_key(&first_call.id) {
                while store.entries.len() >= MAX_REPLAY_TURNS {
                    if let Some(oldest) = store.order.pop_front() {
                        store.entries.remove(&oldest);
                    } else {
                        break;
                    }
                }
                store.order.push_back(first_call.id.clone());
            }
            store.entries.insert(first_call.id.clone(), entry);
        }
    }

    fn recalled_reasoning(&self, tool_calls: &[ToolCall]) -> Option<ReplayReasoning> {
        let first_call = tool_calls.first()?;
        if first_call.id.is_empty() {
            return None;
        }
        self.replay
            .lock()
            .ok()?
            .entries
            .get(&first_call.id)
            .cloned()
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
                        if let Some(replayed) = self.recalled_reasoning(&msg.tool_calls) {
                            let has_structured = !replayed.reasoning_details.is_empty()
                                || !replayed.thinking_blocks.is_empty();
                            if !replayed.reasoning_details.is_empty() {
                                turn["reasoning_details"] =
                                    Value::Array(replayed.reasoning_details);
                            }
                            if !replayed.thinking_blocks.is_empty() {
                                turn["thinking_blocks"] = Value::Array(replayed.thinking_blocks);
                            }
                            if !has_structured
                                && replays_reasoning_content(self.provider)
                                && let Some((field, rc)) = replayed.reasoning_content
                            {
                                turn[field.as_str()] = json!(rc);
                            }
                        }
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
        if let Some(max_tokens) = crate::stream::current_max_tokens() {
            payload["max_tokens"] = json!(max_tokens);
        }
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
        self.parse_response_with_reasoning_bytes(requested, body)
            .map(|(resp, _)| resp)
    }

    fn parse_response_with_reasoning_bytes(
        &self,
        requested: &str,
        body: &Value,
    ) -> Result<(ModelResponse, usize), ProviderError> {
        if let Some(err) = body.get("error").filter(|v| !v.is_null()) {
            return Err(api_error_from_value(err));
        }
        let choice = body
            .pointer("/choices/0")
            .ok_or_else(|| ProviderError::Decode("response has no `choices`".to_owned()))?;
        let message = &choice["message"];
        let mut text = extract_content_text(&message["content"]);
        let (reasoning_field, reasoning) = if let Some(rc) = message["reasoning_content"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        {
            (ReasoningField::ReasoningContent, rc)
        } else if let Some(r) = message["reasoning"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        {
            (ReasoningField::Reasoning, r)
        } else {
            (ReasoningField::ReasoningContent, "")
        };
        let reasoning_bytes = reasoning.len();
        let reasoning_details: Vec<Value> = message["reasoning_details"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let thinking_blocks: Vec<Value> = message["thinking_blocks"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let tool_calls: Vec<ToolCall> = message["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|call| ToolCall {
                id: resolve_tool_call_id(call["id"].as_str()),
                name: call
                    .pointer("/function/name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                arguments: parse_tool_arguments(call.pointer("/function/arguments")),
            })
            .collect();
        self.remember_reasoning(
            &tool_calls,
            ReplayReasoning {
                reasoning_details,
                thinking_blocks,
                reasoning_content: (!reasoning.trim().is_empty())
                    .then(|| (reasoning_field, reasoning.to_owned())),
            },
        );
        let mut extra_reasoning_bytes = reasoning_bytes;
        if text.trim().is_empty() && tool_calls.is_empty() {
            let reason = choice["finish_reason"]
                .as_str()
                .unwrap_or("no reason given");
            text = if !reasoning.trim().is_empty() {
                // Already included in `text` for fallback token estimation.
                extra_reasoning_bytes = 0;
                format!(
                    "[model returned reasoning only without a final answer: {reason}]\n\n{}",
                    reasoning.trim()
                )
            } else {
                format!("[model returned no content: {reason}]")
            };
        }
        let n = |path: &str| body.pointer(path).and_then(Value::as_u64).unwrap_or(0);
        // OpenAI `completion_tokens` already includes `completion_tokens_details.reasoning_tokens`;
        // `thinking_tokens` is retained as an informational breakdown and never billed twice.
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
        Ok((
            ModelResponse {
                text,
                tool_calls,
                usage,
                // A local or private-LAN endpoint is marked so it is priced at nothing.
                model_id: self.format_model_id(model),
            },
            extra_reasoning_bytes,
        ))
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
    ) -> Result<(ModelResponse, usize), ProviderError> {
        let mut buf = Vec::new();
        let mut text = String::new();
        let mut reasoning = String::new();
        let mut reasoning_field: Option<ReasoningField> = None;
        let mut reasoning_chars = 0usize;
        let mut chunks = 0usize;
        let mut drafts = DraftWriter::current();
        let mut calls: BTreeMap<u64, StreamToolCall> = BTreeMap::new();
        let mut reasoning_details: BTreeMap<u64, Value> = BTreeMap::new();
        let mut thinking_blocks: BTreeMap<u64, Value> = BTreeMap::new();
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
                return Err(api_error_from_value(err));
            }
            if let Some(m) = event["model"].as_str().filter(|m| !m.is_empty()) {
                model = m.to_owned();
            }
            if event.get("usage").is_some_and(Value::is_object) {
                let n = |path: &str| event.pointer(path).and_then(Value::as_u64).unwrap_or(0);
                // `completion_tokens` already includes `reasoning_tokens`; `thinking_tokens` is informational.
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
                let reasoning_piece = if let Some(piece) = delta["reasoning_content"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                {
                    reasoning_field.get_or_insert(ReasoningField::ReasoningContent);
                    Some(piece)
                } else if let Some(piece) =
                    delta["reasoning"].as_str().filter(|s| !s.trim().is_empty())
                {
                    reasoning_field.get_or_insert(ReasoningField::Reasoning);
                    Some(piece)
                } else {
                    None
                };
                if let Some(piece) = reasoning_piece {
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
                let content_piece = extract_content_text(&delta["content"]);
                if !content_piece.is_empty() {
                    text.push_str(&content_piece);
                    drafts.push(&content_piece);
                }
                if let Some(details) = delta["reasoning_details"].as_array() {
                    merge_reasoning_deltas(&mut reasoning_details, details);
                }
                if let Some(blocks) = delta["thinking_blocks"].as_array() {
                    merge_reasoning_deltas(&mut thinking_blocks, blocks);
                }
                if let Some(delta_calls) = delta["tool_calls"].as_array() {
                    for (pos, call) in delta_calls.iter().enumerate() {
                        let incoming_id =
                            call["id"].as_str().map(str::trim).filter(|s| !s.is_empty());
                        let idx = match call["index"].as_u64() {
                            Some(i) => i,
                            None => {
                                let candidate = pos as u64;
                                let next_slot = calls.keys().next_back().map_or(0, |k| k + 1);
                                if let Some(id) = incoming_id {
                                    if let Some((&slot, _)) =
                                        calls.iter().find(|(_, existing)| existing.id == id)
                                    {
                                        slot
                                    } else if calls.get(&candidate).is_some_and(|existing| {
                                        (!existing.id.is_empty() && existing.id != id)
                                            || existing.has_complete_arguments()
                                    }) {
                                        next_slot
                                    } else {
                                        candidate
                                    }
                                } else if calls
                                    .get(&candidate)
                                    .is_some_and(|existing| !existing.has_complete_arguments())
                                {
                                    candidate
                                } else if let Some((&slot, _)) = calls
                                    .iter()
                                    .rev()
                                    .find(|(_, existing)| !existing.has_complete_arguments())
                                {
                                    slot
                                } else if calls.contains_key(&candidate) {
                                    next_slot
                                } else {
                                    candidate
                                }
                            }
                        };
                        let entry = calls.entry(idx).or_default();
                        if let Some(id) = incoming_id {
                            entry.id = id.to_owned();
                        }
                        if let Some(name) = call.pointer("/function/name").and_then(Value::as_str) {
                            entry.name.push_str(name);
                        }
                        match call.pointer("/function/arguments") {
                            Some(Value::String(args)) => entry.arguments.push_str(args),
                            Some(val) if !val.is_null() => {
                                entry.structured_arguments = Some(val.clone());
                            }
                            _ => {}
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
                let arguments = if !call.arguments.trim().is_empty() {
                    serde_json::from_str(&call.arguments).unwrap_or_else(|_| json!(call.arguments))
                } else if let Some(val) = call.structured_arguments {
                    val
                } else {
                    json!({})
                };
                ToolCall {
                    id: resolve_tool_call_id(Some(&call.id)),
                    name: call.name,
                    arguments,
                }
            })
            .collect();
        self.remember_reasoning(
            &tool_calls,
            ReplayReasoning {
                reasoning_details: reasoning_details.into_values().collect(),
                thinking_blocks: thinking_blocks.into_values().collect(),
                reasoning_content: (!reasoning.trim().is_empty()).then(|| {
                    (
                        reasoning_field.unwrap_or(ReasoningField::ReasoningContent),
                        reasoning.clone(),
                    )
                }),
            },
        );
        eprintln!(
            "[openai] done (sse) in {}ms model={model} chunks={chunks} reasoning_chars={reasoning_chars} content_chars={} tool_calls={} finish={}",
            started.elapsed().as_millis(),
            text.chars().count(),
            tool_calls.len(),
            finish_reason.as_deref().unwrap_or("none")
        );
        let mut extra_reasoning_bytes = reasoning.len();
        if text.trim().is_empty() && tool_calls.is_empty() {
            let reason = finish_reason.as_deref().unwrap_or("no reason given");
            text = if !reasoning.trim().is_empty() {
                extra_reasoning_bytes = 0;
                format!(
                    "[model returned reasoning only without a final answer: {reason}]\n\n{}",
                    reasoning.trim()
                )
            } else {
                format!("[model returned no content: {reason}]")
            };
        }
        Ok((
            ModelResponse {
                text,
                tool_calls,
                usage,
                model_id: self.format_model_id(&model),
            },
            extra_reasoning_bytes,
        ))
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

            let resp = send_with_retry(
                "openai",
                model,
                self.retry_base,
                started,
                Some(&mut status_writer),
                |idempotency_key| {
                    let mut call = self
                        .client
                        .post(format!("{}/chat/completions", self.base_url))
                        .header("Accept", "text/event-stream")
                        .header("Idempotency-Key", idempotency_key)
                        .json(&payload);
                    if let Some(key) = &self.api_key {
                        call = call.bearer_auth(key);
                    }
                    call
                },
            )
            .await?;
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
            let (mut response, extra_reasoning_bytes) = if is_sse {
                status_writer.set("Connected · waiting for model…");
                self.read_sse_stream(model, resp, started, status_writer)
                    .await?
            } else {
                status_writer.set("Connected · receiving response…");
                let raw = resp.text().await?;
                let (parsed, rbytes) =
                    self.parse_response_with_reasoning_bytes(model, &serde_json::from_str(&raw)?)?;
                eprintln!(
                    "[openai] done (json) in {}ms model={} content_chars={} tool_calls={}",
                    started.elapsed().as_millis(),
                    parsed.model_id,
                    parsed.text.chars().count(),
                    parsed.tool_calls.len()
                );
                (parsed, rbytes)
            };
            if response.usage.total_tokens() == 0 {
                // No usage block (some local servers): estimate from text + fixed allowance per image.
                response.usage.input_tokens = estimate_input_tokens(request);
                response.usage.output_tokens =
                    estimate_output_tokens(&response, extra_reasoning_bytes);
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

fn estimate_output_tokens(response: &ModelResponse, extra_reasoning_bytes: usize) -> u64 {
    let mut text_bytes = response.text.len() + extra_reasoning_bytes;
    for call in &response.tool_calls {
        text_bytes += call.name.len() + call.arguments.to_string().len();
    }
    (text_bytes as u64).div_ceil(4)
}

/// Merges incremental `reasoning_details` / `thinking_blocks` SSE delta objects keyed by `index`.
fn merge_reasoning_deltas(acc: &mut BTreeMap<u64, Value>, deltas: &[Value]) {
    for delta in deltas {
        let Some(delta_obj) = delta.as_object() else {
            continue;
        };
        let next_slot = || acc.keys().next_back().map_or(0, |k| k + 1);
        let idx = match delta_obj.get("index").and_then(Value::as_u64) {
            Some(i) => {
                // If an existing block at `i` has a conflicting `type` or `id`, allocate a new
                // slot instead of merging distinct blocks into one corrupt object.
                let conflict = acc
                    .get(&i)
                    .and_then(Value::as_object)
                    .is_some_and(|existing| {
                        let type_diff = match (
                            existing.get("type").and_then(Value::as_str),
                            delta_obj.get("type").and_then(Value::as_str),
                        ) {
                            (Some(a), Some(b)) => a != b,
                            _ => false,
                        };
                        let id_diff = match (
                            existing.get("id").and_then(Value::as_str),
                            delta_obj.get("id").and_then(Value::as_str),
                        ) {
                            (Some(a), Some(b)) => a != b,
                            _ => false,
                        };
                        type_diff || id_diff
                    });
                if conflict { next_slot() } else { i }
            }
            None => next_slot(),
        };
        let entry = acc.entry(idx).or_insert_with(|| json!({}));
        let Some(target) = entry.as_object_mut() else {
            continue;
        };
        for (k, v) in delta_obj {
            // Streamed text/data/signature fragments append; scalar metadata overwrites.
            if matches!(
                k.as_str(),
                "text" | "thinking" | "summary" | "data" | "signature"
            ) && let Some(piece) = v.as_str()
            {
                if let Some(existing) = target.get(k).and_then(Value::as_str) {
                    let mut combined = String::with_capacity(existing.len() + piece.len());
                    combined.push_str(existing);
                    combined.push_str(piece);
                    target.insert(k.clone(), Value::String(combined));
                } else {
                    target.insert(k.clone(), Value::String(piece.to_owned()));
                }
            } else if !v.is_null() {
                target.insert(k.clone(), v.clone());
            }
        }
    }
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
            // Drain the full HTTP request (headers + Content-Length body) before replying so
            // Windows does not reset the connection while hyper is still writing the base64 body.
            let mut req_buf = Vec::new();
            let mut tmp = vec![0u8; 32 * 1024];
            let mut expected_total: Option<usize> = None;
            loop {
                let n = sock.read(&mut tmp).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                req_buf.extend_from_slice(&tmp[..n]);
                if expected_total.is_none()
                    && let Some(pos) = req_buf.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    let head_end = pos + 4;
                    let headers = String::from_utf8_lossy(&req_buf[..pos]);
                    let content_len = headers
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    expected_total = Some(head_end + content_len);
                }
                if expected_total.is_some_and(|total| req_buf.len() >= total) {
                    break;
                }
            }
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.flush().await;
            let _ = sock.shutdown().await;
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

    #[test]
    fn signed_reasoning_details_replay_verbatim_without_conflating_display_reasoning() {
        let adapter = OpenAiCompatAdapter::new(
            Provider::OpenRouter,
            "https://openrouter.ai/api/v1",
            Some("test-key".to_owned()),
        )
        .unwrap();

        let body = json!({
            "model": "anthropic/claude-sonnet-5-5",
            "choices": [{
                "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant",
                    "content": null,
                    "reasoning_content": "Display-only scratchpad",
                    "reasoning_details": [{
                        "type": "reasoning.text",
                        "text": "Signed internal reasoning",
                        "signature": "sig_abc123",
                        "format": "anthropic-claude-v1",
                        "index": 0
                    }],
                    "tool_calls": [{
                        "id": "call_sig_1",
                        "type": "function",
                        "function": { "name": "fs", "arguments": "{\"action\":\"read\",\"path\":\"a.rs\"}" }
                    }]
                }
            }],
            "usage": { "prompt_tokens": 50, "completion_tokens": 20 }
        });

        let parsed = adapter
            .parse_response("anthropic/claude-sonnet-5-5", &body)
            .unwrap();
        assert_eq!(parsed.tool_calls.len(), 1);
        assert!(parsed.text.is_empty());

        let mut model_turn = Message::text(Role::Model, parsed.text);
        model_turn.tool_calls = parsed.tool_calls;
        let next_req = ModelRequest {
            tier: ElementTier::Carbon,
            thinking_level: ThinkingLevel::High,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: "fp".to_owned(),
            messages: vec![
                Message::text(Role::User, "Read a.rs"),
                model_turn,
                Message {
                    role: Role::Tool,
                    text: String::new(),
                    tool_calls: Vec::new(),
                    tool_results: vec![ToolResult {
                        call_id: "call_sig_1".to_owned(),
                        name: "fs".to_owned(),
                        ok: true,
                        output: "fn main() {}".to_owned(),
                        images: Vec::new(),
                    }],
                },
            ],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(Provider::OpenRouter),
                model: Some("anthropic/claude-sonnet-5-5".to_owned()),
                effort: Some(ThinkingLevel::High),
            },
        };

        let payload = adapter.build_payload(&next_req).unwrap();
        let assistant_msg = &payload["messages"][2];
        assert_eq!(assistant_msg["role"], "assistant");
        assert_eq!(
            assistant_msg["reasoning_details"][0]["signature"],
            "sig_abc123"
        );
        assert_eq!(
            assistant_msg["reasoning_details"][0]["text"],
            "Signed internal reasoning"
        );
        // Display-only `reasoning_content` is NOT replayed to OpenRouter (only DeepSeek).
        assert!(assistant_msg.get("reasoning_content").is_none());
    }

    #[tokio::test]
    async fn retries_transient_503_with_same_idempotency_key_and_merges_sse_reasoning_details() {
        let first_resp =
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbusy"
                .to_owned();
        let body = concat!(
            "data: {\"model\":\"anthropic/claude-sonnet-5-5\",\"choices\":[{\"delta\":{\"reasoning_details\":[{\"index\":0,\"type\":\"reasoning.text\",\"text\":\"Step 1 \",\"signature\":\"sig_\"}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"index\":0,\"text\":\"Step 2\",\"signature\":\"xyz\"}],\"tool_calls\":[{\"index\":0,\"id\":\"call_sse_1\",\"function\":{\"name\":\"fs\",\"arguments\":\"{\\\"action\\\":\\\"list\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let second_resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (addr, seen_keys, server) =
            crate::retry::test_helpers::spawn_503_then_ok_server(first_resp, second_resp).await;

        let adapter = OpenAiCompatAdapter::new(
            Provider::OpenRouter,
            format!("http://{addr}/v1"),
            Some("test-key".to_owned()),
        )
        .unwrap()
        .with_retry_base(Duration::from_millis(5));

        let req = ModelRequest {
            tier: ElementTier::Carbon,
            thinking_level: ThinkingLevel::Medium,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: "fp-1".to_owned(),
            messages: vec![Message::text(Role::User, "List files")],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(Provider::OpenRouter),
                model: Some("anthropic/claude-sonnet-5-5".to_owned()),
                effort: None,
            },
        };

        let resp = adapter.generate(&req).await.unwrap();
        server.await.unwrap();

        let keys = seen_keys.lock().unwrap().clone();
        assert_eq!(keys.len(), 2);
        assert_eq!(
            keys[0], keys[1],
            "retries must reuse the same Idempotency-Key"
        );
        assert!(keys[0].starts_with("saydo-"));

        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].id, "call_sse_1");
        let recalled = adapter.recalled_reasoning(&resp.tool_calls).unwrap();
        assert_eq!(recalled.reasoning_details.len(), 1);
        assert_eq!(recalled.reasoning_details[0]["text"], "Step 1 Step 2");
        assert_eq!(recalled.reasoning_details[0]["signature"], "sig_xyz");
    }

    #[test]
    fn idempotency_keys_are_unique_per_call_and_replay_store_ignores_empty_ids_and_evicts_fifo() {
        let k1 = crate::retry::new_idempotency_key();
        let k2 = crate::retry::new_idempotency_key();
        assert!(k1.starts_with("saydo-"));
        assert_ne!(k1, k2);

        let adapter =
            OpenAiCompatAdapter::new(Provider::OpenRouter, "http://127.0.0.1:9/v1", None).unwrap();
        let make_call = |id: &str| {
            vec![ToolCall {
                id: id.to_owned(),
                name: "fs".to_owned(),
                arguments: json!({}),
            }]
        };
        let make_entry = |tag: &str| ReplayReasoning {
            reasoning_details: vec![json!({"type": "reasoning.text", "text": tag})],
            ..ReplayReasoning::default()
        };

        // Empty tool-call IDs must never be stored or recalled.
        adapter.remember_reasoning(&make_call(""), make_entry("empty"));
        assert!(adapter.recalled_reasoning(&make_call("")).is_none());

        // Filling past MAX_REPLAY_TURNS evicts only the oldest entry, keeping active recent turns.
        for i in 0..=MAX_REPLAY_TURNS {
            adapter.remember_reasoning(
                &make_call(&format!("call_{i}")),
                make_entry(&format!("{i}")),
            );
        }
        assert!(adapter.recalled_reasoning(&make_call("call_0")).is_none());
        let kept = adapter
            .recalled_reasoning(&make_call(&format!("call_{MAX_REPLAY_TURNS}")))
            .unwrap();
        assert_eq!(
            kept.reasoning_details[0]["text"],
            format!("{MAX_REPLAY_TURNS}")
        );
        assert!(adapter.recalled_reasoning(&make_call("call_1")).is_some());
    }

    #[test]
    fn unindexed_and_conflicting_reasoning_deltas_allocate_separate_slots() {
        let mut acc = BTreeMap::new();
        merge_reasoning_deltas(
            &mut acc,
            &[json!({"type": "reasoning.summary", "summary": "First block"})],
        );
        merge_reasoning_deltas(
            &mut acc,
            &[json!({"type": "reasoning.encrypted", "data": "opaque-blob"})],
        );
        assert_eq!(acc.len(), 2);
        assert_eq!(acc[&0]["type"], "reasoning.summary");
        assert_eq!(acc[&0]["summary"], "First block");
        assert_eq!(acc[&1]["type"], "reasoning.encrypted");
        assert_eq!(acc[&1]["data"], "opaque-blob");

        // Conflicting type at an explicit index also allocates a new slot instead of corrupting.
        merge_reasoning_deltas(
            &mut acc,
            &[json!({"index": 0, "type": "reasoning.text", "text": "Third block"})],
        );
        assert_eq!(acc.len(), 3);
        assert_eq!(acc[&0]["type"], "reasoning.summary");
        assert_eq!(acc[&2]["type"], "reasoning.text");
    }

    #[test]
    fn replays_thinking_blocks_and_deepseek_reasoning_content() {
        // 1. `thinking_blocks` (LiteLLM / gateway format)
        let gateway =
            OpenAiCompatAdapter::new(Provider::OpenRouter, "http://127.0.0.1:9/v1", None).unwrap();
        let body = json!({
            "model": "claude-sonnet-5-5",
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": null,
                    "thinking_blocks": [{
                        "type": "thinking",
                        "thinking": "Checked Cargo.toml",
                        "signature": "sig_tb_1"
                    }],
                    "tool_calls": [{
                        "id": "call_tb_1",
                        "type": "function",
                        "function": {"name": "fs", "arguments": "{\"action\":\"list\"}"}
                    }]
                }
            }]
        });
        let resp = gateway.parse_response("claude-sonnet-5-5", &body).unwrap();
        let next_req = ModelRequest {
            tier: ElementTier::Carbon,
            thinking_level: ThinkingLevel::Medium,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: "fp".to_owned(),
            messages: vec![
                Message::text(Role::User, "List"),
                Message {
                    role: Role::Model,
                    text: String::new(),
                    tool_calls: resp.tool_calls,
                    tool_results: Vec::new(),
                },
                Message {
                    role: Role::Tool,
                    text: String::new(),
                    tool_calls: Vec::new(),
                    tool_results: vec![ToolResult {
                        call_id: "call_tb_1".to_owned(),
                        name: "fs".to_owned(),
                        output: "ok".to_owned(),
                        ok: true,
                        images: Vec::new(),
                    }],
                },
            ],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(Provider::OpenRouter),
                model: Some("claude-sonnet-5-5".to_owned()),
                effort: None,
            },
        };
        let payload = gateway.build_payload(&next_req).unwrap();
        let assistant = &payload["messages"][2];
        assert_eq!(assistant["thinking_blocks"][0]["signature"], "sig_tb_1");
        assert_eq!(
            assistant["thinking_blocks"][0]["thinking"],
            "Checked Cargo.toml"
        );

        // 2. DeepSeek `reasoning_content` replay
        let deepseek =
            OpenAiCompatAdapter::new(Provider::DeepSeek, "http://127.0.0.1:9/v1", None).unwrap();
        let ds_body = json!({
            "model": "deepseek-reasoner",
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": null,
                    "reasoning_content": "DeepSeek chain of thought",
                    "tool_calls": [{
                        "id": "call_ds_1",
                        "type": "function",
                        "function": {"name": "fs", "arguments": "{\"action\":\"list\"}"}
                    }]
                }
            }]
        });
        let ds_resp = deepseek
            .parse_response("deepseek-reasoner", &ds_body)
            .unwrap();
        let ds_next = ModelRequest {
            tier: ElementTier::Carbon,
            thinking_level: ThinkingLevel::Medium,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: "fp".to_owned(),
            messages: vec![
                Message::text(Role::User, "List"),
                Message {
                    role: Role::Model,
                    text: String::new(),
                    tool_calls: ds_resp.tool_calls,
                    tool_results: Vec::new(),
                },
                Message {
                    role: Role::Tool,
                    text: String::new(),
                    tool_calls: Vec::new(),
                    tool_results: vec![ToolResult {
                        call_id: "call_ds_1".to_owned(),
                        name: "fs".to_owned(),
                        output: "ok".to_owned(),
                        ok: true,
                        images: Vec::new(),
                    }],
                },
            ],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(Provider::DeepSeek),
                model: Some("deepseek-reasoner".to_owned()),
                effort: None,
            },
        };
        let ds_payload = deepseek.build_payload(&ds_next).unwrap();
        let ds_assistant = &ds_payload["messages"][2];
        assert_eq!(
            ds_assistant["reasoning_content"],
            "DeepSeek chain of thought"
        );
    }

    #[test]
    fn accepts_json_object_arguments_synthesizes_parallel_ids_and_replays_local_reasoning() {
        // 1. llama.cpp returning JSON-object arguments, reasoning_content, and missing/empty IDs
        //    on parallel tool calls.
        let llama =
            OpenAiCompatAdapter::new(Provider::LlamaCpp, "http://127.0.0.1:8080/v1", None).unwrap();
        let llama_body = json!({
            "model": "qwen3-32b",
            "choices": [{
                "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant",
                    "content": null,
                    "reasoning_content": "Need both files before editing.",
                    "tool_calls": [
                        {
                            "type": "function",
                            "function": {
                                "name": "read_file",
                                "arguments": { "path": "src/main.rs", "lines": [1, 20] }
                            }
                        },
                        {
                            "id": "",
                            "type": "function",
                            "function": {
                                "name": "read_file",
                                "arguments": { "path": "Cargo.toml" }
                            }
                        },
                        {
                            "id": "   ",
                            "type": "function",
                            "function": {
                                "name": "ping",
                                "arguments": null
                            }
                        },
                        {
                            "id": "explicit_4",
                            "type": "function",
                            "function": {
                                "name": "bad_args",
                                "arguments": "{not valid json"
                            }
                        }
                    ]
                }
            }]
        });
        let resp = llama.parse_response("qwen3-32b", &llama_body).unwrap();
        assert_eq!(resp.tool_calls.len(), 4);
        // Direct JSON object arguments are preserved intact rather than wiped to `{}`.
        assert_eq!(
            resp.tool_calls[0].arguments,
            json!({ "path": "src/main.rs", "lines": [1, 20] })
        );
        assert_eq!(
            resp.tool_calls[1].arguments,
            json!({ "path": "Cargo.toml" })
        );
        assert_eq!(resp.tool_calls[2].arguments, json!({}));
        assert_eq!(resp.tool_calls[3].arguments, json!("{not valid json"));

        // Missing/empty/whitespace IDs receive distinct, non-empty synthesized IDs; explicit IDs stay.
        let ids: Vec<&str> = resp.tool_calls.iter().map(|c| c.id.as_str()).collect();
        assert!(ids[0].starts_with("vcall_"));
        assert!(ids[1].starts_with("vcall_"));
        assert!(ids[2].starts_with("vcall_"));
        assert_eq!(ids[3], "explicit_4");
        assert_ne!(ids[0], ids[1]);
        assert_ne!(ids[1], ids[2]);
        assert_ne!(ids[0], ids[2]);

        // Replaying the turn sends back distinct IDs and `reasoning_content` even though the
        // server omitted tool_call IDs.
        let next_req = ModelRequest {
            tier: ElementTier::Carbon,
            thinking_level: ThinkingLevel::Medium,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: "fp".to_owned(),
            messages: vec![
                Message::text(Role::User, "Inspect files"),
                Message {
                    role: Role::Model,
                    text: String::new(),
                    tool_calls: resp.tool_calls.clone(),
                    tool_results: Vec::new(),
                },
                Message {
                    role: Role::Tool,
                    text: String::new(),
                    tool_calls: Vec::new(),
                    tool_results: resp
                        .tool_calls
                        .iter()
                        .map(|c| ToolResult {
                            call_id: c.id.clone(),
                            name: c.name.clone(),
                            ok: true,
                            output: "ok".to_owned(),
                            images: Vec::new(),
                        })
                        .collect(),
                },
            ],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(Provider::LlamaCpp),
                model: Some("qwen3-32b".to_owned()),
                effort: None,
            },
        };
        let payload = llama.build_payload(&next_req).unwrap();
        let assistant = &payload["messages"][2];
        assert_eq!(
            assistant["reasoning_content"],
            "Need both files before editing."
        );
        assert_eq!(assistant["tool_calls"][0]["id"], ids[0]);
        assert_eq!(assistant["tool_calls"][1]["id"], ids[1]);
        assert_eq!(payload["messages"][3]["tool_call_id"], ids[0]);
        assert_eq!(payload["messages"][4]["tool_call_id"], ids[1]);

        // 2. Ollama emitting `reasoning` replays under `reasoning` (preserving wire key).
        let ollama =
            OpenAiCompatAdapter::new(Provider::Ollama, "http://127.0.0.1:11434/v1", None).unwrap();
        let ollama_body = json!({
            "model": "qwen3:8b",
            "choices": [{
                "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant",
                    "content": "",
                    "reasoning": "Ollama thinking trace",
                    "tool_calls": [{
                        "type": "function",
                        "function": { "name": "fs", "arguments": { "action": "list" } }
                    }]
                }
            }]
        });
        let o_resp = ollama.parse_response("qwen3:8b", &ollama_body).unwrap();
        assert!(o_resp.tool_calls[0].id.starts_with("vcall_"));
        assert_eq!(o_resp.tool_calls[0].arguments, json!({ "action": "list" }));
        let o_next = ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: "fp".to_owned(),
            messages: vec![
                Message::text(Role::User, "List"),
                Message {
                    role: Role::Model,
                    text: String::new(),
                    tool_calls: o_resp.tool_calls.clone(),
                    tool_results: Vec::new(),
                },
            ],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(Provider::Ollama),
                model: Some("qwen3:8b".to_owned()),
                effort: None,
            },
        };
        let o_payload = ollama.build_payload(&o_next).unwrap();
        assert_eq!(
            o_payload["messages"][2]["reasoning"],
            "Ollama thinking trace"
        );
        assert!(o_payload["messages"][2].get("reasoning_content").is_none());

        // 3. Compatible gateway with `thinking_blocks` does not duplicate plain `reasoning_content`,
        //    whereas plain `Compatible` (e.g. vLLM/Kimi) replays `reasoning_content`.
        let compat =
            OpenAiCompatAdapter::new(Provider::Compatible, "http://127.0.0.1:8000/v1", None)
                .unwrap();
        let compat_plain = json!({
            "model": "kimi-k2-thinking",
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": null,
                    "reasoning_content": "vLLM thought",
                    "tool_calls": [{
                        "id": "call_vllm_1",
                        "type": "function",
                        "function": { "name": "fs", "arguments": "{\"action\":\"read\"}" }
                    }]
                }
            }]
        });
        let cp_resp = compat
            .parse_response("kimi-k2-thinking", &compat_plain)
            .unwrap();
        let cp_req = ModelRequest {
            messages: vec![
                Message::text(Role::User, "Read"),
                Message {
                    role: Role::Model,
                    text: String::new(),
                    tool_calls: cp_resp.tool_calls,
                    tool_results: Vec::new(),
                },
            ],
            choice: ModelChoice {
                provider: Some(Provider::Compatible),
                model: Some("kimi-k2-thinking".to_owned()),
                effort: None,
            },
            ..o_next
        };
        let cp_payload = compat.build_payload(&cp_req).unwrap();
        assert_eq!(
            cp_payload["messages"][2]["reasoning_content"],
            "vLLM thought"
        );
    }

    #[tokio::test]
    async fn sse_preserves_object_arguments_synthesizes_ids_and_replays_local_reasoning() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let sse_body = concat!(
            "data: {\"model\":\"qwen3:8b\",\"choices\":[{\"delta\":{\"reasoning_content\":\"Checking \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"two files.\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"type\":\"function\",\"function\":{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"type\":\"function\",\"function\":{\"name\":\"read_file\",\"arguments\":{\"path\":\"b.rs\"}}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 16 * 1024];
            let _ = sock.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse_body}",
                sse_body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        });

        let adapter =
            OpenAiCompatAdapter::new(Provider::LlamaCpp, format!("http://{addr}/v1"), None)
                .unwrap();
        let req = ModelRequest {
            tier: ElementTier::Carbon,
            thinking_level: ThinkingLevel::Medium,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: "fp".to_owned(),
            messages: vec![Message::text(Role::User, "Read both files")],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(Provider::LlamaCpp),
                model: Some("qwen3:8b".to_owned()),
                effort: None,
            },
        };
        let res = adapter.generate(&req).await.unwrap();
        assert_eq!(res.tool_calls.len(), 2);
        assert!(res.tool_calls[0].id.starts_with("vcall_"));
        assert!(res.tool_calls[1].id.starts_with("vcall_"));
        assert_ne!(res.tool_calls[0].id, res.tool_calls[1].id);
        assert_eq!(res.tool_calls[0].name, "read_file");
        assert_eq!(res.tool_calls[0].arguments, json!({ "path": "a.rs" }));
        assert_eq!(res.tool_calls[1].name, "read_file");
        assert_eq!(res.tool_calls[1].arguments, json!({ "path": "b.rs" }));

        let next_req = ModelRequest {
            messages: vec![
                Message::text(Role::User, "Read both files"),
                Message {
                    role: Role::Model,
                    text: String::new(),
                    tool_calls: res.tool_calls,
                    tool_results: Vec::new(),
                },
            ],
            ..req
        };
        let payload = adapter.build_payload(&next_req).unwrap();
        assert_eq!(
            payload["messages"][2]["reasoning_content"],
            "Checking two files."
        );
    }

    #[tokio::test]
    async fn handles_content_arrays_200_error_whitespace_reasoning_unindexed_string_calls_and_reasoning_estimate()
     {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let adapter =
            OpenAiCompatAdapter::new(Provider::Ollama, "http://127.0.0.1:11434/v1", None).unwrap();

        // 1. Array-shaped content parts + whitespace-only reasoning_content falling through to reasoning.
        let body = json!({
            "model": "qwen3:8b",
            "choices": [{
                "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant",
                    "content": [
                        { "type": "text", "text": "Hello " },
                        { "type": "image_url", "image_url": { "url": "ignored" } },
                        { "type": "text", "text": "world!" }
                    ],
                    "reasoning_content": "   ",
                    "reasoning": "Real reasoning",
                    "tool_calls": [{
                        "type": "function",
                        "function": { "name": "fs", "arguments": { "action": "list" } }
                    }]
                }
            }]
        });
        let (resp, rbytes) = adapter
            .parse_response_with_reasoning_bytes("qwen3:8b", &body)
            .unwrap();
        assert_eq!(resp.text, "Hello world!");
        assert_eq!(rbytes, "Real reasoning".len());
        let next = ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: String::new(),
            messages: vec![
                Message::text(Role::User, "hi"),
                Message {
                    role: Role::Model,
                    text: resp.text.clone(),
                    tool_calls: resp.tool_calls.clone(),
                    tool_results: Vec::new(),
                },
            ],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice {
                provider: Some(Provider::Ollama),
                model: Some("qwen3:8b".to_owned()),
                effort: None,
            },
        };
        let payload = adapter.build_payload(&next).unwrap();
        assert_eq!(payload["messages"][2]["reasoning"], "Real reasoning");
        assert!(payload["messages"][2].get("reasoning_content").is_none());

        // 2. HTTP 200 JSON error body surfaces as ApiStatus instead of generic Decode error.
        let err_body = json!({ "error": { "message": "model overloaded" } });
        let err = adapter.parse_response("qwen3:8b", &err_body).unwrap_err();
        assert!(
            matches!(err, ProviderError::ApiStatus { status: 502, ref body } if body.contains("model overloaded")),
            "unexpected error: {err}"
        );

        // 3. Fallback output token estimate includes reasoning bytes when usage is omitted.
        assert_eq!(
            estimate_output_tokens(&resp, rbytes),
            ((resp.text.len()
                + rbytes
                + resp.tool_calls[0].name.len()
                + resp.tool_calls[0].arguments.to_string().len()) as u64)
                .div_ceil(4)
        );

        // 4. Unindexed SSE tool calls with complete JSON string arguments do not collapse into slot 0,
        //    while fragmented JSON string deltas still append into the same call.
        let sse_body = concat!(
            "data: {\"model\":\"qwen3:8b\",\"choices\":[{\"delta\":{\"reasoning_content\":\"   \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning\":\"Thinking.\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":[{\"type\":\"text\",\"text\":\"ok\"}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\\\"a.rs\\\"}\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"function\":{\"arguments\":\"\\\"b.rs\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 16 * 1024];
            let _ = sock.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse_body}",
                sse_body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        });

        let live =
            OpenAiCompatAdapter::new(Provider::Ollama, format!("http://{addr}/v1"), None).unwrap();
        let req = ModelRequest {
            messages: vec![Message::text(Role::User, "Read two")],
            ..next
        };
        let streamed = live.generate(&req).await.unwrap();
        assert_eq!(streamed.text, "ok");
        assert_eq!(streamed.tool_calls.len(), 2);
        assert_eq!(streamed.tool_calls[0].name, "read_file");
        assert_eq!(streamed.tool_calls[0].arguments, json!({ "path": "a.rs" }));
        assert_eq!(streamed.tool_calls[1].name, "read_file");
        assert_eq!(streamed.tool_calls[1].arguments, json!({ "path": "b.rs" }));
        assert_ne!(streamed.tool_calls[0].id, streamed.tool_calls[1].id);
        let recalled = live.recalled_reasoning(&streamed.tool_calls).unwrap();
        assert_eq!(
            recalled.reasoning_content,
            Some((ReasoningField::Reasoning, "Thinking.".to_owned()))
        );
        assert!(streamed.usage.output_tokens > 0);
    }

    #[test]
    fn openai_reasoning_tokens_are_not_double_billed() {
        let adapter =
            OpenAiCompatAdapter::new(Provider::OpenAi, "https://api.openai.com/v1", None).unwrap();
        let body = json!({
            "model": "gpt-5.4",
            "choices": [{
                "index": 0,
                "message": { "role": "assistant", "content": "done" },
                "finish_reason": "stop"
            }],
            "usage": {
                "prompt_tokens": 0,
                "completion_tokens": 100,
                "completion_tokens_details": { "reasoning_tokens": 60 }
            }
        });
        let resp = adapter.parse_response("gpt-5.4", &body).unwrap();
        assert_eq!(resp.usage.output_tokens, 100);
        assert_eq!(resp.usage.thinking_tokens, 60);
        assert_eq!(resp.usage.total_tokens(), 100);

        let rates = saydo_core::CostRates {
            input_per_million: 1.0,
            cached_input_per_million: 0.1,
            cache_write_5m_per_million: 1.0,
            cache_write_1h_per_million: 1.0,
            output_per_million: 10.0,
        };
        let expected = 100.0 / 1_000_000.0 * 10.0;
        assert!((resp.usage.cost_usd(rates) - expected).abs() < 1e-12);
    }
}
