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
