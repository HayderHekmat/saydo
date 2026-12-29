use crate::state::{AppState, load_cell_config};
use axum::extract::FromRef;
use saydo_core::{EventKind, EventLedger};
use std::path::{Path, PathBuf};

/// Thin per-Cell runtime seam passed to extracted HTTP route modules so handlers
/// depend on a narrow interface instead of `AppState` internals.
#[derive(Debug, Clone)]
pub(super) struct CellRuntime {
    state: AppState,
}

impl CellRuntime {
    /// Wraps `state` behind the narrow route-module runtime interface.
    #[must_use]
    pub(super) fn new(state: AppState) -> Self {
        Self { state }
    }

    /// Reads the current active Cell directory.
    pub(super) async fn active_cell(&self) -> PathBuf {
        self.state.active_cell().await
    }

    /// Path to the operator's persistent template library (`library.json`).
    #[must_use]
    pub(super) fn library_path(&self) -> &Path {
        self.state.library_path()
    }

    /// Reads raw in-memory secret values for host-side scrubbing before writing portable files.
    pub(super) async fn raw_secret_values(&self) -> Vec<String> {
        self.state.raw_secret_values().await
    }

    /// Broadcasts that a Cell's plugins changed so connected UI clients refresh.
    pub(super) fn notify_plugins_updated(&self, cell: &Path, id: &str) {
        self.state.live().plugins_updated(cell, id);
    }

    /// Broadcasts that a Cell's agents, teams, or config changed.
    pub(super) fn notify_state_updated(&self, cell: &Path) {
        self.state.live().state_updated(cell);
    }

    /// Returns the clamped skill-scanner block threshold configured for `cell`.
    #[must_use]
    pub(super) fn skill_block_threshold(&self, cell: &Path) -> u8 {
        load_cell_config(cell)
            .map(|c| c.skill_block_threshold.clamp(1, 100))
            .unwrap_or(saydo_sentinel::DEFAULT_SKILL_BLOCK_THRESHOLD)
    }

    /// Builds a `LearningPipeline` for `cell` (isolating the HMAC key during tests).
    #[must_use]
    pub(super) fn learning_pipeline(&self, cell: &Path) -> saydo_tools::LearningPipeline {
        self.state.learning_pipeline(cell)
    }

    /// Best-effort append of an audit event to `<cell>/.saydo/ledger.jsonl`.
    pub(super) fn append_ledger_event(
        &self,
        cell: &Path,
        actor: &str,
        kind: EventKind,
        payload: serde_json::Value,
    ) {
        if let Ok(mut ledger) = EventLedger::open(cell.join(".saydo").join("ledger.jsonl")) {
            let _ = ledger.append(actor, ledger.last_seq(), kind, payload);
        }
    }
}

impl FromRef<AppState> for CellRuntime {
    fn from_ref(state: &AppState) -> Self {
        Self::new(state.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::save_cell_config;
    use tempfile::tempdir;

    #[tokio::test]
    async fn cell_runtime_exposes_isolated_library_clamped_threshold_and_ledger() {
        let dir = tempdir().unwrap();
        let state = AppState::initialize(dir.path()).unwrap();
        let rt = CellRuntime::new(state);

        let cell = rt.active_cell().await;
        assert_eq!(rt.library_path(), cell.join(".saydo").join("library.json"));

        let mut cfg = load_cell_config(&cell).unwrap();
        cfg.skill_block_threshold = 0;
        save_cell_config(&cell, &cfg).unwrap();
        assert_eq!(rt.skill_block_threshold(&cell), 1);

        rt.append_ledger_event(
            &cell,
            "runtime-test",
            EventKind::ToolAuthorized,
            serde_json::json!({ "action": "smoke" }),
        );
        let ledger = EventLedger::open(cell.join(".saydo").join("ledger.jsonl")).unwrap();
        assert!(ledger.entries().iter().any(|e| e.actor == "runtime-test"));
    }
}
