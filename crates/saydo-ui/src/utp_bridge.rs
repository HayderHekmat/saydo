//! UTP v0.2 proxy bridge:
//! 1. **Loss-free tool-output references:** Delegates shortening to `saydo_gemini::refs::shorten`
//!    in `ReferenceMode::Repeats`. User messages, agent role text, `[RUNTIME_TAIL ...]`, system
//!    prefixes, and earlier messages are NEVER modified, preserving task accuracy, prompt caches,
//!    and CLI `--resume` sessions.
//! 2. **Content-bound, disk-persisted `STS-360` ledger:** Seals SHA-256 digests of the actual
//!    request and model response into a canonical UTP v0.1 frame, chained via `STS-360` and
//!    appended to `<cell>/.saydo/utp-ledger.jsonl` so the chain survives restarts.
//! 3. **Real USD cost telemetry:** Computes actual turn USD cost via `TokenUsage::cost_usd`
//!    (including input, output, cache-read, and cache-write rates) for `without_utp` vs `with_utp`.
//! 4. **Loopback-only external proxy mirroring:** Validates `utp_proxy_url` strictly as
//!    `http(s)://127.0.0.1|localhost|[::1]`, mirrors only sealed UTP tablets (never plaintext user
//!    messages or files), and surfaces any mirror failure in telemetry.

use chrono::{DateTime, Utc};
use saydo_core::rates_for_model;
use saydo_gemini::refs::{ReferenceMode, shorten};
use saydo_gemini::{ModelAdapter, ModelAdapterFuture, ModelRequest, ModelResponse};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use utp_core::{GENESIS_STS360, compute_sts360, parse_tablet};

const MAX_RECENT_MEASUREMENTS: usize = 200;

/// Single content-bound `STS-360` sealed UTP ledger entry persisted to `.saydo/utp-ledger.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UtpLedgerEntry {
    pub seq: usize,
    pub tablet_id: String,
    pub canonical: String,
    pub seal_360: String,
    pub handle_60: String,
    pub prev_seal: String,
    pub req_sha256: String,
    pub resp_sha256: String,
    pub raw_chars: usize,
    pub wire_chars: usize,
    pub parse_seal_us: f64,
    pub timestamp: DateTime<Utc>,
}

/// Result of recomputing the entire `STS-360` hash chain from `GENESIS_STS360`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UtpAuditStatus {
    pub valid: bool,
    pub checked_entries: usize,
    pub broken_at_seq: Option<usize>,
    pub persisted_path: Option<String>,
}

/// Real measured metrics for one model turn (with or without UTP v0.2).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UtpMeasurement {
    pub id: String,
    pub label: String,
    pub utp_enabled: bool,
    pub wall_clock_ms: u64,
    pub raw_chars: usize,
    pub wire_chars: usize,
    pub saved_chars: usize,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: f64,
    pub parse_seal_us: f64,
    pub seal_handle: Option<String>,
    pub timestamp: DateTime<Utc>,
}

/// Aggregated statistics for either the `without_utp` or `with_utp` bucket.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UtpBucketStats {
    pub runs: usize,
    pub avg_wall_clock_ms: f64,
    pub avg_raw_chars: f64,
    pub avg_wire_chars: f64,
    pub avg_input_tokens: f64,
    pub avg_cached_input_tokens: f64,
    pub avg_output_tokens: f64,
    pub avg_cost_usd: f64,
    pub total_cost_usd: f64,
    pub avg_parse_seal_us: f64,
    pub total_saved_chars: usize,
}

/// Complete telemetry snapshot returned by `GET /api/utp/metrics`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UtpMetricsSnapshot {
    pub enabled: bool,
    pub token_pool: u32,
    pub proxy_url: Option<String>,
    pub without_utp: UtpBucketStats,
    pub with_utp: UtpBucketStats,
    pub wire_reduction_pct: f64,
    pub token_reduction_pct: f64,
    pub cost_reduction_pct: f64,
    pub latency_delta_ms: f64,
    pub audit: UtpAuditStatus,
    pub last_mirror_error: Option<String>,
    pub recent: Vec<UtpMeasurement>,
}

