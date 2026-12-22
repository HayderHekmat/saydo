//! Lightweight thread-safe circuit breaker and TTFT stall detector for upstream providers.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Default consecutive failures before opening a circuit.
pub const DEFAULT_FAILURE_THRESHOLD: u32 = 3;
/// Default cooldown before an open circuit allows a half-open probe.
pub const DEFAULT_COOLDOWN: Duration = Duration::from_secs(30);
/// Default time-to-first-token limit before treating a stream as stalled.
pub const DEFAULT_TTFT_LIMIT: Duration = Duration::from_secs(15);

/// State of a single provider circuit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitState {
    Closed,
    Open,
    HalfOpen,
}

#[derive(Debug)]
struct Entry {
    failures: u32,
    opened_at: Option<Instant>,
}

/// Per-provider circuit breaker with HTTP status and TTFT-stall triggers.
// ponytail: single Mutex map; fine for <100 providers, shard only if contention appears.
#[derive(Debug)]
pub struct CircuitBreaker {
    threshold: u32,
    cooldown: Duration,
    entries: Mutex<HashMap<String, Entry>>,
}

impl Default for CircuitBreaker {
    fn default() -> Self {
        Self::new(DEFAULT_FAILURE_THRESHOLD, DEFAULT_COOLDOWN)
    }
}

impl CircuitBreaker {
    /// Creates a circuit breaker that opens after `threshold` consecutive failures
    /// and probes again after `cooldown`.
    #[must_use]
    pub fn new(threshold: u32, cooldown: Duration) -> Self {
        Self {
            threshold: threshold.max(1),
            cooldown,
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Current effective state for `provider` at `now`.
    #[must_use]
    pub fn state(&self, provider: &str, now: Instant) -> CircuitState {
        let map = self.lock();
        let Some(entry) = map.get(provider) else {
            return CircuitState::Closed;
        };
        match entry.opened_at {
            None => CircuitState::Closed,
            Some(at) if now.saturating_duration_since(at) >= self.cooldown => {
                CircuitState::HalfOpen
            }
            Some(_) => CircuitState::Open,
        }
    }

    /// Returns `true` if a request to `provider` should proceed.
    #[must_use]
    pub fn allow(&self, provider: &str, now: Instant) -> bool {
        self.state(provider, now) != CircuitState::Open
    }

    /// Picks the first non-open candidate from an ordered failover queue.
    #[must_use]
    pub fn select_next<'a>(&self, candidates: &'a [&'a str], now: Instant) -> Option<&'a str> {
        candidates.iter().copied().find(|id| self.allow(id, now))
    }

    /// Resets failure count and closes the circuit for `provider`.
    pub fn record_success(&self, provider: &str) {
        self.lock().remove(provider);
    }

    /// Records a failure and returns the resulting circuit state.
    pub fn record_failure(&self, provider: &str, now: Instant) -> CircuitState {
        let mut map = self.lock();
        let entry = map.entry(provider.to_owned()).or_insert(Entry {
            failures: 0,
            opened_at: None,
        });
        entry.failures = entry.failures.saturating_add(1);
        if entry.failures >= self.threshold {
            entry.opened_at = Some(now);
            CircuitState::Open
        } else {
            CircuitState::Closed
        }
    }

    /// Records an HTTP status; `429` and `5xx` count as breaker failures, `2xx`/`3xx` close it.
    pub fn record_status(&self, provider: &str, status: u16, now: Instant) -> CircuitState {
        if status == 429 || (500..=599).contains(&status) {
            self.record_failure(provider, now)
        } else if (200..400).contains(&status) {
            self.record_success(provider);
            CircuitState::Closed
        } else {
            self.state(provider, now)
        }
    }

    /// Trips a failure if time-to-first-token `elapsed` reached `limit`.
    /// Returns `true` when classified as a stall.
    pub fn record_ttft_stall(
        &self,
        provider: &str,
        elapsed: Duration,
        limit: Duration,
        now: Instant,
    ) -> bool {
        if elapsed >= limit {
            let _ = self.record_failure(provider, now);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_on_429_and_5xx_fails_over_then_recovers_after_cooldown() {
        let cb = CircuitBreaker::new(2, Duration::from_secs(10));
        let t0 = Instant::now();

        assert_eq!(cb.state("primary", t0), CircuitState::Closed);
        assert_eq!(cb.record_status("primary", 429, t0), CircuitState::Closed);
        assert_eq!(cb.record_status("primary", 503, t0), CircuitState::Open);
        assert!(!cb.allow("primary", t0));

        // Failover selects backup while primary is open.
        assert_eq!(
            cb.select_next(&["primary", "backup", "local-cli"], t0),
            Some("backup")
        );

        // After cooldown, primary is half-open and eligible again.
        let t1 = t0 + Duration::from_secs(10);
        assert_eq!(cb.state("primary", t1), CircuitState::HalfOpen);
        assert!(cb.allow("primary", t1));
        assert_eq!(cb.select_next(&["primary", "backup"], t1), Some("primary"));

        // Success closes it.
        cb.record_success("primary");
        assert_eq!(cb.state("primary", t1), CircuitState::Closed);
    }

    #[test]
    fn ttft_stall_trips_circuit_while_4xx_client_error_does_not() {
        let cb = CircuitBreaker::new(2, Duration::from_secs(5));
        let t0 = Instant::now();

        assert_eq!(cb.record_status("p1", 400, t0), CircuitState::Closed);
        assert!(!cb.record_ttft_stall("p1", Duration::from_secs(1), Duration::from_secs(5), t0));
        assert!(cb.record_ttft_stall("p1", Duration::from_secs(5), Duration::from_secs(5), t0));
        assert_eq!(cb.state("p1", t0), CircuitState::Closed);
        assert!(cb.record_ttft_stall("p1", Duration::from_secs(6), Duration::from_secs(5), t0));
        assert_eq!(cb.state("p1", t0), CircuitState::Open);
    }
}
