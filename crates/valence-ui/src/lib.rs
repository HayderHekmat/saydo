#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

//! Built-in local Web UI control plane for Valence:
//! Cell management, multi-agent chats (`#crew` + named agents), live SVG topology &
//! cache-physics visualization, Sentinel firewall configuration, Memory/Skills, and Ledger.

pub mod agent_tool;
pub mod error;
pub mod server;
pub mod state;
pub mod viz;

pub use agent_tool::AgentsTool;
pub use error::UiError;
pub use server::{Access, build_router, build_router_with, serve};
pub use state::{
    AgentKind, AgentProfile, AnyAdapter, AppState, CellConfig, ChatMessage, ExecutionBackend,
    RunHistoryEntry, SecretPublicInfo, cell_tools, chat_memory, compute_prefix_frame,
    ensure_cell_initialized, load_agents, load_cell_config,
};
pub use viz::{
    ActorLane, CachePoint, GraphEdge, GraphNode, SwimlaneEvent, TierMetrics, VisualizationSnapshot,
};
