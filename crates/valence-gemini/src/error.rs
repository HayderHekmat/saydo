use thiserror::Error;

/// Errors emitted by model providers and prompt compilation.
#[derive(Debug, Error)]
pub enum ProviderError {
    /// Missing API key when invoking live Gemini 4 endpoints.
    #[error("missing Gemini API key: set GEMINI_API_KEY or run with --simulate")]
    MissingApiKey,

    /// Transport or HTTP client failure.
    #[error("provider HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    /// Upstream API returned a non-success HTTP status.
    #[error("Gemini API error ({status}): {body}")]
    ApiStatus {
        /// HTTP status code.
        status: u16,
        /// Response body snippet.
        body: String,
    },

    /// Unexpected JSON payload shape in provider response.
    #[error("failed to decode Gemini response: {0}")]
    Decode(String),

    /// JSON serialization error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Scripted mock adapter ran out of queued responses.
    #[error("mock adapter exhausted scripted response queue")]
    MockQueueEmpty,

    /// External BYOA CLI subprocess failed or could not be launched.
    #[error("BYOA CLI `{binary}` failed: {reason}")]
    CliFailed {
        /// Binary name or path.
        binary: String,
        /// Failure explanation or stderr output.
        reason: String,
    },

    /// External BYOA CLI subprocess exceeded its timeout.
    #[error("BYOA CLI `{binary}` timed out after {timeout_secs}s")]
    CliTimeout {
        /// Binary name or path.
        binary: String,
        /// Timeout ceiling in seconds.
        timeout_secs: u64,
    },
}
