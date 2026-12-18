#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

//! Gemini 4 adapter seam, Cache-Physics `PrefixCompiler`, and deterministic mock harness.

pub mod adapter;
pub mod byoa;
pub mod decision;
pub mod error;
pub mod prefix;
pub mod types;

pub use adapter::{Gemini4Adapter, MockScriptedAdapter, ModelAdapter, ModelAdapterFuture};
pub use byoa::{
    ByoaCliAdapter, ByoaConfig, ByoaPreset, DetectedCli, agy_model_id, detect_available_clis,
    prewarm_agy_worker, resolve_binary,
};
pub use decision::{DesktopRouteDecision, GeminiDecisionClient};
pub use error::ProviderError;
pub use prefix::{CacheAdvisory, CompiledPrompt, PrefixCompiler, PrefixFrame, VolatileSuffix};
pub use types::{
    GeminiApiMode, ImageAttachment, Message, ModelRequest, ModelResponse, Role, SystemSteering,
    ThinkingLevel, ToolCall, ToolDescriptor, ToolResult, ToolSchema,
};
