use saydo_core::CoreError;
use saydo_gemini::ProviderError;
use saydo_sentinel::SentinelError;
use saydo_tools::ToolError;
use thiserror::Error;

/// Errors emitted by `saydo-orchestrator`.
#[derive(Debug, Error)]
pub enum OrchestratorError {
    /// Core domain, budget, or ledger integrity failure.
    #[error(transparent)]
    Core(#[from] CoreError),

    /// Sentinel security failure.
    #[error(transparent)]
    Sentinel(#[from] SentinelError),

    /// Model adapter failure.
    #[error(transparent)]
    Provider(#[from] ProviderError),

    /// Tool dispatch failure.
    #[error(transparent)]
    Tool(#[from] ToolError),

    /// Invalid cron expression for Heartbeat scheduler.
    #[error("invalid cron expression `{expr}`: {reason}")]
    InvalidCron {
        /// Raw 5-field cron string.
        expr: String,
        /// Explanation of syntax failure.
        reason: String,
    },

    /// Subagent task join error.
    #[error("worker join failed: {0}")]
    WorkerJoin(String),
}

/// Scope of a provider/model failure for circuit-breaker failover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailoverScope {
    /// Account-wide failure (billing, quota, rate limit, auth): holds across ALL agents on that provider.
    Account,
    /// Turn-local failure (timeout, transient 5xx, empty answer): holds for THIS agent only.
    Turn,
}

/// Classifies an upstream error message as account-wide vs. turn-local failover scope.
#[must_use]
pub fn classify_failover_error(message: &str) -> FailoverScope {
    let low = message.to_ascii_lowercase();
    const ACCOUNT_MARKERS: &[&str] = &[
        "billing",
        "quota",
        "quota_exhausted",
        "rate_limit",
        "rate limit",
        "too many requests",
        "429",
        "401",
        "402",
        "403",
        "authentication",
        "unauthorized",
        "payment required",
        "insufficient",
        "credit",
        "invalid api key",
        "api key",
    ];
    if ACCOUNT_MARKERS.iter().any(|m| low.contains(m)) {
        FailoverScope::Account
    } else {
        FailoverScope::Turn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_account_vs_turn_failover_errors() {
        assert_eq!(
            classify_failover_error("HTTP 429 rate_limit exceeded"),
            FailoverScope::Account
        );
        assert_eq!(
            classify_failover_error("HTTP 402 Payment Required: insufficient credits"),
            FailoverScope::Account
        );
        assert_eq!(
            classify_failover_error("401 unauthorized: invalid api key"),
            FailoverScope::Account
        );
        assert_eq!(
            classify_failover_error("request timed out after 60s"),
            FailoverScope::Turn
        );
        assert_eq!(
            classify_failover_error("503 provider_unavailable"),
            FailoverScope::Turn
        );
        assert_eq!(
            classify_failover_error("empty_answer from model"),
            FailoverScope::Turn
        );
    }
}
