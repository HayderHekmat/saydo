//! Loopback budget/vault proxy for external coding CLIs, prefix-cache drift headers,
//! and zero-plaintext `saydo://v1/import` deep-link parsing.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use saydo_core::{BudgetBreaker, BudgetLimit};
use saydo_gemini::{CircuitBreaker, DEFAULT_TTFT_LIMIT, PrefixDriftGuard};
use saydo_sentinel::SecretVault;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Configuration for the optional loopback proxy router.
#[derive(Debug, Clone)]
pub struct ProxyConfig {
    /// Base URL of the upstream API (e.g. `https://api.anthropic.com` or a local emulator).
    pub upstream_url: String,
    /// Optional Vault handle name to substitute for `{{SECRET:<handle>}}` in auth headers.
    pub allowed_host: Option<String>,
    /// Hard budget ceiling enforced before forwarding requests.
    pub budget: BudgetLimit,
    /// Timeout waiting for upstream response headers/body (TTFT stall trigger).
    pub ttft_limit: Duration,
}

impl ProxyConfig {
    /// Creates a loopback proxy config targeting `upstream_url` with default TTFT timeout.
    #[must_use]
    pub fn new(upstream_url: impl Into<String>, budget: BudgetLimit) -> Self {
        Self {
            upstream_url: upstream_url.into(),
            allowed_host: None,
            budget,
            ttft_limit: DEFAULT_TTFT_LIMIT,
        }
    }
}

/// Shared runtime state for [`proxy_router`].
#[derive(Debug, Clone)]
pub struct ProxyState {
    config: ProxyConfig,
    client: reqwest::Client,
    budget: Arc<Mutex<BudgetBreaker>>,
    breaker: Arc<CircuitBreaker>,
    drift: Arc<PrefixDriftGuard>,
    vault: Arc<Mutex<SecretVault>>,
    drift_count: Arc<AtomicU64>,
}

impl ProxyState {
    /// Builds proxy state using a redirect-disabled `reqwest::Client`.
    pub fn new(config: ProxyConfig, vault: SecretVault) -> Result<Self, reqwest::Error> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(config.ttft_limit)
            .build()?;
        let breaker = Arc::new(CircuitBreaker::default());
        let budget = Arc::new(Mutex::new(BudgetBreaker::new(config.budget)));
        Ok(Self {
            config,
            client,
            budget,
            breaker,
            drift: Arc::new(PrefixDriftGuard::new()),
            vault: Arc::new(Mutex::new(vault)),
            drift_count: Arc::new(AtomicU64::new(0)),
        })
    }

    /// Exposes the internal circuit breaker for tests/inspection.
    #[must_use]
    pub fn breaker(&self) -> &CircuitBreaker {
        &self.breaker
    }

    /// Exposes the internal budget breaker for recording pre-existing spend or tests.
    #[must_use]
    pub fn budget(&self) -> &Mutex<BudgetBreaker> {
        &self.budget
    }
}

/// Mounts the loopback proxy endpoints (`/v1/messages`, `/v1/chat/completions`, `/health`).
pub fn proxy_router(state: ProxyState) -> Router {
    Router::new()
        .route("/v1/messages", post(forward_messages))
        .route("/v1/chat/completions", post(forward_chat_completions))
        .route("/health", get(proxy_health))
        .with_state(state)
}

async fn proxy_health(State(state): State<ProxyState>) -> impl IntoResponse {
    let now = Instant::now();
    let circuit = format!("{:?}", state.breaker.state(&state.config.upstream_url, now));
    let snapshot = state
        .budget
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .snapshot();
    Json(serde_json::json!({
        "circuit": circuit,
        "remaining_usd": snapshot.remaining_usd,
        "remaining_tokens": snapshot.remaining_tokens,
        "prefix_drift_count": state.drift_count.load(Ordering::Relaxed),
    }))
}

async fn forward_messages(
    State(state): State<ProxyState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    forward_to(&state, "/v1/messages", headers, body).await
}

async fn forward_chat_completions(
    State(state): State<ProxyState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    forward_to(&state, "/v1/chat/completions", headers, body).await
}

