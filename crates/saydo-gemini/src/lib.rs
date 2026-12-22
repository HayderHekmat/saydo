#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

//! Gemini 4 adapter seam, Cache-Physics `PrefixCompiler`, and deterministic mock harness.

pub mod adapter;
pub mod anthropic;
pub mod byoa;
pub mod catalog;
pub mod chatgpt;
pub mod decision;
pub mod error;
pub mod openai;
pub mod prefix;
pub mod stream;
pub mod types;

pub use adapter::{Gemini4Adapter, MockScriptedAdapter, ModelAdapter, ModelAdapterFuture};
pub use anthropic::AnthropicAdapter;
pub use byoa::{
    ByoaCliAdapter, ByoaConfig, ByoaPreset, CliModel, DetectedCli, agy_model_id,
    detect_available_clis, list_agy_models, list_claude_models, list_codex_models,
    prewarm_agy_worker, resolve_binary,
};
pub use catalog::{
    CatalogError, ConnectRequest, ConnectedProvider, EndpointLocality, EndpointTestResult,
    FieldUpdate, ListedModel, ProbeOutcome, ProviderCatalog, endpoint_locality, is_local_endpoint,
};
pub use chatgpt::ChatGptAdapter;
pub use decision::{DesktopRouteDecision, GeminiDecisionClient};
pub use error::ProviderError;
pub use openai::OpenAiCompatAdapter;
pub use prefix::{CacheAdvisory, CompiledPrompt, PrefixCompiler, PrefixFrame, VolatileSuffix};
pub use stream::{DraftSink, DraftWriter, StatusSink, StatusWriter, with_draft_sink, with_status_sink};
pub use types::{
    GeminiApiMode, ImageAttachment, Message, ModelRequest, ModelResponse, Role, SystemSteering,
    ThinkingLevel, ToolCall, ToolDescriptor, ToolResult, ToolSchema,
};
