#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

//! Tri-Element escalating orchestrator, shared-prefix subagent forking,
//! zero-idle cron heartbeat scheduler, and Antigravity sidecar exporter.

pub mod engine;
pub mod error;
pub mod heartbeat;
pub mod router;

pub use engine::{
    ADVISOR_TOOL, AdvisorMode, ConsentAnswer, ConsentRequest, ConsentSink, ForkReport,
    LiveProgressEvent, Orchestrator, OrchestratorConfig, ProgressSink, ReviewOutcome,
    STOPPED_ANSWER, StopSignal, TaskOutcome, TaskStatus,
};
pub use error::{FailoverScope, OrchestratorError, classify_failover_error};
pub use heartbeat::{
    AgentPermissionsBlueprint, AntigravitySidecarBlueprint, CronExpr, HeartbeatReport,
    HeartbeatScheduler, HeartbeatTask, build_antigravity_sidecar,
};
pub use router::{TierTransition, TriElementRouter};
