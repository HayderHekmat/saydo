use serde::{Deserialize, Serialize};
pub use valence_core::ThinkingLevel;
use valence_core::{ElementTier, ModelChoice, TokenUsage};

/// Gemini 4 HTTP API mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum GeminiApiMode {
    /// Modern stateful/agentic Interactions endpoint (`POST /v1beta/interactions`).
    #[default]
    Interactions,
    /// Legacy/stateless `generateContent` endpoint (`POST /v1beta/models/{model}:generateContent`).
    GenerateContent,
}

/// Conversation message role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Model,
    Tool,
}

/// Stage-1 compact tool index placed inside the immutable `PrefixFrame` (keeps prefixes slim).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ToolDescriptor {
    /// Tool name (e.g., `"fs"`, `"shell"`, `"memory"`, `"skill"`).
    pub name: String,
    /// One-line summary of capability.
    pub summary: String,
    /// Supported `action` verbs under unified action-dispatch.
    pub actions: Vec<String>,
}

/// Stage-2 full JSON Schema hydrated on demand for active tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSchema {
    /// Tool name matching `ToolDescriptor::name`.
    pub name: String,
    /// Detailed usage description.
    pub description: String,
    /// Full JSON Schema object for tool parameters.
    pub parameters: serde_json::Value,
}

/// Tool invocation requested by the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    /// Unique call ID for matching results.
    pub id: String,
    /// Target tool name.
    pub name: String,
    /// Structured JSON arguments.
    pub arguments: serde_json::Value,
}

/// Local image file attached to a tool result (e.g., captured desktop screenshot PNG).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageAttachment {
    /// Host path to the image file inside the Cell's `.valence/screenshots/` directory.
    pub path: std::path::PathBuf,
    /// MIME type (e.g., `"image/png"`).
    pub mime_type: String,
}

/// Scrubbed result returned from executing a `ToolCall`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResult {
    /// Matching `ToolCall::id`.
    pub call_id: String,
    /// Tool name executed.
    pub name: String,
    /// Whether execution succeeded.
    pub ok: bool,
    /// Scrubbed output text (never contains raw secrets).
    pub output: String,
    /// Optional images captured by the tool (e.g., desktop screenshots) for multimodal inspection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageAttachment>,
}

/// Single message inside a compiled prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Message role.
    pub role: Role,
    /// Text body of the turn.
    pub text: String,
    /// Optional tool calls emitted by a model turn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// Optional tool results supplied on a tool turn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_results: Vec<ToolResult>,
}

impl Message {
    /// Convenience constructor for a plain text message.
    #[must_use]
    pub fn text(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            text: text.into(),
            tool_calls: Vec::new(),
            tool_results: Vec::new(),
        }
    }
}

/// Append-only mid-run policy or escalation directive injected *after* history so the static prefix cache stays intact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemSteering {
    /// Why steering was added (e.g., `"tier_escalation"`, `"budget_warning"`).
    pub reason: String,
    /// Imperative guidance appended into the conversation tail.
    pub directive: String,
}

/// Normalized request passed across the `ModelAdapter` seam.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelRequest {
    /// Target Gemini 4 Element Tier (`Hydrogen`, `Carbon`, or `Neon`).
    pub tier: ElementTier,
    /// Reasoning effort level.
    pub thinking_level: ThinkingLevel,
    /// Immutable system prompt from the compiled `PrefixFrame`.
    pub system_prefix: String,
    /// Deterministic SHA-256 fingerprint of `PrefixFrame`.
    pub prefix_fingerprint: String,
    /// Ordered messages (turns + append-only steering + volatile tail).
    pub messages: Vec<Message>,
    /// Stage-2 hydrated tool schemas exposed on this turn.
    pub hydrated_tools: Vec<ToolSchema>,
    /// The model must answer in text on this turn. The schemas are still sent, so the request
    /// starts with the same bytes as every other turn of the task.
    #[serde(default)]
    pub tools_disabled: bool,
    /// What the agent pinned. `thinking_level` already holds a pinned effort; adapters read
    /// `provider` and `model` here, and whether the effort was pinned at all.
    #[serde(default)]
    pub choice: ModelChoice,
}

impl ModelRequest {
    /// The pinned model id, else the tier's Gemini 4 model id.
    #[must_use]
    pub fn model_id(&self) -> &str {
        self.choice
            .model
            .as_deref()
            .unwrap_or_else(|| self.tier.model_id())
    }
}

/// Normalized response returned from a `ModelAdapter`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelResponse {
    /// Assistant textual response (may be empty if emitting tool calls).
    pub text: String,
    /// Tool invocations requested for this turn.
    pub tool_calls: Vec<ToolCall>,
    /// Token accounting including `cached_input_tokens`.
    pub usage: TokenUsage,
    /// Model identifier reported by the provider.
    pub model_id: String,
}
