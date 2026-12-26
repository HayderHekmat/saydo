//! Sign in with ChatGPT, OpenAI's flow for open-source and locally hosted apps, and the
//! Responses API adapter that spends the user's ChatGPT plan.
//!
//! The first sign-in registers Saydo with `client_id=dynamic_agent_client`; the callback
//! carries the issued `client_id`, which is saved with a stable host id outside any Cell (neither
//! is a credential). Tokens stay in memory only: an access token lives an hour and is refreshed
//! under one lock, because each refresh replaces the refresh token and a second refresh with the
//! old one would end the session.

use crate::adapter::{ModelAdapter, ModelAdapterFuture, image_base64};
use crate::catalog::pkce_challenge;
use crate::error::ProviderError;
use crate::types::{ModelRequest, ModelResponse, Role, ThinkingLevel, ToolCall};
use saydo_core::TokenUsage;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use uuid::Uuid;

/// The API the plan-billed requests go to.
pub const API_BASE: &str = "https://api.openai.com/v1";
/// Where the user sees and limits this app's usage of their plan.
pub const USAGE_URL: &str = "https://chatgpt.com/settings/usage";
const AUTHORIZE_URL: &str = "https://auth.openai.com/api/accounts/authorize";
const TOKEN_URL: &str = "https://auth.openai.com/api/accounts/oauth/token";
const DISCOVERY_URL: &str = "https://auth.openai.com/.well-known/openid-configuration";
const SCOPE: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const REGISTER: &str = "dynamic_agent_client";
const NAMESPACE: &str = "saydo";
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

/// What is kept on disk between runs.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Registration {
    /// `ext_agent_host_id`: chosen once per computer, opaque, never a user id.
    host_id: String,
    /// The `client_id` OpenAI issued at the first sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_id: Option<String>,
}

fn registration_path() -> Option<PathBuf> {
    if cfg!(test) {
        return Some(std::env::temp_dir().join("saydo-test").join("chatgpt.json"));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("saydo").join("chatgpt.json"))
}

fn load_registration() -> Registration {
    let mut reg: Registration = registration_path()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    if reg.host_id.is_empty() {
        reg.host_id = format!("urn:uuid:{}", Uuid::new_v4());
        save_registration(&reg);
    }
    reg
}

// ponytail: plain write, not atomic; the file holds two non-secret ids that a failed write only
// makes Saydo register again.
fn save_registration(reg: &Registration) {
    if let Some(path) = registration_path() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(reg) {
            let _ = std::fs::write(path, bytes);
        }
    }
}

/// One sign-in attempt: the page to open and what its callback is checked against.
#[derive(Debug, Clone)]
pub struct SignIn {
    /// OpenAI's sign-in page.
    pub url: String,
    /// The `state` the callback must carry.
    pub state: String,
    verifier: String,
    redirect: String,
    /// The saved issued id; `None` on a first registration.
    client_id: Option<String>,
}

/// Prepares a sign-in whose callback comes back to `http://127.0.0.1:{port}/auth/callback`
/// (OpenAI wants `127.0.0.1`, not `localhost`; only the port may change).
#[must_use]
pub fn start_sign_in(port: u16) -> SignIn {
    let reg = load_registration();
    let verifier = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let state = Uuid::new_v4().simple().to_string();
    let redirect = format!("http://127.0.0.1:{port}/auth/callback");
    let challenge = pkce_challenge(&verifier);
    // A fresh nonce goes into the ID token. Saydo uses no claim of that token, so it does not
    // check it; the access token alone authorizes requests.
    let nonce = Uuid::new_v4().simple().to_string();
    let mut params = vec![
        ("client_id", reg.client_id.as_deref().unwrap_or(REGISTER)),
        ("ext_agent_host_id", reg.host_id.as_str()),
        ("response_type", "code"),
        ("redirect_uri", redirect.as_str()),
        ("scope", SCOPE),
        ("resource", API_BASE),
        ("state", state.as_str()),
        ("nonce", nonce.as_str()),
        ("code_challenge_method", "S256"),
        ("code_challenge", challenge.as_str()),
    ];
    if reg.client_id.is_none() {
        params.insert(1, ("agent_name_hint", "Saydo"));
    }
    let url = reqwest::Url::parse_with_params(AUTHORIZE_URL, &params)
        .map(String::from)
        .unwrap_or_default();
    SignIn {
        url,
        state,
        verifier,
        redirect,
        client_id: reg.client_id,
    }
}

