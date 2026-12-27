use crate::error::ToolError;
use crate::fs_tool::FsTool;
use crate::memory_tool::MemoryTool;
use crate::shell_tool::ShellTool;
use crate::skill_tool::SkillTool;
use saydo_gemini::{ImageAttachment, ToolCall, ToolDescriptor, ToolResult, ToolSchema};
use saydo_sentinel::{CommandVerifier, Sentinel, SignedToolCall};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

/// Boxed future alias for async tool execution.
pub type ToolFuture<'a> = Pin<Box<dyn Future<Output = Result<ToolOutput, ToolError>> + Send + 'a>>;

tokio::task_local! {
    static CURRENT_TOOL_ACTOR: String;
    static CONSENT_APPROVED: bool;
}

/// Runs `fut` with `actor` bound as the active tool actor (used by forked Team Room workers
/// sharing a single `ToolRegistry`).
pub async fn with_tool_actor<F: Future>(actor: impl Into<String>, fut: F) -> F::Output {
    CURRENT_TOOL_ACTOR.scope(actor.into(), fut).await
}

/// Returns the active forked worker's actor id when executing inside [`with_tool_actor`].
#[must_use]
pub fn current_tool_actor() -> Option<String> {
    CURRENT_TOOL_ACTOR.try_with(Clone::clone).ok()
}

/// Runs `fut` with one-time operator consent granted for the single tool call inside it.
pub async fn with_consent_approved<F: Future>(fut: F) -> F::Output {
    CONSENT_APPROVED.scope(true, fut).await
}

/// Returns `true` when executing a single tool call that the operator just approved.
#[must_use]
pub fn is_consent_approved() -> bool {
    CONSENT_APPROVED.try_with(|v| *v).unwrap_or(false)
}

/// Raw execution output returned by a tool implementation before `Sentinel` scrubbing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolOutput {
    /// Whether the tool completed cleanly (`false` for non-zero exit codes, etc.).
    pub ok: bool,
    /// Human- and model-readable output body.
    pub content: String,
    /// Facts about what the action did (file hashes, an exit code) for the ledger and the
    /// operator. The model never sees them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<serde_json::Value>,
    /// Optional captured image files returned to multimodal model adapters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageAttachment>,
}

impl ToolOutput {
    /// Convenience constructor for successful output.
    #[must_use]
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            ok: true,
            content: content.into(),
            receipt: None,
            images: Vec::new(),
        }
    }

    /// Convenience constructor for non-fatal failed output.
    #[must_use]
    pub fn err(content: impl Into<String>) -> Self {
        Self {
            ok: false,
            content: content.into(),
            receipt: None,
            images: Vec::new(),
        }
    }

    /// Attaches the receipt of the action.
    #[must_use]
    pub fn with_receipt(mut self, receipt: serde_json::Value) -> Self {
        self.receipt = Some(receipt);
        self
    }

    /// Attaches an image file for multimodal inspection.
    #[must_use]
    pub fn with_image(mut self, path: impl Into<PathBuf>, mime_type: impl Into<String>) -> Self {
        self.images.push(ImageAttachment {
            path: path.into(),
            mime_type: mime_type.into(),
        });
        self
    }
}

/// Unified action-dispatch tool trait.
pub trait Tool: Send + Sync {
    /// Compact Stage-1 descriptor kept inside the immutable `PrefixFrame`.
    fn descriptor(&self) -> ToolDescriptor;
    /// Full Stage-2 JSON Schema hydrated lazily on demand.
    fn schema(&self) -> ToolSchema;
    /// Executes an action under `Sentinel` capability mediation.
    fn execute<'a>(&'a self, args: serde_json::Value, sentinel: &'a Sentinel) -> ToolFuture<'a>;
}

/// Deep registry implementing Two-Stage Tool Retrieval and mandatory output scrubbing.
#[derive(Clone, Default)]
pub struct ToolRegistry {
    tools: BTreeMap<String, Arc<dyn Tool>>,
}

