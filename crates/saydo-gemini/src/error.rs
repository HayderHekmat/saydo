use thiserror::Error;

/// Errors emitted by model providers and prompt compilation.
#[derive(Debug, Error)]
pub enum ProviderError {
    /// No connected model: no API key, local server or CLI to answer with.
    #[error(
        "no model connected: add a key in Settings > Models (or set GEMINI_API_KEY), or run with --simulate"
    )]
    MissingApiKey,

    /// The provider has no default model and none was chosen.
    #[error("choose a model for {0} in the model menu")]
    NoModel(String),

    /// Transport or HTTP client failure.
    #[error("provider HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    /// Upstream API returned a non-success HTTP status.
    #[error("model API error ({status}): {body}")]
    ApiStatus {
        /// HTTP status code.
        status: u16,
        /// Response body snippet.
        body: String,
    },

    /// Unexpected JSON payload shape in provider response.
    #[error("failed to decode the model response: {0}")]
    Decode(String),

    /// JSON serialization error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Scripted mock adapter ran out of queued responses.
    #[error("mock adapter exhausted scripted response queue")]
    MockQueueEmpty,

    /// External BYOA CLI subprocess failed or could not be launched.
    #[error("local CLI `{binary}` failed: {reason}")]
    CliFailed {
        /// Binary name or path.
        binary: String,
        /// Failure explanation or stderr output.
        reason: String,
    },

    /// External BYOA CLI subprocess exceeded its timeout.
    #[error("local CLI `{binary}` timed out after {timeout_secs}s")]
    CliTimeout {
        /// Binary name or path.
        binary: String,
        /// Timeout ceiling in seconds.
        timeout_secs: u64,
    },
}