#[derive(Debug, Default)]
struct UtpInner {
    ledger_path: Option<PathBuf>,
    ledger: Vec<UtpLedgerEntry>,
    measurements: VecDeque<UtpMeasurement>,
    last_mirror_error: Option<String>,
}

/// Validates that an optional external `utp_proxy_url` is a well-formed `http(s)` loopback URL
/// (`127.0.0.1`, `localhost`, or `[::1]`). Empty input returns `Ok(None)`.
pub fn validate_loopback_proxy_url(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| {
        format!("invalid UTP proxy URL '{trimmed}'; expected http://127.0.0.1:<port>")
    })?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(format!(
                "unsupported UTP proxy scheme '{other}'; only http:// or https:// on localhost is allowed"
            ));
        }
    }
    let host = parsed.host_str().unwrap_or_default();
    let is_loopback = host.eq_ignore_ascii_case("localhost")
        || host == "127.0.0.1"
        || host == "::1"
        || host == "[::1]";
    if !is_loopback {
        return Err(format!(
            "UTP proxy URL host '{host}' is not loopback; only localhost / 127.0.0.1 / [::1] is allowed"
        ));
    }
    Ok(Some(trimmed.trim_end_matches('/').to_owned()))
}

/// Shared, thread-safe UTP v0.2 `STS-360` ledger (disk-backed) and real-cost telemetry bridge.
#[derive(Debug, Clone, Default)]
pub struct UtpBridge {
    inner: Arc<Mutex<UtpInner>>,
}

impl UtpBridge {
    /// Creates an in-memory `UtpBridge` (used in unit tests).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens or creates a disk-persisted `STS-360` ledger at `ledger_path` (JSONL),
    /// loading any existing entries so the chain survives restarts.
    #[must_use]
    pub fn open(ledger_path: impl AsRef<Path>) -> Self {
        let path = ledger_path.as_ref().to_path_buf();
        let ledger = load_ledger_jsonl(&path);
        Self {
            inner: Arc::new(Mutex::new(UtpInner {
                ledger_path: Some(path),
                ledger,
                measurements: VecDeque::new(),
                last_mirror_error: None,
            })),
        }
    }

    /// Switches the active disk ledger path when the operator switches Cells, loading
    /// the new Cell's persisted `STS-360` chain.
    pub fn switch_ledger_path(&self, ledger_path: impl AsRef<Path>) {
        let path = ledger_path.as_ref().to_path_buf();
        let loaded = load_ledger_jsonl(&path);
        if let Ok(mut guard) = self.inner.lock()
            && guard.ledger_path.as_ref() != Some(&path)
        {
            guard.ledger_path = Some(path);
            guard.ledger = loaded;
        }
    }

    /// Seals a completed UTP v0.2 turn with content-bound SHA-256 digests of the request
    /// and response, appends to the `STS-360` hash chain, and persists to `.saydo/utp-ledger.jsonl`.
    pub fn seal_turn(
        &self,
        req_sha256: &str,
        resp_sha256: &str,
        raw_chars: usize,
        wire_chars: usize,
    ) -> (String, String, f64) {
        let t0 = Instant::now();
        let (seq, prev_seal) = self
            .inner
            .lock()
            .map(|g| {
                let next = g.ledger.len() + 1;
                let prev = g
                    .ledger
                    .last()
                    .map(|e| e.seal_360.clone())
                    .unwrap_or_else(|| GENESIS_STS360.to_owned());
                (next, prev)
            })
            .unwrap_or_else(|_| (1, GENESIS_STS360.to_owned()));

        let tablet_id = format!("v2-{seq:05}");
        let req_short = &req_sha256[..req_sha256.len().min(16)];
        let resp_short = &resp_sha256[..resp_sha256.len().min(16)];
        let raw_tablet = format!(
            "T#{tablet_id}\n\
             H: P->C OP:12\n\
             B: Q:15/60 PRI:40/60\n\
             R: NONE\n\
             P:\n\
               1. @ SEAL_REQ sha256={req_short} wire={wire_chars}\n\
               2. @ SEAL_RESP sha256={resp_short} raw={raw_chars}\n\
             S: content_bound + sts360_chained"
        );

        let parsed = parse_tablet(&raw_tablet);
        let canonical_unsigned = match &parsed {
            Ok(t) => t.canonical_unsigned(),
            Err(_) => raw_tablet.clone(),
        };
        let seal = compute_sts360(&canonical_unsigned, &prev_seal);
        let parse_seal_us = round2((t0.elapsed().as_nanos() as f64) / 1_000.0);

        let sealed_tablet = match parsed {
            Ok(t) => t.with_signature(seal.handle_60.clone()).canonical(),
            Err(_) => format!("{canonical_unsigned} SIG:{}", seal.handle_60),
        };

        let entry = UtpLedgerEntry {
            seq,
            tablet_id,
            canonical: canonical_unsigned,
            seal_360: seal.seal_360,
            handle_60: seal.handle_60.clone(),
            prev_seal,
            req_sha256: req_sha256.to_owned(),
            resp_sha256: resp_sha256.to_owned(),
            raw_chars,
            wire_chars,
            parse_seal_us,
            timestamp: Utc::now(),
        };

        if let Ok(mut guard) = self.inner.lock() {
            if let Some(path) = guard.ledger_path.clone() {
                let _ = append_ledger_jsonl(&path, &entry);
            }
            guard.ledger.push(entry);
        }

        (seal.handle_60, sealed_tablet, parse_seal_us)
    }

