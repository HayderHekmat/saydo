#![forbid(unsafe_code)]

mod db;
mod llm;

use std::collections::BTreeMap;
use std::env;
use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse};
use axum::routing::{get, post};
use axum::{Json, Router};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tiktoken_rs::{o200k_base, CoreBPE};
use utp_core::{parse_tablet, resolve_ref_slice, Tablet, UtpError, OP_ERR_PARSE};

use crate::db::{AuditReport, LedgerEntry, RefSummary, Store};
use crate::llm::{dispatch_with_retry, LlmConfig, LlmUsage, DEFAULT_UTP_SYSTEM_PROMPT};

const UI_HTML: &str = include_str!("ui.html");
const DEFAULT_BIND_ADDR: &str = "127.0.0.1:8060";
const DEFAULT_DB_PATH: &str = "utp_ledger.db";
const DEFAULT_TOKEN_POOL: u32 = 12_000;

struct AppState {
    store: Store,
    bpe: CoreBPE,
    http: Client,
    default_token_pool: u32,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    op_code: u8,
    error: String,
}

fn error_response(
    status: StatusCode,
    op_code: u8,
    error: impl Into<String>,
) -> axum::response::Response {
    (
        status,
        Json(ErrorBody {
            op_code,
            error: error.into(),
        }),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
struct UpsertRefRequest {
    id: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct TabletRequest {
    tablet: String,
}

#[derive(Debug, Serialize)]
struct ResolvedRefPayload {
    reference: String,
    content: String,
}

#[derive(Debug, Serialize)]
struct SealedTabletResponse {
    seq: i64,
    tablet_id: String,
    canonical: String,
    signed_tablet: String,
    seal_360: String,
    handle_60: String,
    prev_seal: String,
    utp_tokens: usize,
    json_equiv_tokens: usize,
    savings_tokens: isize,
    savings_pct: f64,
    resolved_refs: Vec<ResolvedRefPayload>,
    created_at: i64,
}

#[derive(Debug, Deserialize)]
struct DispatchRequest {
    tablet: String,
    #[serde(default)]
    token_pool: Option<u32>,
    #[serde(default)]
    system_prompt: Option<String>,
}

#[derive(Debug, Serialize)]
struct DispatchResponse {
    request_seq: i64,
    response_seq: i64,
    response_tablet: String,
    signed_tablet: String,
    seal_360: String,
    handle_60: String,
    attempts: u32,
    retries: u32,
    first_pass_valid: bool,
    max_tokens_enforced: u32,
    usage: LlmUsage,
    wall_clock_ms: u64,
    utp_tokens: usize,
    json_equiv_tokens: usize,
}

#[derive(Debug, Serialize)]
struct DispatchErrorBody {
    op_code: u8,
    error: String,
    attempts: u32,
    retries: u32,
    last_raw_output: String,
    wall_clock_ms: u64,
}

#[derive(Debug, Serialize)]
struct LedgerResponse {
    entries: Vec<LedgerEntry>,
    total_utp_tokens: i64,
    total_json_equiv_tokens: i64,
    overall_savings_pct: f64,
}

fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(serve_ui))
        .route("/api/refs", post(post_ref).get(get_refs))
        .route("/api/tablet", post(post_tablet))
        .route("/api/dispatch", post(post_dispatch))
        .route("/api/ledger", get(get_ledger))
        .route("/api/audit", get(get_audit))
        .with_state(state)
}

async fn serve_ui() -> Html<&'static str> {
    Html(UI_HTML)
}

async fn post_ref(
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpsertRefRequest>,
) -> axum::response::Response {
    let id = req.id.trim();
    if !id.starts_with('#') || id.len() < 2 || id.contains(char::is_whitespace) {
        return error_response(
            StatusCode::BAD_REQUEST,
            OP_ERR_PARSE,
            "reference id must start with '#' and contain no whitespace",
        );
    }

    match state.store.upsert_ref(id, &req.content) {
        Ok(summary) => (StatusCode::OK, Json(summary)).into_response(),
        Err(e) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            OP_ERR_PARSE,
            e.to_string(),
        ),
    }
}