async fn forward_to(
    state: &ProxyState,
    path: &str,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // 1. Pre-flight BudgetBreaker check.
    let budget_err = state
        .budget
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .check_can_proceed("proxy")
        .err();
    if let Some(err) = budget_err {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({ "error": err.to_string(), "code": "budget_exceeded" })),
        )
            .into_response();
    }

    // 2. CircuitBreaker check.
    let now = Instant::now();
    if !state.breaker.allow(&state.config.upstream_url, now) {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": "upstream circuit open", "code": "circuit_open" })),
        )
            .into_response();
    }

    // 3. Prefix-Cache Drift check on leading `system` + `tools` fields (or first system message).
    let session = headers
        .get("x-saydo-session")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("default");
    let drift_check = prefix_slice_for_drift(&body).map(|slice| state.drift.check(session, &slice));
    let drifted = drift_check
        .as_ref()
        .is_some_and(|d| d.drifted_from.is_some());
    if drifted {
        state.drift_count.fetch_add(1, Ordering::Relaxed);
    }

    // 4. Resolve `{{SECRET:<handle>}}` surrogates strictly via SecretVault.
    let target_host = state
        .config
        .allowed_host
        .clone()
        .or_else(|| host_of(&state.config.upstream_url))
        .unwrap_or_default();
    let mut resolved_auth: Vec<(HeaderName, String)> = Vec::new();
    for name in ["authorization", "x-api-key"] {
        if let Some(raw) = headers.get(name).and_then(|v| v.to_str().ok()) {
            let resolved = state
                .vault
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .resolve_placeholders("proxy", &target_host, raw);
            match resolved {
                Ok(val) => {
                    if let Ok(hn) = HeaderName::from_bytes(name.as_bytes()) {
                        resolved_auth.push((hn, val));
                    }
                }
                Err(err) => {
                    return (
                        StatusCode::FORBIDDEN,
                        Json(serde_json::json!({ "error": err.to_string(), "code": "secret_denied" })),
                    )
                        .into_response();
                }
            }
        }
    }

    // 5. Forward to upstream with TTFT timeout tracking.
    let url = format!("{}{path}", state.config.upstream_url.trim_end_matches('/'));
    let mut req = state
        .client
        .post(&url)
        .header("content-type", "application/json")
        .body(body);
    for (name, val) in resolved_auth {
        req = req.header(name, val);
    }

    let started = Instant::now();
    let upstream = match req.send().await {
        Ok(resp) => resp,
        Err(err) => {
            if err.is_timeout() {
                let _ = state.breaker.record_ttft_stall(
                    &state.config.upstream_url,
                    started.elapsed(),
                    state.config.ttft_limit,
                    Instant::now(),
                );
                return (
                    StatusCode::GATEWAY_TIMEOUT,
                    Json(serde_json::json!({ "error": "upstream TTFT stall", "code": "ttft_stall" })),
                )
                    .into_response();
            }
            let _ = state
                .breaker
                .record_failure(&state.config.upstream_url, Instant::now());
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": err.to_string(), "code": "upstream_error" })),
            )
                .into_response();
        }
    };

    let status_u16 = upstream.status().as_u16();
    let _ = state
        .breaker
        .record_status(&state.config.upstream_url, status_u16, Instant::now());
    let status = StatusCode::from_u16(status_u16).unwrap_or(StatusCode::BAD_GATEWAY);
    let resp_bytes = upstream.bytes().await.unwrap_or_default();

    // Record reported token usage into BudgetBreaker when present.
    if let Some(tokens) = extract_total_tokens(&resp_bytes) {
        let _ = state
            .budget
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .record_cost("proxy", 0.0, tokens);
    }

    let mut out = (status, resp_bytes).into_response();
    if let Some(d) = drift_check
        && let Ok(fp) = HeaderValue::from_str(&d.fingerprint[..16.min(d.fingerprint.len())])
    {
        out.headers_mut()
            .insert(HeaderName::from_static("x-saydo-prefix-fp"), fp);
    }
    if drifted {
        out.headers_mut().insert(
            HeaderName::from_static("x-saydo-prefix-drift"),
            HeaderValue::from_static("1"),
        );
    }
    out
}

