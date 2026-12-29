#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

//! Unified action-dispatch tool suite (`fs`, `shell`, `memory`, `skill`, optional `mcp`)
//! with Two-Stage Tool Retrieval and mandatory `Sentinel` enforcement.

pub mod canary;
pub mod computer_tool;
pub mod cursor_overlay;
pub mod error;
pub mod fast_command;
pub mod fs_tool;
pub mod learning_pipeline;
pub mod mcp_server;
pub mod mcp_tool;
pub mod memory_tool;
pub mod registry;
pub mod shell_tool;
pub mod skill_tool;
pub mod spill;
pub mod templates;
pub(crate) mod ui_tree;
pub mod vcs_tool;
pub mod webhook_tool;

pub use canary::{CanaryProbeResult, DenialCanaryReport, run_denial_canary};
pub use computer_tool::{
    CapturedImage, ComputerBackend, ComputerLifecycle, ComputerTool, ContainerResolution,
    ControlHolder,
    DesktopSnapshotMeta, computer_control_holder, release_computer_control, take_computer_control,
    with_input_stop,
};
pub use cursor_overlay::{
    CursorOverlayEvent, CursorOverlayMode, shutdown_cursor_overlay, update_cursor_overlay,
};
pub use error::ToolError;
pub use fast_command::{
    FastDesktopAction, map_decision_intent, match_fast_command, needs_speculative_screenshot,
    needs_window_context,
};
pub use fs_tool::{FsTool, sha256_hex};
pub use learning_pipeline::{
    DraftVerification, LearningPipeline, PromotionOutcome, PromotionVerdict, ReplayEvaluation,
};
pub use mcp_server::{
    McpAuditPhase, McpClientSnippet, McpToolAudit, SnippetShell, client_setup_snippets,
    client_setup_snippets_for_shell, handle_jsonrpc_line, serve_stdio, serve_stdio_with_gate,
};
pub use mcp_tool::{
    CODE_GRAPH_SERVER, McpServerConfig, McpTool, McpToolInfo, close_mcp_sessions,
    codebase_memory_preset, index_code_graph, probe_mcp_tools,
};
pub use memory_tool::{CandidateSpec, DreamReport, EpisodeRecord, MemoryTool};
pub use registry::{
    Tool, ToolFuture, ToolOutput, ToolRegistry, current_tool_actor, is_consent_approved,
    with_consent_approved, with_tool_actor,
};
pub use shell_tool::{ShellOutputSink, ShellStreamEvent, ShellTool};
pub use skill_tool::{SkillCapsule, SkillTool};
pub use spill::{
    DEFAULT_SPILL_BATCH_CHARS, DUMPS_SUBDIR, SPILLED_OUTPUT_PREFIX, SpillSummary,
    infer_json_schema, spill_tool_output,
};
pub use templates::{SKILL_TEMPLATES, skill_template};
pub use ui_tree::warm_ui_controls_helper;
pub use vcs_tool::{VcsDetails, VcsSummary, VcsTool, vcs_details, vcs_summary};
pub use webhook_tool::{
    SIGNATURE_HEADER, STANDARD_WEBHOOK_MAX_SKEW_SECS, WebhookConfig, WebhookTool, hmac_sha256_hex,
    post_webhook, send_webhook_test, sign_standard_webhook, verify_hmac_sha256,
    verify_standard_webhook,
};
