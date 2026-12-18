//! OpenAI Chat Completions adapter (`POST {base}/chat/completions`) with tool calling. One
//! client serves OpenAI, OpenRouter, a local Ollama and any other compatible endpoint.

use crate::adapter::{ModelAdapter, ModelAdapterFuture, image_base64};
use crate::error::ProviderError;
use crate::types::{ModelRequest, ModelResponse, Role, ThinkingLevel, ToolCall};
use serde_json::{Value, json};
use std::time::Duration;
use valence_core::{Provider, TokenUsage};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

/// Live client for an OpenAI-compatible endpoint.
#[derive(Clone)]
pub struct OpenAiCompatAdapter {
    provider: Provider,
    base_url: String,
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
        Ok(Self {
            provider,
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            api_key: api_key.filter(|k| !k.trim().is_empty()),
            client: reqwest::Client::builder()
                .timeout(REQUEST_TIMEOUT)
                .build()?,
        })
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
                Provider::OpenAi if valence_core::openai_takes_effort(model) => {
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
            text = format!(
                "[model returned no content: {}]",
                choice["finish_reason"]
                    .as_str()
                    .unwrap_or("no reason given")
            );
        }
        let n = |path: &str| body.pointer(path).and_then(Value::as_u64).unwrap_or(0);
        let usage = TokenUsage {
            input_tokens: n("/usage/prompt_tokens"),
            cached_input_tokens: n("/usage/prompt_tokens_details/cached_tokens"),
            output_tokens: n("/usage/completion_tokens"),
            thinking_tokens: 0,
        };
        let model = body["model"].as_str().unwrap_or(requested);
        Ok(ModelResponse {
            text,
            tool_calls,
            usage,
            // A local model is marked so it is priced at nothing.
            model_id: if self.provider == Provider::Ollama {
                format!("ollama:{model}")
            } else {
                model.to_owned()
            },
        })
    }
}

impl ModelAdapter for OpenAiCompatAdapter {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        Box::pin(async move {
            let payload = self.build_payload(request)?;
            let mut call = self
                .client
                .post(format!("{}/chat/completions", self.base_url))
                .json(&payload);
            if let Some(key) = &self.api_key {
                call = call.bearer_auth(key);
            }
            let resp = call.send().await?;
            let status = resp.status();
            let raw = resp.text().await?;
            if !status.is_success() {
                return Err(ProviderError::ApiStatus {
                    status: status.as_u16(),
                    body: raw,
                });
            }
            let mut response =
                self.parse_response(request.model_id(), &serde_json::from_str(&raw)?)?;
            if response.usage.total_tokens() == 0 {
                // No usage block (some local servers): estimate ~4 characters per token.
                response.usage.input_tokens = (payload.to_string().len() as u64).div_ceil(4);
                response.usage.output_tokens = (response.text.len() as u64).div_ceil(4);
            }
            Ok(response)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Message, ToolResult, ToolSchema};
    use valence_core::{ElementTier, ModelChoice, ThinkingLevel};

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
}