async fn get_refs(State(state): State<Arc<AppState>>) -> axum::response::Response {
    match state.store.list_refs() {
        Ok(list) => (StatusCode::OK, Json::<Vec<RefSummary>>(list)).into_response(),
        Err(e) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            OP_ERR_PARSE,
            e.to_string(),
        ),
    }
}

async fn post_tablet(
    State(state): State<Arc<AppState>>,
    Json(req): Json<TabletRequest>,
) -> axum::response::Response {
    let tablet = match parse_tablet(&req.tablet) {
        Ok(t) => t,
        Err(e) => return error_response(StatusCode::BAD_REQUEST, e.op_code(), e.to_string()),
    };

    let resolved = match resolve_all_refs(&state.store, &tablet) {
        Ok(r) => r,
        Err(e) => {
            return error_response(StatusCode::UNPROCESSABLE_ENTITY, e.op_code(), e.to_string())
        }
    };

    match seal_tablet_entry(&state, &tablet, &resolved) {
        Ok((entry, signed_tablet, utp_tokens, json_equiv_tokens)) => {
            let savings_tokens = json_equiv_tokens as isize - utp_tokens as isize;
            let savings_pct = if json_equiv_tokens > 0 {
                (1.0 - (utp_tokens as f64 / json_equiv_tokens as f64)) * 100.0
            } else {
                0.0
            };

            (
                StatusCode::OK,
                Json(SealedTabletResponse {
                    seq: entry.seq,
                    tablet_id: entry.tablet_id,
                    canonical: entry.canonical,
                    signed_tablet,
                    seal_360: entry.seal_360,
                    handle_60: entry.handle_60,
                    prev_seal: entry.prev_seal,
                    utp_tokens,
                    json_equiv_tokens,
                    savings_tokens,
                    savings_pct,
                    resolved_refs: resolved,
                    created_at: entry.created_at,
                }),
            )
                .into_response()
        }
        Err(e) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            OP_ERR_PARSE,
            e.to_string(),
        ),
    }
}

async fn post_dispatch(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DispatchRequest>,
) -> axum::response::Response {
    let config = match LlmConfig::from_env() {
        Ok(c) => c,
        Err(msg) => return error_response(StatusCode::SERVICE_UNAVAILABLE, OP_ERR_PARSE, msg),
    };

    let tablet = match parse_tablet(&req.tablet) {
        Ok(t) => t,
        Err(e) => return error_response(StatusCode::BAD_REQUEST, e.op_code(), e.to_string()),
    };

    let resolved = match resolve_all_refs(&state.store, &tablet) {
        Ok(r) => r,
        Err(e) => {
            return error_response(StatusCode::UNPROCESSABLE_ENTITY, e.op_code(), e.to_string())
        }
    };

    let (req_entry, signed_req, _, _) = match seal_tablet_entry(&state, &tablet, &resolved) {
        Ok(v) => v,
        Err(e) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                OP_ERR_PARSE,
                e.to_string(),
            )
        }
    };

    let pool = req.token_pool.unwrap_or(state.default_token_pool);
    let max_tokens = tablet.max_tokens_for_session(pool);
    let system_prompt = req
        .system_prompt
        .as_deref()
        .unwrap_or(DEFAULT_UTP_SYSTEM_PROMPT);

    let mut user_payload = String::from(&signed_req);
    if !resolved.is_empty() {
        user_payload.push_str("\n\n--- RESOLVED_REFS ---\n");
        for item in &resolved {
            user_payload.push_str(&format!("[{}]\n{}\n", item.reference, item.content));
        }
    }

    match dispatch_with_retry(
        &state.http,
        &config,
        system_prompt,
        &user_payload,
        max_tokens,
    )
    .await
    {
        Ok(outcome) => {
            let resp_resolved = resolve_all_refs(&state.store, &outcome.tablet).unwrap_or_default();
            match seal_tablet_entry(&state, &outcome.tablet, &resp_resolved) {
                Ok((resp_entry, signed_resp, utp_tokens, json_equiv_tokens)) => (
                    StatusCode::OK,
                    Json(DispatchResponse {
                        request_seq: req_entry.seq,
                        response_seq: resp_entry.seq,
                        response_tablet: outcome.tablet.canonical(),
                        signed_tablet: signed_resp,
                        seal_360: resp_entry.seal_360,
                        handle_60: resp_entry.handle_60,
                        attempts: outcome.attempts,
                        retries: outcome.retries,
                        first_pass_valid: outcome.first_pass_valid,
                        max_tokens_enforced: max_tokens,
                        usage: outcome.usage,
                        wall_clock_ms: outcome.wall_clock_ms,
                        utp_tokens,
                        json_equiv_tokens,
                    }),
                )
                    .into_response(),
                Err(e) => error_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    OP_ERR_PARSE,
                    e.to_string(),
                ),
            }
        }
        Err(fail) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(DispatchErrorBody {
                op_code: OP_ERR_PARSE,
                error: fail.error,
                attempts: fail.attempts,
                retries: fail.retries,
                last_raw_output: fail.last_raw_output,
                wall_clock_ms: fail.wall_clock_ms,
            }),
        )
            .into_response(),
    }
}