/// Ends a sign-in from its callback (`state` already checked): saves the issued client id,
/// swaps the code for tokens and keeps them. The error is a sentence for the user.
pub async fn finish_sign_in(
    attempt: &SignIn,
    code: &str,
    issued_client_id: Option<&str>,
) -> Result<(), String> {
    let client_id = issued_client_id
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .or_else(|| attempt.client_id.clone())
        .ok_or("OpenAI did not finish registering Saydo")?;
    if attempt.client_id.as_deref() != Some(client_id.as_str()) {
        let mut reg = load_registration();
        reg.client_id = Some(client_id.clone());
        save_registration(&reg);
    }
    let tokens = token_request(&[
        ("grant_type", "authorization_code"),
        ("client_id", &client_id),
        ("code", code),
        ("code_verifier", &attempt.verifier),
        ("redirect_uri", &attempt.redirect),
        ("resource", API_BASE),
    ])
    .await
    .map_err(|err| match err {
        ProviderError::ApiStatus { status, body } => {
            forget_refused_client(&body);
            format!(
                "OpenAI answered {status}: {}",
                body.chars().take(200).collect::<String>()
            )
        }
        other => other.to_string(),
    })?;
    let refresh = tokens.refresh.ok_or("OpenAI sent no refresh token")?;
    *session().lock().await = Some(Session {
        client_id,
        access: tokens.access,
        refresh,
        expires: tokens.expires,
    });
    Ok(())
}

fn forget_refused_client(body: &str) {
    if body.contains("invalid_client") {
        forget_client_id();
    }
}

/// Forgets a saved client id that OpenAI refused (`invalid_client`), so the next sign-in
/// registers again.
pub fn forget_client_id() {
    let mut reg = load_registration();
    if reg.client_id.take().is_some() {
        save_registration(&reg);
    }
}

#[derive(Debug)]
struct Session {
    client_id: String,
    access: String,
    refresh: String,
    expires: Instant,
}

fn session() -> &'static Mutex<Option<Session>> {
    static SESSION: OnceLock<Mutex<Option<Session>>> = OnceLock::new();
    SESSION.get_or_init(|| Mutex::new(None))
}

/// A ChatGPT account is signed in now.
pub async fn signed_in() -> bool {
    session().lock().await.is_some()
}

/// A valid access token, refreshed first when it ends within a minute. A refresh token that
/// OpenAI refuses ends the session: the user signs in again.
pub async fn access_token() -> Result<String, ProviderError> {
    let mut slot = session().lock().await;
    let current = slot.as_mut().ok_or(ProviderError::MissingApiKey)?;
    if current.expires > Instant::now() + Duration::from_secs(60) {
        return Ok(current.access.clone());
    }
    let result = token_request(&[
        ("grant_type", "refresh_token"),
        ("client_id", &current.client_id),
        ("refresh_token", &current.refresh),
        ("resource", API_BASE),
    ])
    .await;
    match result {
        Ok(tokens) => {
            current.access = tokens.access;
            current.expires = tokens.expires;
            if let Some(refresh) = tokens.refresh {
                current.refresh = refresh;
            }
            Ok(current.access.clone())
        }
        // `invalid_grant`, `refresh_token_reused`, an expired token...: the grant is gone.
        Err(ProviderError::ApiStatus {
            status: 400 | 401,
            body,
        }) => {
            forget_refused_client(&body);
            *slot = None;
            Err(ProviderError::ApiStatus {
                status: 401,
                body: "The ChatGPT sign-in ended. Sign in again in Settings, Models.".to_owned(),
            })
        }
        Err(other) => Err(other),
    }
}

/// Signs out: forgets the tokens and asks OpenAI to revoke the refresh token.
// ponytail: one revocation attempt; OpenAI asks for retries with backoff on a network error or
// 5xx. The user can also disconnect Saydo in ChatGPT settings.
pub async fn sign_out() {
    let Some(gone) = session().lock().await.take() else {
        return;
    };
    let Ok(client) = reqwest::Client::builder().timeout(HTTP_TIMEOUT).build() else {
        return;
    };
    let endpoint = match client.get(DISCOVERY_URL).send().await {
        Ok(resp) => resp
            .json::<Value>()
            .await
            .ok()
            .and_then(|doc| doc["revocation_endpoint"].as_str().map(str::to_owned)),
        Err(_) => None,
    };
    if let Some(endpoint) = endpoint {
        let _ = client
            .post(endpoint)
            .form(&[
                ("token", gone.refresh.as_str()),
                ("token_type_hint", "refresh_token"),
                ("client_id", gone.client_id.as_str()),
            ])
            .send()
            .await;
    }
}

struct Tokens {
    access: String,
    refresh: Option<String>,
    expires: Instant,
}

