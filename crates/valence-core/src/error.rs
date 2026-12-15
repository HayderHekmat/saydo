use thiserror::Error;

/// Errors emitted by `valence-core` primitives.
#[derive(Debug, Error)]
pub enum CoreError {
    /// Expenditure exceeded a configured dollar or token ceiling.
    #[error(
        "budget breaker tripped for {scope}: spent ${spent_usd:.6} (limit ${limit_usd:.6}), tokens {spent_tokens} (limit {limit_tokens})"
    )]
    BudgetExceeded {
        /// Scope that tripped (`total` or a specific actor identifier).
        scope: String,
        /// Observed USD spend.
        spent_usd: f64,
        /// Configured USD limit.
        limit_usd: f64,
        /// Observed total tokens.
        spent_tokens: u64,
        /// Configured total token limit.
        limit_tokens: u64,
    },

    /// Cryptographic hash chain verification failed.
    #[error("ledger integrity violation at seq {seq}: {reason}")]
    LedgerIntegrity {
        /// Sequence number where mismatch occurred.
        seq: u64,
        /// Detailed reason for the verification failure.
        reason: String,
    },

    /// I/O error reading or persisting ledger files.
    #[error("ledger I/O failure: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization or deserialization failure.
    #[error("serialization failure: {0}")]
    Json(#[from] serde_json::Error),
}