impl std::fmt::Debug for ToolRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolRegistry")
            .field("tools", &self.tools.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl ToolRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the standard four Saydo action-dispatch tools (`fs`, `shell`, `memory`, `skill`).
    #[must_use]
    pub fn with_standard_tools(workspace_root: &Path) -> Self {
        let mut reg = Self::new();
        reg.register(FsTool::new());
        reg.register(ShellTool::default());
        reg.register(MemoryTool::new(workspace_root));
        reg.register(SkillTool::new(workspace_root));
        reg
    }

    /// Registers a custom or built-in tool.
    pub fn register<T: Tool + 'static>(&mut self, tool: T) {
        let name = tool.descriptor().name;
        self.tools.insert(name, Arc::new(tool));
    }

    /// Stage 1: returns compact descriptors sorted deterministically for `PrefixFrame`.
    #[must_use]
    pub fn compact_catalog(&self) -> Vec<ToolDescriptor> {
        self.tools.values().map(|t| t.descriptor()).collect()
    }

    /// Stage 2: lazily hydrates full schemas only for the named active tools.
    #[must_use]
    pub fn hydrate_schemas(&self, names: &[String]) -> Vec<ToolSchema> {
        names
            .iter()
            .filter_map(|name| self.tools.get(name).map(|t| t.schema()))
            .collect()
    }

    /// Hydrates all registered schemas (for smaller toolsets or final execution turns).
    #[must_use]
    pub fn all_schemas(&self) -> Vec<ToolSchema> {
        self.tools.values().map(|t| t.schema()).collect()
    }

    /// Dispatches a `ToolCall`, enforces `Sentinel`, and scrubs every byte of output.
    pub async fn dispatch(
        &self,
        call: &ToolCall,
        sentinel: &Sentinel,
    ) -> Result<ToolResult, ToolError> {
        Ok(self.dispatch_with_receipt(call, sentinel).await?.0)
    }

    /// Like `dispatch`, and also returns the tool's receipt (scrubbed like the output).
    pub async fn dispatch_with_receipt(
        &self,
        call: &ToolCall,
        sentinel: &Sentinel,
    ) -> Result<(ToolResult, Option<serde_json::Value>), ToolError> {
        let tool = self
            .tools
            .get(&call.name)
            .ok_or_else(|| ToolError::UnknownTool(call.name.clone()))?;

        let out = tool.execute(call.arguments.clone(), sentinel).await?;
        let receipt = out.receipt.map(|mut receipt| {
            scrub_strings(&mut receipt, sentinel);
            receipt
        });
        let result = ToolResult {
            call_id: call.id.clone(),
            name: call.name.clone(),
            ok: out.ok,
            output: sentinel.scrub_observation(&out.content),
            images: out.images,
        };
        Ok((result, receipt))
    }

    /// Dispatches a `ToolCall` only after verifying its `SignedToolCall` capability
    /// directly over `args_canonical` in strict monotonic order via `CommandVerifier`.
    pub async fn dispatch_signed(
        &self,
        call: &ToolCall,
        args_canonical: &str,
        capability: &SignedToolCall,
        verifier: &mut CommandVerifier,
        sentinel: &Sentinel,
    ) -> Result<(ToolResult, Option<serde_json::Value>), ToolError> {
        verifier.verify_and_consume(capability, &call.name, args_canonical)?;
        self.dispatch_with_receipt(call, sentinel).await
    }
}

/// Scrubs every string in a receipt the way tool output is scrubbed.
fn scrub_strings(value: &mut serde_json::Value, sentinel: &Sentinel) {
    match value {
        serde_json::Value::String(text) => *text = sentinel.scrub_observation(text),
        serde_json::Value::Array(items) => {
            items
                .iter_mut()
                .for_each(|item| scrub_strings(item, sentinel));
        }
        serde_json::Value::Object(fields) => {
            fields
                .values_mut()
                .for_each(|field| scrub_strings(field, sentinel));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[tokio::test]
    async fn registry_supports_two_stage_retrieval_and_scrubs_outputs() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.register_secret("token", "secret-xyz", vec![], vec![]);

        let reg = ToolRegistry::with_standard_tools(dir.path());
        let catalog = reg.compact_catalog();
        assert_eq!(catalog.len(), 4);

        let hydrated = reg.hydrate_schemas(&["fs".to_owned()]);
        assert_eq!(hydrated.len(), 1);
        assert_eq!(hydrated[0].name, "fs");

        std::fs::write(dir.path().join("leak.txt"), "value=secret-xyz").unwrap();
        let res = reg
            .dispatch(
                &ToolCall {
                    id: "c1".to_owned(),
                    name: "fs".to_owned(),
                    arguments: json!({"action": "read", "path": "leak.txt"}),
                },
                &sentinel,
            )
            .await
            .unwrap();
        assert!(res.ok);
        assert!(!res.output.contains("secret-xyz"));
        assert!(res.output.contains("[REDACTED:token]"));
    }
}