async fn get_ledger(State(state): State<Arc<AppState>>) -> axum::response::Response {
    match state.store.list_ledger() {
        Ok(entries) => {
            let total_utp_tokens: i64 = entries.iter().map(|e| e.utp_tokens).sum();
            let total_json_equiv_tokens: i64 = entries.iter().map(|e| e.json_equiv_tokens).sum();
            let overall_savings_pct = if total_json_equiv_tokens > 0 {
                (1.0 - (total_utp_tokens as f64 / total_json_equiv_tokens as f64)) * 100.0
            } else {
                0.0
            };
            (
                StatusCode::OK,
                Json(LedgerResponse {
                    entries,
                    total_utp_tokens,
                    total_json_equiv_tokens,
                    overall_savings_pct,
                }),
            )
                .into_response()
        }
        Err(e) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            OP_ERR_PARSE,
            e.to_string(),
        ),
    }
}

async fn get_audit(State(state): State<Arc<AppState>>) -> axum::response::Response {
    match state.store.audit_chain() {
        Ok(report) => (StatusCode::OK, Json::<AuditReport>(report)).into_response(),
        Err(e) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            OP_ERR_PARSE,
            e.to_string(),
        ),
    }
}

fn resolve_all_refs(store: &Store, tablet: &Tablet) -> Result<Vec<ResolvedRefPayload>, UtpError> {
    let mut resolved = Vec::with_capacity(tablet.refs.len());
    for item in &tablet.refs {
        let record = store
            .get_ref(&item.id)
            .map_err(|_| UtpError::MissingReference {
                id: item.id.clone(),
            })?
            .ok_or_else(|| UtpError::MissingReference {
                id: item.id.clone(),
            })?;
        let slice = resolve_ref_slice(&item.id, &record.content, item.range)?;
        resolved.push(ResolvedRefPayload {
            reference: item.to_string(),
            content: slice,
        });
    }
    Ok(resolved)
}