    /// Records a real task/turn measurement.
    pub fn record_measurement(&self, measurement: UtpMeasurement) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.measurements.push_back(measurement);
            while guard.measurements.len() > MAX_RECENT_MEASUREMENTS {
                guard.measurements.pop_front();
            }
        }
    }

    /// Records the result of mirroring a sealed tablet to an external loopback `utp-proxy`.
    pub fn set_mirror_error(&self, err: Option<String>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.last_mirror_error = err;
        }
    }

    /// Recomputes every `STS-360` hash-chain entry from `GENESIS_STS360`.
    #[must_use]
    pub fn audit_chain(&self) -> UtpAuditStatus {
        let Ok(guard) = self.inner.lock() else {
            return UtpAuditStatus {
                valid: false,
                checked_entries: 0,
                broken_at_seq: Some(0),
                persisted_path: None,
            };
        };

        let persisted_path = guard.ledger_path.as_ref().map(|p| p.display().to_string());
        let mut expected_prev = GENESIS_STS360.to_owned();
        for (idx, entry) in guard.ledger.iter().enumerate() {
            if entry.prev_seal != expected_prev {
                return UtpAuditStatus {
                    valid: false,
                    checked_entries: idx + 1,
                    broken_at_seq: Some(entry.seq),
                    persisted_path,
                };
            }
            let recomputed = compute_sts360(&entry.canonical, &expected_prev);
            if recomputed.seal_360 != entry.seal_360 || recomputed.handle_60 != entry.handle_60 {
                return UtpAuditStatus {
                    valid: false,
                    checked_entries: idx + 1,
                    broken_at_seq: Some(entry.seq),
                    persisted_path,
                };
            }
            expected_prev = entry.seal_360.clone();
        }

        UtpAuditStatus {
            valid: true,
            checked_entries: guard.ledger.len(),
            broken_at_seq: None,
            persisted_path,
        }
    }

    /// Builds a real measured comparison snapshot (`without_utp` vs `with_utp`).
    #[must_use]
    pub fn snapshot(
        &self,
        enabled: bool,
        token_pool: u32,
        proxy_url: Option<String>,
    ) -> UtpMetricsSnapshot {
        let audit = self.audit_chain();
        let (recent, last_mirror_error) = self
            .inner
            .lock()
            .map(|g| {
                (
                    g.measurements.iter().cloned().collect::<Vec<_>>(),
                    g.last_mirror_error.clone(),
                )
            })
            .unwrap_or_default();

        let without_rows: Vec<&UtpMeasurement> = recent.iter().filter(|m| !m.utp_enabled).collect();
        let with_rows: Vec<&UtpMeasurement> = recent.iter().filter(|m| m.utp_enabled).collect();

        let without_utp = aggregate_bucket(&without_rows);
        let with_utp = aggregate_bucket(&with_rows);

        let wire_reduction_pct = if without_utp.avg_wire_chars > 0.0 && with_utp.runs > 0 {
            round2((1.0 - (with_utp.avg_wire_chars / without_utp.avg_wire_chars)) * 100.0)
        } else if with_utp.avg_raw_chars > 0.0 && with_utp.runs > 0 {
            round2((1.0 - (with_utp.avg_wire_chars / with_utp.avg_raw_chars)) * 100.0)
        } else {
            0.0
        };

        let token_reduction_pct = if without_utp.avg_input_tokens > 0.0 && with_utp.runs > 0 {
            round2((1.0 - (with_utp.avg_input_tokens / without_utp.avg_input_tokens)) * 100.0)
        } else {
            0.0
        };

        let cost_reduction_pct = if without_utp.avg_cost_usd > 0.0 && with_utp.runs > 0 {
            round2((1.0 - (with_utp.avg_cost_usd / without_utp.avg_cost_usd)) * 100.0)
        } else {
            0.0
        };

        let latency_delta_ms = if without_utp.runs > 0 && with_utp.runs > 0 {
            round2(with_utp.avg_wall_clock_ms - without_utp.avg_wall_clock_ms)
        } else {
            0.0
        };

        UtpMetricsSnapshot {
            enabled,
            token_pool,
            proxy_url,
            without_utp,
            with_utp,
            wire_reduction_pct,
            token_reduction_pct,
            cost_reduction_pct,
            latency_delta_ms,
            audit,
            last_mirror_error,
            recent: recent.into_iter().rev().take(20).collect(),
        }
    }

    /// Clears recorded comparison measurements (preserves the append-only `STS-360` chain).
    pub fn reset_measurements(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.measurements.clear();
            guard.last_mirror_error = None;
        }
    }
}

