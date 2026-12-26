use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use saydo_core::CoreError;
use saydo_gemini::ProviderError;
use saydo_orchestrator::OrchestratorError;
use saydo_sentinel::SentinelError;
use saydo_tools::ToolError;
use serde_json::json;
use thiserror::Error;

/// HTTP & state errors surfaced by `saydo-ui`.
#[derive(Debug, Error)]
pub enum UiError {
    /// Invalid client request parameter or payload.
    #[error("bad request: {0}")]
    BadRequest(String),

    /// Requested resource was not found.
    #[error("not found: {0}")]
    NotFound(String),

    /// Operation blocked by path or security checks.
    #[error("forbidden: {0}")]
    Forbidden(String),

    /// Precondition failed (e.g., file changed since its receipt hash).
    #[error("conflict: {0}")]
    Conflict(String),

    /// Underlying filesystem error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization/deserialization error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Core domain, budget, or ledger error.
    #[error(transparent)]
    Core(#[from] CoreError),

    /// Sentinel error.
    #[error(transparent)]
    Sentinel(#[from] SentinelError),

    /// Gemini provider error.
    #[error(transparent)]
    Provider(#[from] ProviderError),

    /// Orchestrator error.
    #[error(transparent)]
    Orchestrator(#[from] OrchestratorError),

    /// Tool error.
    #[error(transparent)]
    Tool(#[from] ToolError),
}

impl IntoResponse for UiError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::BadRequest(_) | Self::Orchestrator(OrchestratorError::InvalidCron { .. }) => {
                StatusCode::BAD_REQUEST
            }
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Forbidden(_)
            | Self::Sentinel(_)
            | Self::Orchestrator(OrchestratorError::Sentinel(_)) => StatusCode::FORBIDDEN,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::Provider(ProviderError::MissingApiKey)
            | Self::Orchestrator(OrchestratorError::Provider(ProviderError::MissingApiKey)) => {
                StatusCode::BAD_REQUEST
            }
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, Json(json!({ "error": self.to_string() }))).into_response()
    }
}
