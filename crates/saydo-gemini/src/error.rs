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
    #[error("provider HTTP error: {}", format_http_error(.0))]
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

fn clean_url(err: &reqwest::Error) -> Option<String> {
    let mut url = err.url()?.clone();
    url.set_query(None);
    url.set_fragment(None);
    let _ = url.set_username("");
    let _ = url.set_password(None);
    Some(url.to_string())
}

fn deepest_source(err: &dyn std::error::Error) -> Option<String> {
    let mut cur = err.source();
    let mut deepest = None;
    while let Some(source) = cur {
        let msg = source.to_string();
        let trimmed = msg.trim();
        if !trimmed.is_empty() {
            deepest = Some(trimmed.to_owned());
        }
        cur = source.source();
    }
    deepest
}

fn format_http_error(err: &reqwest::Error) -> String {
    let url = clean_url(err);
    let cause = deepest_source(err);
    if err.is_timeout() {
        return match url {
            Some(url) => format!("request timed out waiting for {url}"),
            None => "request timed out".to_owned(),
        };
    }
    if err.is_connect() {
        return match (url, cause) {
            (Some(url), Some(cause)) => format!("could not connect to {url}: {cause}"),
            (Some(url), None) => format!("could not connect to {url}"),
            (None, Some(cause)) => format!("could not connect: {cause}"),
            (None, None) => "could not connect".to_owned(),
        };
    }
    if err.is_redirect() {
        return match url {
            Some(url) => format!("redirect blocked for {url}"),
            None => "redirect blocked".to_owned(),
        };
    }
    if err.is_body() || err.is_decode() {
        return match (url, cause) {
            (Some(url), Some(cause)) => format!("response stream interrupted from {url}: {cause}"),
            (Some(url), None) => format!("response stream interrupted from {url}"),
            (None, Some(cause)) => format!("response stream interrupted: {cause}"),
            (None, None) => "response stream interrupted".to_owned(),
        };
    }
    match (cause, url) {
        (Some(cause), Some(url)) => format!("{cause} ({url})"),
        (Some(cause), None) => cause,
        (None, _) => err.to_string(),
    }
}
