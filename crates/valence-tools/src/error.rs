use thiserror::Error;
use valence_sentinel::SentinelError;

/// Errors returned by Valence tools and `ToolRegistry`.
#[derive(Debug, Error)]
pub enum ToolError {
    /// Requested tool does not exist in `ToolRegistry`.
    #[error("unknown tool `{0}`")]
    UnknownTool(String),

    /// Missing or invalid arguments for the requested action.
    #[error("invalid arguments for `{tool}`: {reason}")]
    InvalidArgs {
        /// Tool name.
        tool: String,
        /// Explanation of argument error.
        reason: String,
    },

    /// Security boundary blocked the tool action.
    #[error(transparent)]
    Sentinel(#[from] SentinelError),

    /// Underlying I/O error.
    #[error("tool I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization error.
    #[error("tool JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Desktop input was cut between steps (Stop, hold limit) or never got the input lease.
    #[error("desktop input cut: {0}")]
    InputCut(String),

    /// Subprocess timed out.
    #[error("shell command timed out after {0}s")]
    Timeout(u64),
}