fn prefix_slice_for_drift(body: &[u8]) -> Option<Vec<u8>> {
    let json: serde_json::Value = serde_json::from_slice(body).ok()?;
    let obj = json.as_object()?;
    let system = obj.get("system").or_else(|| {
        obj.get("messages")
            .and_then(|m| m.as_array())
            .and_then(|arr| arr.first())
            .filter(|first| first.get("role").and_then(|r| r.as_str()) == Some("system"))
    });
    let tools = obj.get("tools");
    if system.is_none() && tools.is_none() {
        return None;
    }
    serde_json::to_vec(&serde_json::json!({ "system": system, "tools": tools })).ok()
}

fn extract_total_tokens(body: &[u8]) -> Option<u64> {
    let json: serde_json::Value = serde_json::from_slice(body).ok()?;
    let usage = json.get("usage")?;
    if let Some(total) = usage.get("total_tokens").and_then(serde_json::Value::as_u64) {
        return Some(total);
    }
    let input = usage
        .get("input_tokens")
        .or_else(|| usage.get("prompt_tokens"))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let output = usage
        .get("output_tokens")
        .or_else(|| usage.get("completion_tokens"))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    (input + output > 0).then_some(input + output)
}

fn host_of(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host_port = rest.split('/').next()?;
    if host_port.starts_with('[') {
        host_port.split(']').next().map(|h| format!("{h}]"))
    } else {
        host_port.split(':').next().map(str::to_owned)
    }
}

/// Validated, secret-free proposal parsed from a `saydo://v1/import?...` deep link.
/// Always requires explicit operator confirmation before writing any config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportProposal {
    /// Human-readable provider name.
    pub name: String,
    /// Validated `http://` or `https://` endpoint URL.
    pub base_url: String,
    /// Optional suggested model identifier.
    pub model: Option<String>,
    /// Optional provider preset identifier.
    pub provider: Option<String>,
    /// Always `true`: deep links never silently mutate local configuration.
    pub needs_confirmation: bool,
}

/// Parses a `saydo://v1/import?...` URI without accepting plaintext secrets.
pub fn parse_import_link(uri: &str) -> Result<ImportProposal, String> {
    let query = uri
        .trim()
        .strip_prefix("saydo://v1/import?")
        .ok_or_else(|| "expected saydo://v1/import?... URI".to_owned())?;

    let mut name = None;
    let mut base_url = None;
    let mut model = None;
    let mut provider = None;

    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (raw_k, raw_v) = pair
            .split_once('=')
            .ok_or_else(|| format!("malformed query parameter: {pair}"))?;
        let key = percent_decode(raw_k)?;
        let val = percent_decode(raw_v)?;
        match key.as_str() {
            "api_key" | "key" | "token" | "secret" => {
                return Err(format!(
                    "refusing plaintext secret parameter `{key}` in deep link; add keys in the Vault instead"
                ));
            }
            "name" => name = Some(val),
            "base_url" => base_url = Some(val),
            "model" => model = Some(val),
            "provider" => provider = Some(val),
            _ => {}
        }
    }

    let name = name
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "missing required `name` parameter".to_owned())?;
    let base_url = base_url
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        .filter(|s| host_of(s).is_some_and(|h| !h.is_empty()))
        .ok_or_else(|| "missing or invalid http(s) `base_url` parameter".to_owned())?;

    Ok(ImportProposal {
        name,
        base_url,
        model: model.filter(|s| !s.trim().is_empty()),
        provider: provider.filter(|s| !s.trim().is_empty()),
        needs_confirmation: true,
    })
}