fn seal_tablet_entry(
    state: &AppState,
    tablet: &Tablet,
    resolved_refs: &[ResolvedRefPayload],
) -> Result<(LedgerEntry, String, usize, usize)> {
    let canonical_unsigned = tablet.canonical_unsigned();

    // Build equivalent verbose inline JSON message for o200k_base token comparison.
    let mut inline_refs = BTreeMap::new();
    for r in resolved_refs {
        inline_refs.insert(r.reference.clone(), r.content.clone());
    }
    let json_equiv = serde_json::json!({
        "tablet_id": tablet.id,
        "header": {
            "from_role": tablet.header.from.as_str(),
            "to_role": tablet.header.to.as_str(),
            "operation_code": tablet.header.op,
        },
        "budget": {
            "token_quota_sixtieths": tablet.budget.quota,
            "priority_sixtieths": tablet.budget.priority,
        },
        "inline_context_payloads": inline_refs,
        "procedure_steps": tablet.steps.iter().map(|s| {
            serde_json::json!({
                "step": s.index,
                "stance": s.stance.to_string(),
                "action": s.verb,
                "arguments": s.args,
            })
        }).collect::<Vec<_>>(),
        "verification_checks": tablet.verification.checks,
    });
    let json_str = serde_json::to_string_pretty(&json_equiv)?;
    let json_equiv_tokens = state.bpe.encode_with_special_tokens(&json_str).len();

    // Estimate signed tablet token count deterministically (11-char handle adds constant width).
    let provisional_signed = format!("{canonical_unsigned} SIG:11111111111");
    let utp_tokens = state
        .bpe
        .encode_with_special_tokens(&provisional_signed)
        .len();

    let entry = state.store.seal_and_append(
        &tablet.id,
        &canonical_unsigned,
        utp_tokens,
        json_equiv_tokens,
    )?;

    let signed_tablet = tablet.with_signature(entry.handle_60.clone()).canonical();
    let exact_utp_tokens = state.bpe.encode_with_special_tokens(&signed_tablet).len();

    Ok((entry, signed_tablet, exact_utp_tokens, json_equiv_tokens))
}

#[tokio::main]
async fn main() -> Result<()> {
    let bind_addr: SocketAddr = env::var("UTP_BIND_ADDR")
        .unwrap_or_else(|_| DEFAULT_BIND_ADDR.to_owned())
        .parse()?;
    let db_path = env::var("UTP_DB_PATH").unwrap_or_else(|_| DEFAULT_DB_PATH.to_owned());
    let default_token_pool: u32 = env::var("UTP_TOKEN_POOL")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_TOKEN_POOL);

    let store = Store::open(&db_path)?;
    let bpe = o200k_base()?;
    let http = Client::builder().build()?;

    let state = Arc::new(AppState {
        store,
        bpe,
        http,
        default_token_pool,
    });

    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    println!("utp-proxy listening on http://{bind_addr} (db: {db_path})");
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> Arc<AppState> {
        Arc::new(AppState {
            store: Store::open_in_memory().expect("in-memory sqlite"),
            bpe: o200k_base().expect("o200k_base"),
            http: Client::new(),
            default_token_pool: DEFAULT_TOKEN_POOL,
        })
    }

    #[test]
    fn seal_chain_and_audit_succeeds() {
        let state = test_state();
        state
            .store
            .upsert_ref("#f1", "line1\nline2\nline3\nline4\n")
            .expect("upsert");

        let raw1 = "\
T#001
H: P->C OP:10
B: Q:15/60 PRI:30/60
R: #f1[1..3]
P:
  1. @ INSPECT_CODE #f1[1..3]
S: tests_pass";

        let t1 = parse_tablet(raw1).expect("valid");
        let r1 = resolve_all_refs(&state.store, &t1).expect("refs resolved");
        let (e1, _, utp1, json1) = seal_tablet_entry(&state, &t1, &r1).expect("sealed");
        assert!(utp1 < json1);
        assert_eq!(e1.seq, 1);

        let raw2 = raw1.replace("T#001", "T#002");
        let t2 = parse_tablet(&raw2).expect("valid");
        let r2 = resolve_all_refs(&state.store, &t2).expect("refs resolved");
        let (e2, _, _, _) = seal_tablet_entry(&state, &t2, &r2).expect("sealed");
        assert_eq!(e2.prev_seal, e1.seal_360);

        let audit = state.store.audit_chain().expect("audit");
        assert!(audit.valid);
        assert_eq!(audit.checked_entries, 2);
        assert_eq!(audit.broken_at_seq, None);
    }

    #[test]
    fn missing_ref_maps_to_op52() {
        let state = test_state();
        let raw = "\
T#099
H: P->C OP:05
B: Q:10/60 PRI:20/60
R: #missing[1..2]
P:
  1. @ READ_FILE #missing
S: ok";
        let t = parse_tablet(raw).expect("valid");
        let err = resolve_all_refs(&state.store, &t).unwrap_err();
        assert_eq!(err.op_code(), utp_core::OP_ERR_REF);
    }
}
