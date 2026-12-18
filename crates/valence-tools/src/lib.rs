#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

//! Unified action-dispatch tool suite (`fs`, `shell`, `memory`, `skill`, optional `mcp`)
//! with Two-Stage Tool Retrieval and mandatory `Sentinel` enforcement.

pub mod error;
pub mod fs_tool;
pub mod mcp_tool;
pub mod memory_tool;
pub mod registry;
pub mod shell_tool;
pub mod skill_tool;
pub mod templates;

pub use error::ToolError;
pub use fs_tool::FsTool;
pub use mcp_tool::{
    CODE_GRAPH_SERVER, McpServerConfig, McpTool, SCREEN_AGENT_SERVER, close_mcp_sessions,
    codebase_memory_preset, freefall_preset, index_code_graph,
};
pub use memory_tool::{DreamReport, EpisodeRecord, MemoryTool};
pub use registry::{Tool, ToolFuture, ToolOutput, ToolRegistry};
pub use shell_tool::ShellTool;
pub use skill_tool::{SkillCapsule, SkillTool};
pub use templates::{SKILL_TEMPLATES, skill_template};