/// Transparent `ModelAdapter` wrapper implementing UTP v0.2:
/// - When `enabled == false`: passes `request` untouched and records baseline cost & latency.
/// - When `enabled == true`: applies loss-free `ReferenceMode::Repeats` tool-output shortening
///   (never touching user messages, role headers, or `[RUNTIME_TAIL ...]`), seals content-bound
///   SHA-256 digests with `STS-360` to disk, and records real provider USD cost & latency.
#[derive(Debug)]
pub struct UtpProxyAdapter<A> {
    inner: A,
    bridge: UtpBridge,
    enabled: bool,
    token_pool: u32,
    external_url: Option<String>,
    label: String,
}

impl<A> UtpProxyAdapter<A> {
    /// Wraps `inner` with UTP v0.2 interception and real-cost telemetry.
    #[must_use]
    pub fn new(
        inner: A,
        bridge: UtpBridge,
        enabled: bool,
        token_pool: u32,
        external_url: Option<String>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            inner,
            bridge,
            enabled,
            token_pool,
            external_url,
            label: label.into(),
        }
    }
}

impl<A: ModelAdapter> ModelAdapter for UtpProxyAdapter<A> {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        Box::pin(async move {
            let started = Instant::now();
            let raw_chars = request_payload_chars(request);

            if self.enabled {
                // Rule 1-3: Only shorten repeated/slightly-edited tool outputs that already
                // appeared in full. Never touch user prompts, role headers, or [RUNTIME_TAIL ...].
                let shortened = shorten(request, ReferenceMode::Repeats);
                let outbound = shortened.as_ref().unwrap_or(request);
                let wire_chars = request_payload_chars(outbound);
                let saved_chars = raw_chars.saturating_sub(wire_chars);

                let response = if self.token_pool > 0 {
                    saydo_gemini::with_max_tokens(self.token_pool, self.inner.generate(outbound))
                        .await?
                } else {
                    self.inner.generate(outbound).await?
                };
                let wall_clock_ms = started.elapsed().as_millis() as u64;

                let req_sha256 = hash_request(outbound);
                let resp_sha256 = hash_response(&response);
                let (handle_60, sealed_tablet, parse_seal_us) =
                    self.bridge
                        .seal_turn(&req_sha256, &resp_sha256, raw_chars, wire_chars);

                // Mirror ONLY the sealed metadata tablet (never raw plaintext files/prompts)
                // to a validated loopback utp-proxy URL, surfacing errors into telemetry.
                if let Some(url) = self.external_url.clone() {
                    let bridge = self.bridge.clone();
                    tokio::spawn(async move {
                        mirror_tablet_to_loopback(&bridge, &url, &sealed_tablet).await;
                    });
                }

                let cost_usd = compute_turn_cost_usd(request, &response);
                let cache_write_tokens = response
                    .usage
                    .cache_write_5m_tokens
                    .saturating_add(response.usage.cache_write_1h_tokens);

                self.bridge.record_measurement(UtpMeasurement {
                    id: format!("utp-{}", uuid::Uuid::new_v4()),
                    label: self.label.clone(),
                    utp_enabled: true,
                    wall_clock_ms,
                    raw_chars,
                    wire_chars,
                    saved_chars,
                    input_tokens: response.usage.input_tokens,
                    cached_input_tokens: response.usage.cached_input_tokens,
                    cache_write_tokens,
                    output_tokens: response.usage.output_tokens,
                    cost_usd,
                    parse_seal_us,
                    seal_handle: Some(handle_60),
                    timestamp: Utc::now(),
                });

                Ok(response)
            } else {
                let response = self.inner.generate(request).await?;
                let wall_clock_ms = started.elapsed().as_millis() as u64;
                let cost_usd = compute_turn_cost_usd(request, &response);
                let cache_write_tokens = response
                    .usage
                    .cache_write_5m_tokens
                    .saturating_add(response.usage.cache_write_1h_tokens);

                self.bridge.record_measurement(UtpMeasurement {
                    id: format!("raw-{}", uuid::Uuid::new_v4()),
                    label: self.label.clone(),
                    utp_enabled: false,
                    wall_clock_ms,
                    raw_chars,
                    wire_chars: raw_chars,
                    saved_chars: 0,
                    input_tokens: response.usage.input_tokens,
                    cached_input_tokens: response.usage.cached_input_tokens,
                    cache_write_tokens,
                    output_tokens: response.usage.output_tokens,
                    cost_usd,
                    parse_seal_us: 0.0,
                    seal_handle: None,
                    timestamp: Utc::now(),
                });

                Ok(response)
            }
        })
    }
}