async fn token_request(form: &[(&str, &str)]) -> Result<Tokens, ProviderError> {
    let resp = reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .build()?
        .post(TOKEN_URL)
        .form(form)
        .send()
        .await?;
    let status = resp.status().as_u16();
    let raw = resp.text().await?;
    if !(200..300).contains(&status) {
        return Err(ProviderError::ApiStatus { status, body: raw });
    }
    parse_tokens(&serde_json::from_str(&raw)?)
}

fn parse_tokens(body: &Value) -> Result<Tokens, ProviderError> {
    let access = body["access_token"]
        .as_str()
        .filter(|token| !token.is_empty())
        .ok_or_else(|| ProviderError::Decode("OpenAI sent no access token".to_owned()))?;
    Ok(Tokens {
        access: access.to_owned(),
        refresh: body["refresh_token"]
            .as_str()
            .filter(|token| !token.is_empty())
            .map(str::to_owned),
        expires: Instant::now() + Duration::from_secs(body["expires_in"].as_u64().unwrap_or(3600)),
    })
}

/// Responses API client on the signed-in ChatGPT plan.
#[derive(Debug, Clone)]
pub struct ChatGptAdapter {
    client: reqwest::Client,
}

impl ChatGptAdapter {
    /// Creates the client; the token is read from the session on each call.
    pub fn new() -> Result<Self, ProviderError> {
        Ok(Self {
            client: reqwest::Client::builder()
                .timeout(REQUEST_TIMEOUT)
                .build()?,
        })
    }

    /// Builds the body of `POST /v1/responses`. The plan flow needs `store: false` and
    /// `stream: true`, takes no `previous_response_id` (history is sent each time) and refuses
    /// `system` items, so the prefix goes into `instructions` and steering into developer items.
    pub fn build_payload(request: &ModelRequest) -> Result<Value, ProviderError> {
        let model = request
            .choice
            .model
            .as_deref()
            .ok_or_else(|| ProviderError::NoModel("ChatGPT".to_owned()))?;
        let mut input = Vec::new();
        for msg in &request.messages {
            match msg.role {
                Role::Model => {
                    if !msg.text.is_empty() {
                        input.push(json!({"role": "assistant", "content": msg.text}));
                    }
                    input.extend(msg.tool_calls.iter().map(|call| {
                        json!({
                            "type": "function_call",
                            "call_id": call.id,
                            "name": call.name,
                            "arguments": call.arguments.to_string(),
                        })
                    }));
                }
                Role::Tool => {
                    let mut images = Vec::new();
                    for result in &msg.tool_results {
                        input.push(json!({
                            "type": "function_call_output",
                            "call_id": result.call_id,
                            "output": result.output,
                        }));
                        images.extend(result.images.iter().filter_map(|img| {
                            let data = image_base64(img)?;
                            Some(json!({
                                "type": "input_image",
                                "image_url": format!("data:{};base64,{data}", img.mime_type),
                            }))
                        }));
                    }
                    if !images.is_empty() {
                        input.push(json!({"role": "user", "content": images}));
                    }
                }
                Role::User => input.push(json!({"role": "user", "content": msg.text})),
                Role::System => input.push(json!({"role": "developer", "content": msg.text})),
            }
        }
        let mut payload = json!({
            "model": model,
            "input": input,
            "store": false,
            "stream": true,
        });
        if !request.system_prefix.trim().is_empty() {
            payload["instructions"] = json!(request.system_prefix);
        }
        if !request.hydrated_tools.is_empty() {
            // The plan flow wants function tools grouped in a namespace (or sent as
            // `additional_tools` items), not as bare top-level functions.
            let functions: Vec<Value> = request
                .hydrated_tools
                .iter()
                .map(|tool| {
                    // `strict` would demand every property be required; Saydo's schemas are not.
                    json!({
                        "type": "function",
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.parameters,
                        "strict": false,
                    })
                })
                .collect();
            payload["tools"] = json!([{
                "type": "namespace",
                "name": NAMESPACE,
                "description": "Saydo's tools for this folder.",
                "tools": functions,
            }]);
            if request.tools_disabled {
                payload["tool_choice"] = json!("none");
            }
        }
        if let Some(effort) = request.choice.effort {
            let effort = match effort {
                ThinkingLevel::Extra => "high",
                level => level.as_str(),
            };
            payload["reasoning"] = json!({ "effort": effort });
        }
        Ok(payload)
    }

