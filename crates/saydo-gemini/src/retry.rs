//! Shared transient HTTP retry helpers (`429`/`5xx` with `Idempotency-Key` and `Retry-After`)
//! used by the hosted model adapters.

use crate::error::ProviderError;
use crate::stream::StatusWriter;
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Maximum retry attempts on transient upstream HTTP errors (429/500/502/503/504/529).
pub(crate) const MAX_TRANSIENT_RETRIES: usize = 2;
/// Base backoff between transient retries.
pub(crate) const DEFAULT_RETRY_BASE: Duration = Duration::from_millis(250);
/// Upper cap on `Retry-After` honor delay so a turn never stalls indefinitely.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(5);

pub(crate) fn is_retryable_status(status: u16) -> bool {
    matches!(status, 429 | 500 | 502 | 503 | 504 | 529)
}

pub(crate) fn retry_delay(
    headers: &reqwest::header::HeaderMap,
    base: Duration,
    attempt: usize,
) -> Duration {
    if let Some(secs) = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
    {
        return Duration::from_secs(secs).min(MAX_RETRY_AFTER);
    }
    let factor = 1_u32.checked_shl(attempt.min(4) as u32).unwrap_or(16);
    base.saturating_mul(factor).min(MAX_RETRY_AFTER)
}

pub(crate) fn new_idempotency_key() -> String {
    format!("saydo-{}", Uuid::new_v4())
}

/// Sends an HTTP request with automatic `Idempotency-Key` reuse across up to
/// `MAX_TRANSIENT_RETRIES` attempts on transient `429`/`5xx` responses.
pub(crate) async fn send_with_retry<F>(
    provider_tag: &str,
    model: &str,
    retry_base: Duration,
    started: Instant,
    mut status_writer: Option<&mut StatusWriter>,
    mut build_request: F,
) -> Result<reqwest::Response, ProviderError>
where
    F: FnMut(&str) -> reqwest::RequestBuilder,
{
    let idempotency_key = new_idempotency_key();
    let mut attempt = 0_usize;
    loop {
        let resp = match build_request(&idempotency_key).send().await {
            Ok(resp) => resp,
            Err(err) => {
                let mapped = ProviderError::from(err);
                eprintln!(
                    "[{provider_tag}] error after {}ms model={model}: {mapped}",
                    started.elapsed().as_millis()
                );
                return Err(mapped);
            }
        };
        let status = resp.status();
        if is_retryable_status(status.as_u16()) && attempt < MAX_TRANSIENT_RETRIES {
            let delay = retry_delay(resp.headers(), retry_base, attempt);
            attempt += 1;
            if let Some(writer) = status_writer.as_deref_mut() {
                writer.set(&format!(
                    "Provider returned {}; retrying ({attempt}/{MAX_TRANSIENT_RETRIES})…",
                    status.as_u16()
                ));
            }
            eprintln!(
                "[{provider_tag}] transient HTTP {} model={model}; retrying in {}ms (attempt {attempt}/{MAX_TRANSIENT_RETRIES})",
                status.as_u16(),
                delay.as_millis()
            );
            tokio::time::sleep(delay).await;
            continue;
        }
        return Ok(resp);
    }
}

#[cfg(test)]
pub(crate) mod test_helpers {
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Spawns a local two-request TCP server that answers the first request with `503` and the
    /// second with `ok_response`, recording every `Idempotency-Key` header received.
    pub(crate) async fn spawn_503_then_ok_server(
        first_503_response: String,
        second_ok_response: String,
    ) -> (
        SocketAddr,
        Arc<Mutex<Vec<String>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_keys: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_keys_bg = Arc::clone(&seen_keys);

        let handle = tokio::spawn(async move {
            for attempt in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0_u8; 16 * 1024];
                let n = sock.read(&mut buf).await.unwrap();
                let req_str = String::from_utf8_lossy(&buf[..n]);
                if let Some(key) = req_str.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("idempotency-key")
                        .then(|| v.trim().to_owned())
                }) {
                    seen_keys_bg.lock().unwrap().push(key);
                }
                let resp = if attempt == 0 {
                    &first_503_response
                } else {
                    &second_ok_response
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        (addr, seen_keys, handle)
    }
}