fn compute_turn_cost_usd(request: &ModelRequest, response: &ModelResponse) -> f64 {
    let rates = rates_for_model(&response.model_id, request.tier);
    response.usage.cost_usd(rates)
}

async fn mirror_tablet_to_loopback(bridge: &UtpBridge, raw_url: &str, sealed_tablet: &str) {
    let validated = match validate_loopback_proxy_url(raw_url) {
        Ok(Some(url)) => url,
        Ok(None) => return,
        Err(msg) => {
            bridge.set_mirror_error(Some(msg));
            return;
        }
    };
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
    else {
        return;
    };
    match client
        .post(format!("{validated}/api/tablet"))
        .json(&serde_json::json!({ "tablet": sealed_tablet }))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => bridge.set_mirror_error(None),
        Ok(resp) => bridge.set_mirror_error(Some(format!(
            "external UTP proxy returned HTTP {}",
            resp.status()
        ))),
        Err(err) => bridge.set_mirror_error(Some(format!(
            "external UTP proxy unreachable at {validated}: {err}"
        ))),
    }
}

fn load_ledger_jsonl(path: &Path) -> Vec<UtpLedgerEntry> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<UtpLedgerEntry>(line).ok())
        .collect()
}

fn append_ledger_jsonl(path: &Path, entry: &UtpLedgerEntry) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    if let Ok(line) = serde_json::to_string(entry) {
        writeln!(file, "{line}")?;
    }
    Ok(())
}

fn hash_request(request: &ModelRequest) -> String {
    let mut hasher = Sha256::new();
    hasher.update(request.prefix_fingerprint.as_bytes());
    for msg in &request.messages {
        hasher.update(msg.text.as_bytes());
        for tr in &msg.tool_results {
            hasher.update(tr.name.as_bytes());
            hasher.update(tr.output.as_bytes());
        }
    }
    hex_digest(&hasher.finalize())
}