    /// Reads the server-sent events of a Responses stream. Only `response.completed` counts as
    /// an answer; `response.failed` and `error` events become errors.
    pub fn parse_stream(raw: &str) -> Result<ModelResponse, ProviderError> {
        for line in raw.lines() {
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let Ok(event) = serde_json::from_str::<Value>(data.trim()) else {
                continue;
            };
            match event["type"].as_str() {
                Some("response.completed") => return Self::parse_response(&event["response"]),
                Some("response.failed") => {
                    return Err(plan_error(400, &event["response"]["error"].to_string()));
                }
                Some("error") => return Err(plan_error(400, &event.to_string())),
                _ => {}
            }
        }
        Err(ProviderError::Decode(
            "the ChatGPT stream ended before `response.completed`".to_owned(),
        ))
    }

    /// Reads a finished Responses object: text from `message` items, calls from `function_call`.
    pub fn parse_response(response: &Value) -> Result<ModelResponse, ProviderError> {
        let mut text = String::new();
        let mut tool_calls = Vec::new();
        for item in response["output"].as_array().into_iter().flatten() {
            match item["type"].as_str() {
                Some("message") => {
                    for part in item["content"].as_array().into_iter().flatten() {
                        if let Some(piece) =
                            part["text"].as_str().or_else(|| part["refusal"].as_str())
                        {
                            text.push_str(piece);
                        }
                    }
                }
                Some("function_call") => {
                    let raw = item["arguments"].as_str().unwrap_or("{}");
                    tool_calls.push(ToolCall {
                        id: item["call_id"].as_str().unwrap_or_default().to_owned(),
                        // Bare or namespaced (`saydo.fs`): Saydo's tools are known by the bare name.
                        name: item["name"]
                            .as_str()
                            .map(|name| name.strip_prefix("saydo.").unwrap_or(name))
                            .unwrap_or_default()
                            .to_owned(),
                        arguments: serde_json::from_str(raw).unwrap_or_else(|_| json!(raw)),
                    });
                }
                _ => {}
            }
        }
        if text.trim().is_empty() && tool_calls.is_empty() {
            text = format!(
                "[model returned no content: {}]",
                response["status"].as_str().unwrap_or("no reason given")
            );
        }
        let n = |path: &str| response.pointer(path).and_then(Value::as_u64).unwrap_or(0);
        Ok(ModelResponse {
            text,
            tool_calls,
            usage: TokenUsage {
                input_tokens: n("/usage/input_tokens"),
                cached_input_tokens: n("/usage/input_tokens_details/cached_tokens"),
                output_tokens: n("/usage/output_tokens"),
                thinking_tokens: 0,
                ..TokenUsage::default()
            },
            // Marked so the receipt prices it at nothing: it runs on the user's plan.
            model_id: format!(
                "chatgpt:{}",
                response["model"].as_str().unwrap_or("unknown")
            ),
        })
    }
}

/// An error of the plan flow; a usage limit gets the words OpenAI asks apps to show.
fn plan_error(status: u16, body: &str) -> ProviderError {
    if body.contains("usage_limit_exceeded") {
        return ProviderError::ApiStatus {
            status: 429,
            body: format!(
                "Usage limit reached. Review your plan or this app's limit in ChatGPT settings: {USAGE_URL}"
            ),
        };
    }
    ProviderError::ApiStatus {
        status,
        body: body.chars().take(500).collect(),
    }
}

