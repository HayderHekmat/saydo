use crate::error::ProviderError;
use crate::types::{GeminiApiMode, ModelRequest, ModelResponse, Role, ToolCall};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use valence_core::TokenUsage;

/// Boxed future alias avoiding proc-macro `async-trait` dependencies.
pub type ModelAdapterFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ModelResponse, ProviderError>> + Send + 'a>>;

/// Provider-neutral seam between `valence-orchestrator` and underlying LLM backends.
pub trait ModelAdapter: Send + Sync {
    /// Executes one reasoning turn against the model backend.
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a>;
}

/// Live HTTP client targeting Google's Gemini 4 APIs (`Interactions` and `GenerateContent`).
#[derive(Debug, Clone)]
pub struct Gemini4Adapter {
    api_key: String,
    base_url: String,
    mode: GeminiApiMode,
    client: reqwest::Client,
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
            client: reqwest::Client::new(),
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

    /// Builds the JSON payload for `POST /v1beta/interactions`.
    #[must_use]
    pub fn build_interactions_payload(request: &ModelRequest) -> Value {
        let contents: Vec<Value> = request
            .messages
            .iter()
            .map(message_to_gemini_content)
            .collect();
        let mut payload = json!({
            "model": format!("models/{}", request.tier.model_id()),
            "system_instruction": {
                "parts": [{ "text": request.system_prefix }]
            },
            "contents": contents,
        });

        if !request.hydrated_tools.is_empty() {
            let declarations: Vec<Value> = request
                .hydrated_tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters
                    })
                })
                .collect();
            payload["tools"] = json!([{ "function_declarations": declarations }]);
        }
        payload
    }

    /// Builds the JSON payload for `POST /v1beta/models/{model}:generateContent`.
    #[must_use]
    pub fn build_generate_content_payload(request: &ModelRequest) -> Value {
        let contents: Vec<Value> = request
            .messages
            .iter()
            .map(message_to_gemini_content)
            .collect();
        let mut payload = json!({
            "system_instruction": {
                "parts": [{ "text": request.system_prefix }]
            },
            "contents": contents,
            "generationConfig": {
                "thinkingConfig": {
                    "thinkingBudget": match request.thinking_level {
                        crate::types::ThinkingLevel::Low => 1024,
                        crate::types::ThinkingLevel::Medium => 4096,
                        crate::types::ThinkingLevel::High => 16384,
                        crate::types::ThinkingLevel::Extra => 32768,
                    }
                }
            }
        });

        if !request.hydrated_tools.is_empty() {
            let declarations: Vec<Value> = request
                .hydrated_tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters
                    })
                })
                .collect();
            payload["tools"] = json!([{ "functionDeclarations": declarations }]);
        }
        payload
    }

    /// Parses a Gemini 4 JSON response from either `Interactions` or `generateContent`.
    pub fn parse_response(model_id: &str, body: &Value) -> Result<ModelResponse, ProviderError> {
        let usage = parse_usage_metadata(body.get("usageMetadata"));
        let mut text_parts = Vec::new();
        let mut tool_calls = Vec::new();

        // Standard candidates[0].content.parts shape (shared by generateContent & interactions responses)
        if let Some(parts) = body
            .get("candidates")
            .and_then(|c| c.get(0))
            .and_then(|c0| c0.get("content"))
            .and_then(|content| content.get("parts"))
            .and_then(|p| p.as_array())
        {
            extract_parts(parts, &mut text_parts, &mut tool_calls);
        } else if let Some(outputs) = body.get("outputs").and_then(|o| o.as_array()) {
            // Alternative Interactions API outputs array shape
            for (idx, item) in outputs.iter().enumerate() {
                if let Some(txt) = item.get("text").and_then(|v| v.as_str()) {
                    text_parts.push(txt.to_owned());
                }
                if let Some(fc) = item
                    .get("functionCall")
                    .or_else(|| item.get("function_call"))
                    && let Some(call) = parse_function_call(fc, idx)
                {
                    tool_calls.push(call);
                }
            }
        }

        if text_parts.is_empty() && tool_calls.is_empty() {
            return Err(ProviderError::Decode(format!(
                "response contained neither text nor tool calls: {body}"
            )));
        }

        Ok(ModelResponse {
            text: text_parts.join("\n"),
            tool_calls,
            usage,
            model_id: model_id.to_owned(),
        })
    }
}

impl ModelAdapter for Gemini4Adapter {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        Box::pin(async move {
            let model_id = request.tier.model_id();
            let (url, payload) = match self.mode {
                GeminiApiMode::Interactions => (
                    format!("{}/interactions", self.base_url),
                    Self::build_interactions_payload(request),
                ),
                GeminiApiMode::GenerateContent => (
                    format!("{}/models/{model_id}:generateContent", self.base_url),
                    Self::build_generate_content_payload(request),
                ),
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
            Self::parse_response(model_id, &json_val)
        })
    }
}

fn message_to_gemini_content(msg: &crate::types::Message) -> Value {
    let role = match msg.role {
        Role::System | Role::User | Role::Tool => "user",
        Role::Model => "model",
    };

    let mut parts: Vec<Value> = Vec::new();
    if !msg.text.is_empty() {
        parts.push(json!({ "text": msg.text }));
    }
    for call in &msg.tool_calls {
        parts.push(json!({
            "functionCall": {
                "name": call.name,
                "args": call.arguments
            }
        }));
    }
    for result in &msg.tool_results {
        parts.push(json!({
            "functionResponse": {
                "name": result.name,
                "response": {
                    "ok": result.ok,
                    "output": result.output
                }
            }
        }));
    }

    if parts.is_empty() {
        parts.push(json!({ "text": "" }));
    }

    json!({
        "role": role,
        "parts": parts
    })
}

fn extract_parts(parts: &[Value], text_parts: &mut Vec<String>, tool_calls: &mut Vec<ToolCall>) {
    for (idx, part) in parts.iter().enumerate() {
        if let Some(txt) = part.get("text").and_then(|v| v.as_str()) {
            text_parts.push(txt.to_owned());
        }
        if let Some(fc) = part.get("functionCall")
            && let Some(call) = parse_function_call(fc, idx)
        {
            tool_calls.push(call);
        }
    }
}

fn parse_function_call(fc: &Value, idx: usize) -> Option<ToolCall> {
    let name = fc.get("name")?.as_str()?.to_owned();
    let arguments = fc
        .get("args")
        .or_else(|| fc.get("arguments"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let id = fc
        .get("id")
        .and_then(|v| v.as_str())
        .map_or_else(|| format!("call_{idx}"), ToOwned::to_owned);
    Some(ToolCall {
        id,
        name,
        arguments,
    })
}

fn parse_usage_metadata(meta: Option<&Value>) -> TokenUsage {
    let Some(m) = meta else {
        return TokenUsage::default();
    };
    TokenUsage {
        input_tokens: m
            .get("promptTokenCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cached_input_tokens: m
            .get("cachedContentTokenCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        output_tokens: m
            .get("candidatesTokenCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        thinking_tokens: m
            .get("thoughtsTokenCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    }
}

/// Deterministic queue-backed mock `ModelAdapter` for offline TDD and `--simulate` runs.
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
    use valence_core::ElementTier;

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
        };

        let inter = Gemini4Adapter::build_interactions_payload(&req);
        assert_eq!(inter["model"], "models/gemini-4-carbon");
        assert!(inter["tools"].is_array());

        let gc = Gemini4Adapter::build_generate_content_payload(&req);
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
}