fn percent_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                let hex = input
                    .get(i + 1..i + 3)
                    .ok_or_else(|| "truncated percent-encoding".to_owned())?;
                let byte =
                    u8::from_str_radix(hex, 16).map_err(|_| "invalid percent-encoding".to_owned())?;
                out.push(byte);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "non-UTF-8 query parameter".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use tokio::net::TcpListener;

    async fn spawn_emulated_upstream(
        fail_first: usize,
        echo_auth: bool,
    ) -> (String, Arc<AtomicUsize>) {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        let app = Router::new().route(
            "/v1/messages",
            post(move |headers: HeaderMap, _body: Bytes| {
                let hits = Arc::clone(&hits_clone);
                async move {
                    let n = hits.fetch_add(1, Ordering::SeqCst);
                    if n < fail_first {
                        return (
                            StatusCode::TOO_MANY_REQUESTS,
                            Json(serde_json::json!({ "error": "rate_limit" })),
                        )
                            .into_response();
                    }
                    let auth = if echo_auth {
                        headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_owned()
                    } else {
                        String::new()
                    };
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({
                            "ok": true,
                            "seen_auth": auth,
                            "usage": { "input_tokens": 120, "output_tokens": 30 }
                        })),
                    )
                        .into_response()
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{addr}"), hits)
    }

    #[tokio::test]
    async fn proxy_injects_vault_secret_tracks_budget_and_flags_prefix_drift() {
        let (upstream, hits) = spawn_emulated_upstream(0, true).await;
        let mut vault = SecretVault::new();
        vault.register(
            "demo_key",
            "sk-real-secret-value",
            vec!["proxy".to_owned()],
            vec!["127.0.0.1".to_owned()],
        );
        let cfg = ProxyConfig::new(
            upstream,
            BudgetLimit {
                max_usd: 10.0,
                max_total_tokens: 200,
            },
        );
        let proxy_state = ProxyState::new(cfg, vault).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, proxy_router(proxy_state)).await;
        });

        let client = reqwest::Client::new();
        let url = format!("http://{proxy_addr}/v1/messages");

        // Turn 1: stable prefix, surrogate header resolved in RAM.
        let r1 = client
            .post(&url)
            .header("x-saydo-session", "cli-1")
            .header("authorization", "Bearer {{SECRET:demo_key}}")
            .json(&serde_json::json!({ "system": "stable", "messages": [] }))
            .send()
            .await
            .unwrap();
        assert_eq!(r1.status(), 200);
        assert!(r1.headers().get("x-saydo-prefix-drift").is_none());
        let body1: serde_json::Value = r1.json().await.unwrap();
        assert_eq!(body1["seen_auth"], "Bearer sk-real-secret-value");

        // Turn 2: changed system prefix -> drift header emitted; total tokens now 300 (>200).
        let r2 = client
            .post(&url)
            .header("x-saydo-session", "cli-1")
            .header("authorization", "Bearer {{SECRET:demo_key}}")
            .json(&serde_json::json!({ "system": "changed 2026", "messages": [] }))
            .send()
            .await
            .unwrap();
        assert_eq!(r2.status(), 200);
        assert_eq!(
            r2.headers()
                .get("x-saydo-prefix-drift")
                .and_then(|v| v.to_str().ok()),
            Some("1")
        );

        // Turn 3: BudgetBreaker trips BEFORE hitting upstream.
        let r3 = client
            .post(&url)
            .header("x-saydo-session", "cli-1")
            .json(&serde_json::json!({ "system": "changed 2026", "messages": [] }))
            .send()
            .await
            .unwrap();
        assert_eq!(r3.status(), 429);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn proxy_opens_circuit_after_repeated_upstream_429() {
        let (upstream, hits) = spawn_emulated_upstream(5, false).await;
        let cfg = ProxyConfig::new(upstream, BudgetLimit::default());
        let state = ProxyState::new(cfg, SecretVault::new()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, proxy_router(state)).await;
        });

        let client = reqwest::Client::new();
        let url = format!("http://{proxy_addr}/v1/messages");
        for _ in 0..3 {
            let resp = client
                .post(&url)
                .json(&serde_json::json!({ "messages": [] }))
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status(), 429);
        }
        // 4th request is short-circuited locally by CircuitBreaker (503) without hitting upstream.
        let blocked = client
            .post(&url)
            .json(&serde_json::json!({ "messages": [] }))
            .send()
            .await
            .unwrap();
        assert_eq!(blocked.status(), 503);
        assert_eq!(hits.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn import_link_parses_metadata_and_rejects_plaintext_secrets() {
        let ok = parse_import_link(
            "saydo://v1/import?name=My+Relay&base_url=https%3A%2F%2Frelay.example.com%2Fv1&model=claude-sonnet-4",
        )
        .unwrap();
        assert_eq!(ok.name, "My Relay");
        assert_eq!(ok.base_url, "https://relay.example.com/v1");
        assert_eq!(ok.model.as_deref(), Some("claude-sonnet-4"));
        assert!(ok.needs_confirmation);

        let err = parse_import_link(
            "saydo://v1/import?name=Bad&base_url=https://relay.example.com&api_key=sk-nope",
        )
        .unwrap_err();
        assert!(err.contains("plaintext secret"));
    }
}
