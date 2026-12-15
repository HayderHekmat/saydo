#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

//! Built-in local Web UI control plane for Valence:
//! Cell management, multi-agent chats (`#crew` + named agents), live SVG topology &
//! cache-physics visualization, Sentinel firewall configuration, Memory/Skills, and Ledger.

pub mod error;
pub mod server;
pub mod state;
pub mod viz;

pub use error::UiError;
pub use server::{build_router, serve};
pub use state::{
    AgentProfile, AppState, CellConfig, ChatMessage, RunHistoryEntry, SecretPublicInfo,
    ensure_cell_initialized,
};
pub use viz::{
    ActorLane, CachePoint, GraphEdge, GraphNode, SwimlaneEvent, TierMetrics, VisualizationSnapshot,
};