impl ModelAdapter for ChatGptAdapter {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        Box::pin(async move {
            let payload = Self::build_payload(request)?;
            let token = access_token().await?;
            let resp = self
                .client
                .post(format!("{API_BASE}/responses"))
                .bearer_auth(token)
                .header("Accept", "text/event-stream")
                .json(&payload)
                .send()
                .await?;
            let status = resp.status().as_u16();
            let raw = resp.text().await?;
            if !(200..300).contains(&status) {
                return Err(plan_error(status, &raw));
            }
            Self::parse_stream(&raw)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Message, ToolResult, ToolSchema};
    use saydo_core::{ElementTier, ModelChoice, Provider};

    #[test]
    fn the_sign_in_page_registers_on_127_0_0_1() {
        let attempt = start_sign_in(1455);
        let url = reqwest::Url::parse(&attempt.url).unwrap();
        let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(url.as_str().split('?').next(), Some(AUTHORIZE_URL));
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:1455/auth/callback");
        assert_eq!(q["scope"], SCOPE);
        assert_eq!(q["resource"], API_BASE);
        assert_eq!(q["code_challenge"], pkce_challenge(&attempt.verifier));
        assert_eq!(q["state"], attempt.state);
        assert!(q["ext_agent_host_id"].starts_with("urn:uuid:"));
        // A first sign-in names the app; a saved client id signs in without registering again.
        assert_eq!(
            q["client_id"] == REGISTER,
            q.contains_key("agent_name_hint")
        );
    }

    #[test]
    fn a_tool_loop_round_trips_through_the_responses_shape() {
        let req = ModelRequest {
            tier: ElementTier::Carbon,
            thinking_level: ThinkingLevel::High,
            system_prefix: "You are Saydo.".to_owned(),
            prefix_fingerprint: String::new(),
            messages: vec![
                Message::text(Role::User, "list files"),
                Message {
                    role: Role::Model,
                    text: String::new(),
                    tool_calls: vec![ToolCall {
                        id: "call_1".to_owned(),
                        name: "fs".to_owned(),
                        arguments: json!({"action": "list"}),
                    }],
                    tool_results: Vec::new(),
                },
                Message {
                    role: Role::Tool,
                    text: String::new(),
                    tool_calls: Vec::new(),
                    tool_results: vec![ToolResult {
                        call_id: "call_1".to_owned(),
                        name: "fs".to_owned(),
                        ok: true,
                        output: "a.txt".to_owned(),
                        images: Vec::new(),
                    }],
                },
                Message::text(Role::System, "budget low"),
            ],
            hydrated_tools: vec![ToolSchema {
                name: "fs".to_owned(),
                description: "files".to_owned(),
                parameters: json!({"type": "object"}),
            }],
            tools_disabled: true,
            choice: ModelChoice {
                provider: Some(Provider::ChatGpt),
                model: Some("gpt-6.1-sol".to_owned()),
                effort: Some(ThinkingLevel::Extra),
            },
        };
        let body = ChatGptAdapter::build_payload(&req).unwrap();
        assert_eq!(body["store"], false);
        assert_eq!(body["stream"], true);
        assert_eq!(body["instructions"], "You are Saydo.");
        assert_eq!(body["input"][1]["type"], "function_call");
        assert_eq!(body["input"][1]["arguments"], r#"{"action":"list"}"#);
        assert_eq!(body["input"][2]["type"], "function_call_output");
        assert_eq!(body["input"][3]["role"], "developer");
        assert_eq!(body["tools"][0]["type"], "namespace");
        assert_eq!(body["tools"][0]["tools"][0]["name"], "fs");
        assert_eq!(body["tools"][0]["tools"][0]["strict"], false);
        assert_eq!(body["tool_choice"], "none");
        assert_eq!(body["reasoning"]["effort"], "high");
        let no_model = ModelRequest {
            choice: ModelChoice::default(),
            ..req
        };
        assert!(matches!(
            ChatGptAdapter::build_payload(&no_model),
            Err(ProviderError::NoModel(_))
        ));

        let stream = concat!(
            "event: response.created\ndata: {\"type\":\"response.created\"}\n\n",
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hi\"}\n\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"model\":\"gpt-6.1-sol\",\"status\":\"completed\",",
            "\"output\":[{\"type\":\"reasoning\"},{\"type\":\"message\",\"content\":[{\"type\":\"output_text\",\"text\":\"Hi\"}]},",
            "{\"type\":\"function_call\",\"call_id\":\"call_2\",\"name\":\"saydo.fs\",\"arguments\":\"{\\\"action\\\":\\\"read\\\"}\"}],",
            "\"usage\":{\"input_tokens\":10,\"input_tokens_details\":{\"cached_tokens\":4},\"output_tokens\":3}}}\n\n",
        );
        let answer = ChatGptAdapter::parse_stream(stream).unwrap();
        assert_eq!(answer.text, "Hi");
        assert_eq!(answer.tool_calls[0].id, "call_2");
        assert_eq!(answer.tool_calls[0].name, "fs");
        assert_eq!(answer.tool_calls[0].arguments["action"], "read");
        assert_eq!(answer.usage.cached_input_tokens, 4);
        assert_eq!(answer.model_id, "chatgpt:gpt-6.1-sol");

        let limit = "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"subscription_sharing_usage_limit_exceeded\"}}}\n";
        let err = ChatGptAdapter::parse_stream(limit).unwrap_err().to_string();
        assert!(err.contains("Usage limit reached") && err.contains(USAGE_URL));
        assert!(ChatGptAdapter::parse_stream("data: {\"type\":\"response.created\"}\n").is_err());
    }

    #[test]
    fn token_answers_are_read() {
        let tokens = parse_tokens(&json!({
            "access_token": "a", "refresh_token": "r", "expires_in": 3600, "token_type": "Bearer"
        }))
        .unwrap();
        assert_eq!(
            (tokens.access.as_str(), tokens.refresh.as_deref()),
            ("a", Some("r"))
        );
        assert!(tokens.expires > Instant::now() + Duration::from_secs(3500));
        assert!(parse_tokens(&json!({"refresh_token": "r"})).is_err());
    }
}