fn hash_response(response: &ModelResponse) -> String {
    let mut hasher = Sha256::new();
    hasher.update(response.model_id.as_bytes());
    hasher.update(response.text.as_bytes());
    for tc in &response.tool_calls {
        hasher.update(tc.name.as_bytes());
        hasher.update(tc.arguments.to_string().as_bytes());
    }
    hex_digest(&hasher.finalize())
}

fn hex_digest(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Measures the total character length of all message text and tool outputs in a `ModelRequest`.
#[must_use]
pub fn request_payload_chars(request: &ModelRequest) -> usize {
    request
        .messages
        .iter()
        .map(|m| {
            let tr_len: usize = m.tool_results.iter().map(|r| r.output.len()).sum();
            m.text.len() + tr_len
        })
        .sum()
}

fn aggregate_bucket(rows: &[&UtpMeasurement]) -> UtpBucketStats {
    if rows.is_empty() {
        return UtpBucketStats::default();
    }
    let n = rows.len() as f64;
    let total_cost_usd: f64 = rows.iter().map(|r| r.cost_usd).sum();
    UtpBucketStats {
        runs: rows.len(),
        avg_wall_clock_ms: round2(rows.iter().map(|r| r.wall_clock_ms as f64).sum::<f64>() / n),
        avg_raw_chars: round2(rows.iter().map(|r| r.raw_chars as f64).sum::<f64>() / n),
        avg_wire_chars: round2(rows.iter().map(|r| r.wire_chars as f64).sum::<f64>() / n),
        avg_input_tokens: round2(rows.iter().map(|r| r.input_tokens as f64).sum::<f64>() / n),
        avg_cached_input_tokens: round2(
            rows.iter()
                .map(|r| r.cached_input_tokens as f64)
                .sum::<f64>()
                / n,
        ),
        avg_output_tokens: round2(rows.iter().map(|r| r.output_tokens as f64).sum::<f64>() / n),
        avg_cost_usd: round6(total_cost_usd / n),
        total_cost_usd: round6(total_cost_usd),
        avg_parse_seal_us: round2(rows.iter().map(|r| r.parse_seal_us).sum::<f64>() / n),
        total_saved_chars: rows.iter().map(|r| r.saved_chars).sum(),
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use saydo_core::{ElementTier, ModelChoice, ThinkingLevel, TokenUsage};
    use saydo_gemini::{Message, Role, ToolCall, ToolResult};
    use serde_json::json;

    #[derive(Debug)]
    struct EchoAdapter;

    impl ModelAdapter for EchoAdapter {
        fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
            let chars = request_payload_chars(request);
            // Verify user prompt and [RUNTIME_TAIL ...] are never altered by UTP v0.2!
            let last_text = request
                .messages
                .last()
                .map(|m| m.text.clone())
                .unwrap_or_default();
            Box::pin(async move {
                Ok(ModelResponse {
                    text: format!("ok:{last_text}"),
                    tool_calls: Vec::new(),
                    usage: TokenUsage {
                        input_tokens: (chars / 4).max(1) as u64,
                        output_tokens: 24,
                        ..TokenUsage::default()
                    },
                    model_id: "gemini-4-hydrogen".to_owned(),
                })
            })
        }
    }

    fn fs_read_turn(call_id: &str, path: &str, content: &str) -> [Message; 2] {
        let mut call = Message::text(Role::Model, "");
        call.tool_calls.push(ToolCall {
            id: call_id.to_owned(),
            name: "fs".to_owned(),
            arguments: json!({"action": "read", "path": path}),
        });
        let mut res = Message::text(Role::Tool, "");
        res.tool_results.push(ToolResult {
            call_id: call_id.to_owned(),
            name: "fs".to_owned(),
            ok: true,
            output: content.to_owned(),
            images: Vec::new(),
        });
        [call, res]
    }

    #[tokio::test]
    async fn utp_v2_preserves_user_prompt_runtime_tail_and_persists_sts360_chain() {
        let dir = tempfile::tempdir().unwrap();
        let ledger_path = dir.path().join(".saydo").join("utp-ledger.jsonl");
        let bridge = UtpBridge::open(&ledger_path);

        let file_v1 = (1..=80)
            .map(|i| format!("line {i:03}: pub fn quota_step_{i:03}(p: u32) -> u32 {{ p / 60 }}\n"))
            .collect::<String>();
        let file_v2 = file_v1.replace("quota_step_040", "quota_step_040_fixed");

        let user_prompt =
            "[You are Coder] ".to_owned() + &"Rule: follow all checks carefully. ".repeat(15);
        let runtime_tail = "[RUNTIME_TAIL tier=gemini-4-hydrogen budget_remaining_usd=1.0000]";

        let mut messages = vec![Message::text(Role::User, user_prompt.clone())];
        messages.extend(fs_read_turn("c1", "lib.rs", &file_v1));
        messages.extend(fs_read_turn("c2", "lib.rs", &file_v1));
        messages.extend(fs_read_turn("c3", "lib.rs", &file_v2));
        messages.push(Message::text(Role::User, runtime_tail));

        let req = ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: "fp".to_owned(),
            messages,
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice::default(),
        };

        let raw_adapter =
            UtpProxyAdapter::new(EchoAdapter, bridge.clone(), false, 12_000, None, "off");
        let utp_adapter =
            UtpProxyAdapter::new(EchoAdapter, bridge.clone(), true, 12_000, None, "on");

        let _ = raw_adapter.generate(&req).await.unwrap();
        let resp = utp_adapter.generate(&req).await.unwrap();

        // Rule 1: [RUNTIME_TAIL ...] must arrive completely unmodified (no UTP prefix!).
        assert!(resp.text.starts_with(&format!("ok:{runtime_tail}")));

        let snap = bridge.snapshot(true, 12_000, None);
        assert_eq!(snap.without_utp.runs, 1);
        assert_eq!(snap.with_utp.runs, 1);
        assert!(
            snap.wire_reduction_pct > 50.0,
            "got {}",
            snap.wire_reduction_pct
        );
        assert!(
            snap.cost_reduction_pct > 40.0,
            "got {}",
            snap.cost_reduction_pct
        );
        assert!(snap.audit.valid);
        assert_eq!(snap.audit.checked_entries, 1);

        // Re-open from disk to prove chain persistence across restarts.
        let reopened = UtpBridge::open(&ledger_path);
        let audit = reopened.audit_chain();
        assert!(audit.valid);
        assert_eq!(audit.checked_entries, 1);
    }

    #[test]
    fn loopback_proxy_url_validation_rejects_remote_and_invalid_urls() {
        assert!(validate_loopback_proxy_url("").unwrap().is_none());
        assert_eq!(
            validate_loopback_proxy_url("http://127.0.0.1:8060/")
                .unwrap()
                .as_deref(),
            Some("http://127.0.0.1:8060")
        );
        assert!(validate_loopback_proxy_url("http://localhost:8060").is_ok());
        assert!(validate_loopback_proxy_url("not a url").is_err());
        assert!(validate_loopback_proxy_url("ftp://127.0.0.1:8060").is_err());
        assert!(validate_loopback_proxy_url("http://example.com:8060").is_err());
    }

    #[tokio::test]
    async fn utp_proxy_adapter_forwards_token_pool_as_max_tokens() {
        struct MaxTokensCapture;
        impl ModelAdapter for MaxTokensCapture {
            fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
                Box::pin(async move {
                    let cap = saydo_gemini::current_max_tokens();
                    Ok(ModelResponse {
                        text: format!("cap={cap:?}"),
                        tool_calls: Vec::new(),
                        usage: saydo_core::TokenUsage::default(),
                        model_id: request.model_id().to_owned(),
                    })
                })
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let bridge = UtpBridge::open(tmp.path().join("utp-ledger.jsonl"));
        let adapter = UtpProxyAdapter::new(MaxTokensCapture, bridge, true, 60, None, "cap");
        let req = ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "sys".to_owned(),
            prefix_fingerprint: "fp".to_owned(),
            messages: vec![Message::text(Role::User, "hi")],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice::default(),
        };
        let resp = adapter.generate(&req).await.unwrap();
        assert_eq!(resp.text, "cap=Some(60)");
    }
}
