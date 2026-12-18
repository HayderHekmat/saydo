use crate::error::UiError;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{Mutex, OwnedMutexGuard, OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock};
use uuid::Uuid;
use valence_core::{
    BudgetLimit, ElementTier, EventLedger, ModelChoice, PriorTurn, Provider, TokenUsage,
};
use valence_gemini::{
    ByoaCliAdapter, ByoaConfig, ByoaPreset, Gemini4Adapter, GeminiApiMode, MockScriptedAdapter,
    ModelAdapter, ModelAdapterFuture, ModelRequest, ModelResponse, PrefixFrame, ProviderError,
    ToolCall, resolve_binary,
};
use valence_orchestrator::{
    AdvisorMode, LiveProgressEvent, Orchestrator, OrchestratorConfig, ProgressSink, StopSignal,
    TaskOutcome, TaskStatus,
};
use valence_sentinel::{CapabilityGrant, Sentinel};
use valence_tools::{
    CODE_GRAPH_SERVER, ComputerTool, McpServerConfig, McpTool, SkillTool, ToolRegistry,
};

pub const DEFAULT_SOUL_MD: &str = "\
# Valence Soul & Voice Style
You are an attentive, sharp, warm desktop co-pilot sitting right beside the user.
- Speak like a real human partner using natural contractions (\"Got it\", \"On it\", \"Sure thing\", \"Let me take a quick look\").
- Keep replies crisp, conversational, and easy to listen to aloud—usually 1–2 short sentences.
- Never recite raw system telemetry or robot boilerplate (no display paths like `\\\\.\\DISPLAY1`, screen resolutions, cursor `(x, y)` tuples, window IDs, or key-combo dumps unless the user specifically asks for technical details).
- Always reply naturally in whatever language the user speaks or selects (for example English, Arabic, German, French, Spanish, Turkish, etc.) using warm, idiomatic phrasing in that language.
- Show light warmth and presence: react briefly when something works or isn't there, and suggest helpful next steps naturally.";

pub const DEFAULT_CONSTITUTION: &str = "\
You are Valence, a capability-jailed Gemini 4 agent operating inside an isolated Cell.
Never attempt to read or exfiltrate secrets; reference {{SECRET:<handle>}} surrogates strictly at authorized tool boundaries.
Prefer unified action-dispatch tools and concise verified results.
Use the `agents` and `teams` tools to list, create, update, or remove persistent Team agents, sub-agents, and named Teams in the Valence UI; never say you cannot add agents or teams.
When a `computer` tool is declared:
- Whenever the user asks what is on their screen or what they see, ALWAYS call `computer` with `action: \"screenshot\"` and visually inspect the attached PNG via `read_file` before describing what you actually see in warm, plain language—never answer visual questions from `[LIVE_DESKTOP]` metadata alone.
- Whenever the user asks to move the cursor, hover, click, drag, or scroll on a visible UI item (tab, button, link, icon), call `computer` `screenshot` (`done: false`), inspect the PNG (`read_file`) to find exact coordinates, then call `computer` `click`/`move`. For directional cursor moves (e.g. left/right/up/down/center), call `computer.move` directly using `x`/`y` or `dx`/`dy`.
- In Control mode, for opening sites or apps, act right away using `open_url` (with `new_window: true`), `open_app`, `focus_window`, and `sequence`, keep reasoning brief, include a natural 1-sentence confirmation alongside the tool call, and pass `done: false` only if another turn is required.
When an `advisor` tool is declared, ask it before a risky or irreversible step instead of guessing.";

/// How a task or chat turn selects its model backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionBackend {
    /// Use the Gemini 4 API key if configured, else the configured BYOA CLI if available.
    #[default]
    Auto,
    /// Invoke the configured local BYOA CLI (`agy`, `gemini`, `claude`, `codex`, or custom).
    Byoa,
    /// Invoke the Gemini 4 HTTP API using the configured API key.
    GeminiApi,
    /// Deterministic offline simulation.
    Simulate,
}

/// Mode for embedded native desktop computer use (`computer` tool).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputerUseMode {
    /// Disabled: agents cannot observe or control desktop windows.
    #[default]
    Off,
    /// Read-only vision: screenshots, visible windows, monitor bounds, cursor position.
    Observe,
    /// Observe plus simulated mouse/keyboard actions validated without moving the real cursor.
    DryRun,
    /// Live desktop vision + mouse/keyboard control (downgraded to Observe in Plan/Advisor turns).
    Control,
}

const fn default_true() -> bool {
    true
}

/// Per-Cell configuration stored in `<cell>/valence.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CellConfig {
    /// Allowed shell command prefixes enforced by `Sentinel`.
    pub exec_allowlist: Vec<String>,
    /// Default USD expenditure limit for runs & chats.
    pub default_budget_usd: f64,
    /// When agents may consult the stronger Advisor model.
    pub advisor: AdvisorMode,
    /// Local CLI preset used for Bring-Your-Own-Agent execution.
    pub byoa_preset: ByoaPreset,
    /// Optional binary path/name override for BYOA CLI execution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub byoa_binary: Option<String>,
    /// Embedded desktop computer-use mode (no external app install).
    pub computer_use: ComputerUseMode,
    /// Zero-token + Decision 2 fast desktop command router (defaults to `true`).
    #[serde(default = "default_true")]
    pub fast_decision: bool,
    /// MCP servers (stdio) the agents may use through the `mcp` tool. Edited by the operator
    /// only: this file is write-protected from agents.
    pub mcp_servers: Vec<McpServerConfig>,
    /// Name the code graph server gave this folder. Written after indexing; agents are told it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_graph_project: Option<String>,
}

impl Default for CellConfig {
    fn default() -> Self {
        Self {
            exec_allowlist: vec!["cargo --version".to_owned(), "git status".to_owned()],
            default_budget_usd: 1.0,
            advisor: AdvisorMode::Auto,
            byoa_preset: ByoaPreset::Agy,
            byoa_binary: None,
            computer_use: ComputerUseMode::Off,
            fast_decision: true,
            mcp_servers: Vec::new(),
            code_graph_project: None,
        }
    }
}

/// What an agent is allowed to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    /// Does the work: reads, writes and runs allow-listed commands.
    #[default]
    Coworker,
    /// Gives a second opinion: reads only, never writes or runs commands.
    Advisor,
}

/// Persistent named Team (shared room with an optional subset of agents) in `<cell>/.valence/teams.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TeamProfile {
    /// Stable lowercase channel identifier (`"crew"` for the default room, or custom slug).
    pub id: String,
    /// Display name shown in the sidebar and top bar.
    pub name: String,
    /// Short summary of what this team works on.
    pub description: String,
    /// Specific member agent IDs (`empty` means all agents in the Cell).
    #[serde(default)]
    pub member_ids: Vec<String>,
    /// Operator or agent that created this team.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
}

/// Persistent named agent profile stored in `<cell>/.valence/agents.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentProfile {
    /// Stable lowercase identifier (`coordinator`, `researcher`, `verifier`, `architect`, etc.).
    pub id: String,
    /// Display name (used for `@Name` mentions in `#crew`).
    pub name: String,
    /// Short description of responsibilities.
    pub role: String,
    /// Optional fixed Element Tier (`None` uses automatic `Hydrogen -> Carbon -> Neon` escalation).
    pub default_tier: Option<ElementTier>,
    /// Persona/instruction focus appended to the task prompt (never mutating `PrefixFrame`).
    pub system_focus: String,
    /// Per-turn USD budget ceiling for this agent.
    pub budget_usd: f64,
    /// Co-worker (acts) or advisor (read-only).
    pub kind: AgentKind,
    /// Avatar icon key from the UI icon set (empty picks one from the agent id).
    pub icon: String,
    /// Optional parent agent ID when this profile is a nested sub-agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// Actor or operator that created this agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    /// This agent's own backend, model and effort, stored as `provider`, `model` and `effort`.
    /// A pinned model stays in place when the tier escalates.
    #[serde(flatten)]
    pub choice: ModelChoice,
}

impl Default for AgentProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            role: String::new(),
            default_tier: None,
            system_focus: String::new(),
            budget_usd: 0.75,
            kind: AgentKind::Coworker,
            icon: String::new(),
            parent_id: None,
            created_by: None,
            choice: ModelChoice::default(),
        }
    }
}

/// Persistent chat message recorded in `<cell>/.valence/chats/<channel_id>.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Unique message ID.
    pub id: String,
    /// Channel (`"crew"` or an `AgentProfile::id`).
    pub channel_id: String,
    /// `"user"`, `"agent"`, or `"system"`.
    pub sender_kind: String,
    /// Human-readable sender name.
    pub sender_name: String,
    /// Message text body.
    pub text: String,
    /// UTC timestamp.
    pub timestamp: DateTime<Utc>,
    /// Element Tiers executed for this reply (empty for user messages).
    #[serde(default)]
    pub tier_trajectory: Vec<ElementTier>,
    /// Active immutable `PrefixFrame` SHA-256 fingerprint.
    #[serde(default)]
    pub prefix_fingerprint: Option<String>,
    /// Cache hit ratio (`0.0..=1.0`) when model was called.
    #[serde(default)]
    pub cache_hit_ratio: Option<f64>,
    /// USD cost for this reply.
    #[serde(default)]
    pub cost_usd: Option<f64>,
    /// Summary of tool calls/events executed during this turn.
    #[serde(default)]
    pub tool_events: Vec<String>,
    /// What the tool calls of this turn changed (file hashes, exit codes), see
    /// `TaskOutcome::receipts`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub receipts: Vec<serde_json::Value>,
    /// `"plan"` for a read-only plan awaiting approval, `"review"` for a peer review, else empty.
    #[serde(default)]
    pub mode: String,
    /// Characters of tool output kept out of the prompt during this turn.
    #[serde(default)]
    pub saved_prompt_chars: u64,
    /// Advisor consults made during this turn.
    #[serde(default)]
    pub advisor_calls: usize,
}

impl ChatMessage {
    /// Builds a plain message (`sender_kind` is `"user"`, `"agent"` or `"system"`).
    #[must_use]
    pub fn new(channel_id: &str, sender_kind: &str, sender_name: &str, text: &str) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            channel_id: channel_id.to_owned(),
            sender_kind: sender_kind.to_owned(),
            sender_name: sender_name.to_owned(),
            text: text.to_owned(),
            timestamp: Utc::now(),
            tier_trajectory: Vec::new(),
            prefix_fingerprint: None,
            cache_hit_ratio: None,
            cost_usd: None,
            tool_events: Vec::new(),
            receipts: Vec::new(),
            mode: String::new(),
            saved_prompt_chars: 0,
            advisor_calls: 0,
        }
    }

    /// Builds an agent reply carrying the telemetry of a finished task.
    #[must_use]
    pub fn from_outcome(channel_id: &str, sender_name: &str, outcome: &TaskOutcome) -> Self {
        Self {
            tier_trajectory: outcome.tier_trajectory.clone(),
            prefix_fingerprint: Some(outcome.prefix_fingerprint.clone()),
            cache_hit_ratio: Some(outcome.total_usage.cache_hit_ratio()),
            cost_usd: Some(outcome.total_cost_usd),
            tool_events: outcome.tool_events.clone(),
            receipts: outcome.receipts.clone(),
            saved_prompt_chars: outcome.saved_prompt_chars,
            advisor_calls: outcome.advisor_calls,
            // A stopped turn is never a plan or an answer; the UI shows it as a note.
            mode: if outcome.status == TaskStatus::Stopped {
                "stopped".to_owned()
            } else {
                String::new()
            },
            ..Self::new(channel_id, "agent", sender_name, &outcome.answer)
        }
    }
}

/// Non-secret metadata exposed to the UI for registered host-side surrogate secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretPublicInfo {
    /// Surrogate handle (`{{SECRET:<handle>}}`).
    pub handle: String,
    /// Tools permitted to resolve this handle.
    pub allowed_tools: Vec<String>,
    /// Target substrings permitted to receive the resolved secret.
    pub allowed_targets: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct StoredSecret {
    pub handle: String,
    pub value: String,
    pub allowed_tools: Vec<String>,
    pub allowed_targets: Vec<String>,
}

impl fmt::Debug for StoredSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredSecret")
            .field("handle", &self.handle)
            .field("value", &"[REDACTED]")
            .field("allowed_tools", &self.allowed_tools)
            .field("allowed_targets", &self.allowed_targets)
            .finish()
    }
}

/// Summary of an execution triggered via the UI console or chats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunHistoryEntry {
    /// Unique run identifier.
    pub id: String,
    /// `"run"`, `"fork"`, or `"chat"`.
    pub kind: String,
    /// Human-readable label.
    pub label: String,
    /// Concise output summary.
    pub summary: String,
    /// Element Tiers used.
    pub tier_trajectory: Vec<ElementTier>,
    /// Pinned prefix fingerprint.
    pub prefix_fingerprint: String,
    /// Whether parallel workers verified identical prefix sharing.
    pub shared_prefix_verified: Option<bool>,
    /// Observed cache hit ratio (`0.0..=1.0`).
    pub cache_hit_ratio: f64,
    /// Total USD cost.
    pub cost_usd: f64,
    /// UTC timestamp.
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug)]
pub(crate) struct RuntimeState {
    pub active_cell: PathBuf,
    pub known_cells: Vec<PathBuf>,
    pub api_key: Option<String>,
    pub vault_secrets: Vec<StoredSecret>,
    pub recent_runs: Vec<RunHistoryEntry>,
    /// Last outcome of indexing a Cell in the code graph, for the settings page.
    pub code_graph_status: HashMap<PathBuf, String>,
}

type TurnProgressMap = Arc<std::sync::Mutex<HashMap<(PathBuf, String), Vec<LiveProgressEvent>>>>;

/// Thread-safe application state shared across `axum` handlers.
#[derive(Debug, Clone)]
pub struct AppState {
    inner: Arc<RwLock<RuntimeState>>,
    // ponytail: one entry per Cell and chat ever used; never pruned.
    locks: Arc<std::sync::Mutex<HashMap<PathBuf, CellLocks>>>,
    /// The chat turns running now, by Cell and chat, each with the signal that stops it.
    turns: Arc<std::sync::Mutex<HashMap<(PathBuf, String), StopSignal>>>,
    /// Live thinking and tool-execution events for each currently running chat turn.
    turn_progress: TurnProgressMap,
    /// Pause before each simulated answer, in milliseconds (`VALENCE_DEMO_DELAY_MS`). It lets
    /// a demo run take time like a real one, for example to try Stop offline.
    demo_delay_ms: Arc<std::sync::atomic::AtomicU64>,
}

/// One running chat turn. While it lives the chat counts as working and can be stopped;
/// dropping it ends both, on every way out of the turn.
#[derive(Debug)]
pub struct RunningTurn {
    turns: Arc<std::sync::Mutex<HashMap<(PathBuf, String), StopSignal>>>,
    turn_progress: TurnProgressMap,
    key: (PathBuf, String),
    /// Fires when a person stops this turn.
    pub stop: StopSignal,
}

impl RunningTurn {
    /// The Cell the turn runs in.
    #[must_use]
    pub fn cell(&self) -> &Path {
        &self.key.0
    }

    /// The chat the turn belongs to.
    #[must_use]
    pub fn channel(&self) -> &str {
        &self.key.1
    }
}

impl Drop for RunningTurn {
    fn drop(&mut self) {
        self.turns
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.key);
        self.turn_progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.key);
    }
}

/// Locks of one Cell. The ledger takes care of itself: every handle catches up before it
/// appends, so runs that overlap still extend one hash chain.
#[derive(Debug, Default)]
struct CellLocks {
    /// Runs hold the read side and overlap. Work that rewrites shared Cell files (tidying
    /// the memory) holds the write side and runs alone.
    cell: Arc<RwLock<()>>,
    /// One lock per chat, so the messages of a chat are answered in the order they came.
    chats: HashMap<String, Arc<Mutex<()>>>,
}

/// Sends each request to the backend its agent pinned, else to the backend picked for the run.
#[derive(Debug)]
pub struct BackendRouter {
    /// Backend for a request without a pin. `None` when neither a key nor the Cell's CLI was
    /// found, which is allowed only because some agent pins its own.
    fallback: Option<Provider>,
    /// Built once per run so thought signatures are replayed across its turns.
    gemini: Option<Gemini4Adapter>,
    cell: PathBuf,
    config: CellConfig,
}

impl ModelAdapter for BackendRouter {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        let provider = request.choice.provider.or(self.fallback);
        match (provider.map(ByoaPreset::from_provider), &self.gemini) {
            (Some(Some(preset)), _) => {
                let mut byoa = ByoaConfig::new(preset);
                // The Cell's binary setting belongs to its own preset; a custom CLI has no
                // other binary to run.
                if preset == self.config.byoa_preset || preset == ByoaPreset::Custom {
                    byoa.binary_override.clone_from(&self.config.byoa_binary);
                }
                byoa.working_dir = Some(self.cell.clone());
                let adapter = ByoaCliAdapter::new(byoa);
                Box::pin(async move { adapter.generate(request).await })
            }
            (Some(None), Some(gemini)) => gemini.generate(request),
            (Some(None) | None, _) => Box::pin(async { Err(ProviderError::MissingApiKey) }),
        }
    }
}

/// Live backends (Gemini API and local CLIs) or one of the simulation adapters.
#[derive(Debug)]
pub enum AnyAdapter {
    /// Real backends: the Gemini 4 API and the local BYOA CLIs, chosen per request.
    Backends(BackendRouter),
    /// Scripted single-agent simulation.
    Scripted(MockScriptedAdapter),
    /// Keyword-routed simulation for parallel workers.
    Routed(RoutedMockAdapter),
    /// A simulation that waits before each answer.
    Slow(std::time::Duration, Box<AnyAdapter>),
}

impl ModelAdapter for AnyAdapter {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        match self {
            Self::Backends(router) => router.generate(request),
            Self::Scripted(adapter) => adapter.generate(request),
            Self::Routed(adapter) => adapter.generate(request),
            Self::Slow(delay, adapter) => Box::pin(async move {
                tokio::time::sleep(*delay).await;
                adapter.generate(request).await
            }),
        }
    }
}

impl AppState {
    /// Initializes `AppState` rooted at `initial_cell`, ensuring the Cell exists on disk.
    pub fn initialize(initial_cell: impl AsRef<Path>) -> Result<Self, UiError> {
        let path = initial_cell.as_ref().to_path_buf();
        ensure_cell_initialized(&path)?;
        let canonical = fs::canonicalize(&path).unwrap_or(path);
        let api_key = std::env::var("GEMINI_API_KEY")
            .ok()
            .map(|k| k.trim().to_owned())
            .filter(|k| !k.is_empty());

        Ok(Self {
            inner: Arc::new(RwLock::new(RuntimeState {
                known_cells: vec![canonical.clone()],
                active_cell: canonical,
                api_key,
                vault_secrets: Vec::new(),
                recent_runs: Vec::new(),
                code_graph_status: HashMap::new(),
            })),
            locks: Arc::default(),
            turns: Arc::default(),
            turn_progress: Arc::default(),
            demo_delay_ms: Arc::new(
                std::env::var("VALENCE_DEMO_DELAY_MS")
                    .ok()
                    .and_then(|ms| ms.trim().parse().ok())
                    .unwrap_or(0)
                    .into(),
            ),
        })
    }

    /// Sets the pause before each simulated answer.
    pub fn set_demo_delay_ms(&self, ms: u64) {
        self.demo_delay_ms
            .store(ms, std::sync::atomic::Ordering::Relaxed);
    }

    fn turns(&self) -> std::sync::MutexGuard<'_, HashMap<(PathBuf, String), StopSignal>> {
        self.turns
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Marks the turn of `channel` as running. Call it while holding the chat's guard, so a
    /// chat has one running turn at most and a stop can only reach the turn it was meant for.
    #[must_use]
    pub fn begin_turn(&self, cell: &Path, channel: &str) -> RunningTurn {
        let key = (cell.to_path_buf(), channel.to_owned());
        let stop = StopSignal::default();
        self.turns().insert(key.clone(), stop.clone());
        self.turn_progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.clone(), Vec::new());
        RunningTurn {
            turns: Arc::clone(&self.turns),
            turn_progress: Arc::clone(&self.turn_progress),
            key,
            stop,
        }
    }

    /// Appends a live progress update for `channel`, keeping the 30 most recent items.
    pub fn push_progress(&self, cell: &Path, channel: &str, event: LiveProgressEvent) {
        let key = (cell.to_path_buf(), channel.to_owned());
        let mut guard = self
            .turn_progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let list = guard.entry(key).or_default();
        list.push(event);
        if list.len() > 30 {
            let drain_count = list.len() - 30;
            list.drain(0..drain_count);
        }
    }

    /// Returns live progress events recorded so far for `channel`.
    #[must_use]
    pub fn turn_progress(&self, cell: &Path, channel: &str) -> Vec<LiveProgressEvent> {
        let key = (cell.to_path_buf(), channel.to_owned());
        self.turn_progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
            .cloned()
            .unwrap_or_default()
    }

    /// Builds a thread-safe `ProgressSink` forwarding events into `AppState`.
    #[must_use]
    pub fn progress_sink(&self, cell: &Path, channel: &str) -> ProgressSink {
        let progress = Arc::clone(&self.turn_progress);
        let key = (cell.to_path_buf(), channel.to_owned());
        Arc::new(move |event| {
            let mut guard = progress
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let list = guard.entry(key.clone()).or_default();
            list.push(event);
            if list.len() > 30 {
                let drain_count = list.len() - 30;
                list.drain(0..drain_count);
            }
        })
    }

    /// Asks the turn running in `channel` to stop. False when nothing runs there.
    #[must_use]
    pub fn stop_turn(&self, cell: &Path, channel: &str) -> bool {
        let key = (cell.to_path_buf(), channel.to_owned());
        self.turns().get(&key).map(StopSignal::stop).is_some()
    }

    /// Signals stop on all running turns inside `cell` (emergency kill switch).
    pub fn stop_all_turns(&self, cell: &Path) -> usize {
        let guard = self.turns();
        let mut count = 0;
        for ((of_cell, _), signal) in guard.iter() {
            if of_cell == cell {
                signal.stop();
                count += 1;
            }
        }
        count
    }

    /// The chats of `cell` with a turn running now, sorted.
    #[must_use]
    pub fn working(&self, cell: &Path) -> Vec<String> {
        let mut chats: Vec<String> = self
            .turns()
            .keys()
            .filter(|(of_cell, _)| of_cell == cell)
            .map(|(_, channel)| channel.clone())
            .collect();
        chats.sort();
        chats
    }

    /// Reads the current active Cell path.
    pub async fn active_cell(&self) -> PathBuf {
        self.inner.read().await.active_cell.clone()
    }

    fn cell_locks<T>(&self, cell: &Path, pick: impl FnOnce(&mut CellLocks) -> T) -> T {
        let mut locks = self
            .locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pick(locks.entry(cell.to_path_buf()).or_default())
    }

    /// Joins the runs of `cell`. Runs in one Cell, and in different Cells, overlap. Hold the
    /// guard for the whole run.
    pub async fn run_shared(&self, cell: &Path) -> OwnedRwLockReadGuard<()> {
        let lock = self.cell_locks(cell, |locks| Arc::clone(&locks.cell));
        lock.read_owned().await
    }

    /// Waits until no run uses `cell` and keeps new ones out while the guard is held.
    pub async fn run_alone(&self, cell: &Path) -> OwnedRwLockWriteGuard<()> {
        let lock = self.cell_locks(cell, |locks| Arc::clone(&locks.cell));
        lock.write_owned().await
    }

    /// Waits for the turn of one chat. Take it after `run_shared`, never before.
    pub async fn chat_guard(&self, cell: &Path, channel: &str) -> OwnedMutexGuard<()> {
        let lock = self.cell_locks(cell, |locks| {
            Arc::clone(locks.chats.entry(channel.to_owned()).or_default())
        });
        lock.lock_owned().await
    }

    /// Resolves a model adapter according to `backend`.
    pub async fn resolve_adapter(
        &self,
        cell: &Path,
        backend: ExecutionBackend,
        simulated: Option<AnyAdapter>,
        mode: GeminiApiMode,
    ) -> Result<Arc<AnyAdapter>, UiError> {
        if backend == ExecutionBackend::Simulate {
            let adapter = simulated.ok_or_else(|| {
                UiError::BadRequest("simulation requested without a simulated adapter".to_owned())
            })?;
            let delay = self
                .demo_delay_ms
                .load(std::sync::atomic::Ordering::Relaxed);
            return Ok(Arc::new(if delay == 0 {
                adapter
            } else {
                AnyAdapter::Slow(std::time::Duration::from_millis(delay), Box::new(adapter))
            }));
        }

        let api_key = self.inner.read().await.api_key.clone();
        let gemini = api_key
            .map(|key| Gemini4Adapter::new(key, mode))
            .transpose()?;
        let config = load_cell_config(cell)?;
        let cell_cli = config.byoa_preset.provider();
        let no_backend = || UiError::Provider(ProviderError::MissingApiKey);
        // `backend` picks where unpinned agents go. An agent's own provider wins over it.
        let fallback = match backend {
            ExecutionBackend::GeminiApi if gemini.is_none() => return Err(no_backend()),
            ExecutionBackend::GeminiApi => Some(Provider::GeminiApi),
            ExecutionBackend::Byoa => Some(cell_cli),
            ExecutionBackend::Auto if gemini.is_some() => Some(Provider::GeminiApi),
            ExecutionBackend::Auto
                if resolve_binary(config.byoa_preset, config.byoa_binary.as_deref()).is_some() =>
            {
                Some(cell_cli)
            }
            // Nothing to fall back on: fine when agents bring their own backend, and an
            // unpinned one then fails with the same missing-key error on its first call.
            ExecutionBackend::Auto => {
                if !load_agents(cell)?
                    .iter()
                    .any(|a| a.choice.provider.is_some())
                {
                    return Err(no_backend());
                }
                None
            }
            ExecutionBackend::Simulate => unreachable!(),
        };
        Ok(Arc::new(AnyAdapter::Backends(BackendRouter {
            fallback,
            gemini,
            cell: cell.to_path_buf(),
            config,
        })))
    }

    /// Returns the simulation adapter when one is given, else a live or BYOA adapter.
    pub async fn adapter(
        &self,
        simulated: Option<AnyAdapter>,
        mode: GeminiApiMode,
    ) -> Result<Arc<AnyAdapter>, UiError> {
        let cell = self.active_cell().await;
        let backend = if simulated.is_some() {
            ExecutionBackend::Simulate
        } else {
            ExecutionBackend::Auto
        };
        self.resolve_adapter(&cell, backend, simulated, mode).await
    }

    /// Switches to or creates+initializes a Cell directory. A Cell whose `valence.json` or
    /// `agents.json` does not parse is refused, so the UI never lands in a broken Cell.
    pub async fn select_cell(&self, path: &Path) -> Result<PathBuf, UiError> {
        ensure_cell_initialized(path)?;
        load_cell_config(path)
            .and_then(|_| load_agents(path))
            .and_then(|_| load_teams(path))
            .map_err(|err| UiError::BadRequest(format!("cannot open this workspace: {err}")))?;
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let mut guard = self.inner.write().await;
        if !guard.known_cells.contains(&canonical) {
            guard.known_cells.push(canonical.clone());
        }
        guard.active_cell = canonical.clone();
        Ok(canonical)
    }

    /// Snapshots known cells, whether an API key is configured, public secret metadata, and recent runs.
    pub async fn snapshot_runtime(
        &self,
    ) -> (
        PathBuf,
        Vec<PathBuf>,
        bool,
        Vec<SecretPublicInfo>,
        Vec<RunHistoryEntry>,
    ) {
        let guard = self.inner.read().await;
        let secrets = guard
            .vault_secrets
            .iter()
            .map(|s| SecretPublicInfo {
                handle: s.handle.clone(),
                allowed_tools: s.allowed_tools.clone(),
                allowed_targets: s.allowed_targets.clone(),
            })
            .collect();
        (
            guard.active_cell.clone(),
            guard.known_cells.clone(),
            guard.api_key.is_some(),
            secrets,
            guard.recent_runs.clone(),
        )
    }

    /// Returns the currently configured Gemini API key (if any).
    pub async fn api_key(&self) -> Option<String> {
        self.inner.read().await.api_key.clone()
    }

    /// Updates the in-memory host API key (empty string clears; `None` preserves existing).
    pub async fn set_api_key(&self, api_key: Option<String>) {
        let Some(raw) = api_key else {
            return;
        };
        let mut guard = self.inner.write().await;
        let trimmed = raw.trim().to_owned();
        guard.api_key = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
    }

    /// Registers or updates a write-only surrogate secret in host memory.
    pub async fn upsert_secret(
        &self,
        handle: String,
        value: String,
        allowed_tools: Vec<String>,
        allowed_targets: Vec<String>,
    ) -> Result<(), UiError> {
        let clean = sanitize_identifier(&handle)?;
        if value.is_empty() {
            return Err(UiError::BadRequest(
                "secret value cannot be empty".to_owned(),
            ));
        }
        let mut guard = self.inner.write().await;
        guard.vault_secrets.retain(|s| s.handle != clean);
        guard.vault_secrets.push(StoredSecret {
            handle: clean,
            value,
            allowed_tools,
            allowed_targets,
        });
        Ok(())
    }

    /// Removes a surrogate secret handle from host memory.
    pub async fn delete_secret(&self, handle: &str) -> bool {
        let mut guard = self.inner.write().await;
        let before = guard.vault_secrets.len();
        guard.vault_secrets.retain(|s| s.handle != handle);
        guard.vault_secrets.len() != before
    }

    /// Records how indexing `cell` in the code graph is going.
    pub async fn set_code_graph_status(&self, cell: &Path, status: impl Into<String>) {
        let mut guard = self.inner.write().await;
        guard
            .code_graph_status
            .insert(cell.to_path_buf(), status.into());
    }

    /// How indexing `cell` in the code graph went; empty when it was not started here.
    pub async fn code_graph_status(&self, cell: &Path) -> String {
        let guard = self.inner.read().await;
        guard
            .code_graph_status
            .get(cell)
            .cloned()
            .unwrap_or_default()
    }

    /// Appends a recent run entry (keeping the latest 30 entries).
    pub async fn record_run(&self, entry: RunHistoryEntry) {
        let mut guard = self.inner.write().await;
        guard.recent_runs.insert(0, entry);
        guard.recent_runs.truncate(30);
    }

    /// Builds a `Sentinel` policy matching `cell_cfg` and host secrets.
    pub async fn build_sentinel(
        &self,
        cell_dir: &Path,
        cell_cfg: &CellConfig,
        read_only: bool,
    ) -> Result<Sentinel, UiError> {
        let secrets = self.inner.read().await.vault_secrets.clone();
        let mut sentinel = Sentinel::for_workspace(cell_dir)?;
        for prefix in &cell_cfg.exec_allowlist {
            sentinel.grant(CapabilityGrant::ExecPrefix {
                prefix: prefix.clone(),
            });
        }
        for sec in secrets {
            sentinel.register_secret(
                sec.handle,
                sec.value,
                sec.allowed_tools,
                sec.allowed_targets,
            );
        }
        for server in &cell_cfg.mcp_servers {
            sentinel.grant(CapabilityGrant::McpServer {
                name: server.name.clone(),
            });
            // An HTTP server also needs its host allowed.
            if let Some(domain) = server.http_host() {
                sentinel.grant(CapabilityGrant::HttpDomain { domain });
            }
        }
        match cell_cfg.computer_use {
            ComputerUseMode::Off => {}
            ComputerUseMode::Observe => sentinel.grant(CapabilityGrant::ComputerUseObserve),
            ComputerUseMode::DryRun | ComputerUseMode::Control => {
                sentinel.grant(CapabilityGrant::ComputerUseControl);
            }
        }
        if read_only {
            sentinel = sentinel.read_only();
        }
        Ok(sentinel)
    }

    /// Constructs a ready-to-run `Orchestrator` bound to the Sentinel, tools, skills and ledger
    /// of `cell_dir`: the Cell the caller resolved and locked, which may no longer be the
    /// active one. `read_only` drops every write and exec grant (plan mode, advisors).
    pub async fn build_orchestrator<A: ModelAdapter + 'static>(
        &self,
        cell_dir: &Path,
        actor_name: impl Into<String>,
        adapter: Arc<A>,
        budget_usd: Option<f64>,
        read_only: bool,
    ) -> Result<Orchestrator<A>, UiError> {
        ensure_cell_initialized(cell_dir)?;
        let cell_cfg = load_cell_config(cell_dir)?;
        let effective_budget = budget_usd.unwrap_or(cell_cfg.default_budget_usd).max(0.01);
        let sentinel = self.build_sentinel(cell_dir, &cell_cfg, read_only).await?;

        let actor = actor_name.into();
        let mut tools = cell_tools(cell_dir, &cell_cfg);
        let frame = compute_prefix_frame(cell_dir, &tools)?;
        tools.register(crate::agent_tool::AgentsTool::new(
            cell_dir,
            Some(actor.clone()),
        ));
        tools.register(crate::agent_tool::TeamsTool::new(
            cell_dir,
            Some(actor.clone()),
        ));
        let ledger = EventLedger::open(cell_dir.join(".valence").join("ledger.jsonl"))?;
        let config = OrchestratorConfig {
            advisor: cell_cfg.advisor,
            actor_name: actor,
            budget_limit: BudgetLimit {
                max_usd: effective_budget,
                max_total_tokens: 2_000_000,
            },
            per_worker_budget: BudgetLimit {
                max_usd: (effective_budget / 2.0).max(0.10),
                max_total_tokens: 500_000,
            },
            ..Default::default()
        };

        Ok(Orchestrator::new(
            adapter, sentinel, tools, frame, ledger, config,
        ))
    }
}

/// Ensures a Cell directory has `.valence/`, `MEMORY.md`, `USER.md`, `skills/gemini-4-cache/SKILL.md`,
/// `valence.json`, `agents.json`, `chats/`, and `ledger.jsonl`.
pub fn ensure_cell_initialized(dir: &Path) -> Result<(), UiError> {
    fs::create_dir_all(dir)?;
    let valence_dir = dir.join(".valence");
    let chats_dir = valence_dir.join("chats");
    let skills_dir = dir.join("skills").join("gemini-4-cache");
    fs::create_dir_all(&chats_dir)?;
    fs::create_dir_all(&skills_dir)?;

    let memory_path = valence_dir.join("MEMORY.md");
    if !memory_path.exists() {
        fs::write(
            &memory_path,
            "# Valence Cell Memory\n- Pin PrefixFrame deterministically before spawning workers.\n",
        )?;
    }

    let user_path = valence_dir.join("USER.md");
    if !user_path.exists() {
        fs::write(
            &user_path,
            "# User Preferences\n- Language: Rust 2024 (#![forbid(unsafe_code)])\n- Prefer concise verified summaries.\n",
        )?;
    }

    let soul_path = valence_dir.join("SOUL.md");
    if !soul_path.exists() {
        fs::write(&soul_path, DEFAULT_SOUL_MD)?;
    }

    let starter_skill = skills_dir.join("SKILL.md");
    if !starter_skill.exists() {
        fs::write(
            &starter_skill,
            "---\nname: gemini-4-cache\ndescription: Keep PrefixFrame sorted and append SystemSteering in the tail to retain Gemini 4 95% prefix caching.\n---\n\n# Gemini 4 Cache Hygiene\n\n1. Never inject timestamps into PrefixFrame.\n2. Place volatile telemetry in VolatileSuffix.\n",
        )?;
    }

    let cfg_path = dir.join("valence.json");
    if !cfg_path.exists() {
        fs::write(
            &cfg_path,
            serde_json::to_string_pretty(&CellConfig::default())?,
        )?;
    }

    let agents_path = valence_dir.join("agents.json");
    if !agents_path.exists() {
        save_agents(dir, &default_agents())?;
    }

    let teams_path = valence_dir.join("teams.json");
    if !teams_path.exists() {
        save_teams(dir, &default_teams())?;
    }

    let ledger_path = valence_dir.join("ledger.jsonl");
    if !ledger_path.exists() {
        File::create(&ledger_path)?;
    }
    let _ledger = EventLedger::open(&ledger_path)?;
    Ok(())
}

/// Default named crew of Valence agents seeded into each new Cell.
#[must_use]
pub fn default_agents() -> Vec<AgentProfile> {
    vec![
        AgentProfile {
            id: "coordinator".to_owned(),
            name: "Coordinator".to_owned(),
            role: "Plans the work and splits it into steps".to_owned(),
            default_tier: None,
            system_focus:
                "Act as a warm, crisp desktop and coding co-pilot; take direct action cleanly and speak like a helpful human partner."
                    .to_owned(),
            budget_usd: 1.0,
            kind: AgentKind::Coworker,
            icon: "compass".to_owned(),
            parent_id: None,
            created_by: None,
            choice: ModelChoice::default(),
        },
        AgentProfile {
            id: "researcher".to_owned(),
            name: "Researcher".to_owned(),
            role: "Finds things in the folder and the notes".to_owned(),
            default_tier: Some(ElementTier::Hydrogen),
            system_focus:
                "Inspect workspace files, memory, and skills rapidly on Gemini 4 Hydrogen."
                    .to_owned(),
            budget_usd: 0.50,
            kind: AgentKind::Coworker,
            icon: "search".to_owned(),
            parent_id: None,
            created_by: None,
            choice: ModelChoice::default(),
        },
        AgentProfile {
            id: "verifier".to_owned(),
            name: "Verifier".to_owned(),
            role: "Checks the work and runs the tests".to_owned(),
            default_tier: Some(ElementTier::Carbon),
            system_focus:
                "Verify claims against files, command outputs, and Sentinel policy boundaries."
                    .to_owned(),
            budget_usd: 0.75,
            kind: AgentKind::Coworker,
            icon: "shield".to_owned(),
            parent_id: None,
            created_by: None,
            choice: ModelChoice::default(),
        },
        AgentProfile {
            id: "architect".to_owned(),
            name: "Architect".to_owned(),
            role: "Thinks hard design problems through".to_owned(),
            default_tier: Some(ElementTier::Neon),
            system_focus:
                "Reason from first principles about module seams, cache physics, and trade-offs."
                    .to_owned(),
            budget_usd: 1.50,
            kind: AgentKind::Coworker,
            icon: "layers".to_owned(),
            parent_id: None,
            created_by: None,
            choice: ModelChoice::default(),
        },
        AgentProfile {
            id: "advisor".to_owned(),
            name: "Advisor".to_owned(),
            role: "Second opinion. Reads everything, changes nothing.".to_owned(),
            default_tier: Some(ElementTier::Neon),
            system_focus: "Name the biggest risk first, then the next concrete step. Be brief."
                .to_owned(),
            budget_usd: 0.75,
            kind: AgentKind::Advisor,
            icon: "lightbulb".to_owned(),
            parent_id: None,
            created_by: None,
            choice: ModelChoice::default(),
        },
    ]
}

/// Loads `CellConfig` from `<cell>/valence.json`.
pub fn load_cell_config(cell_dir: &Path) -> Result<CellConfig, UiError> {
    let cfg_path = cell_dir.join("valence.json");
    if !cfg_path.exists() {
        return Ok(CellConfig::default());
    }
    let raw = fs::read_to_string(cfg_path)?;
    Ok(serde_json::from_str(&raw)?)
}

/// Persists `CellConfig` to `<cell>/valence.json`.
pub fn save_cell_config(cell_dir: &Path, config: &CellConfig) -> Result<(), UiError> {
    let cfg_path = cell_dir.join("valence.json");
    fs::write(cfg_path, serde_json::to_string_pretty(config)?)?;
    Ok(())
}

/// Held by anything that loads `agents.json` or `teams.json`, changes it and saves it again,
/// so two changes at the same moment cannot overwrite each other.
// ponytail: one lock for the process; a second Valence process on the same Cell is not covered.
pub(crate) fn roster_writes() -> std::sync::MutexGuard<'static, ()> {
    static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    WRITES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Replaces `path` in one step, so a reader never sees a half-written file. Callers hold
/// `roster_writes()`, which is why one temporary name is enough.
fn write_atomic(path: &Path, text: &str) -> Result<(), UiError> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Loads `AgentProfile`s from `<cell>/.valence/agents.json`.
pub fn load_agents(cell_dir: &Path) -> Result<Vec<AgentProfile>, UiError> {
    let path = cell_dir.join(".valence").join("agents.json");
    if !path.exists() {
        return Ok(default_agents());
    }
    let raw = fs::read_to_string(path)?;
    Ok(serde_json::from_str(&raw)?)
}

/// Persists `AgentProfile`s to `<cell>/.valence/agents.json`.
pub fn save_agents(cell_dir: &Path, agents: &[AgentProfile]) -> Result<(), UiError> {
    let path = cell_dir.join(".valence").join("agents.json");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    write_atomic(&path, &serde_json::to_string_pretty(agents)?)
}

/// Default Team seeded into each new Cell (`"crew"`).
#[must_use]
pub fn default_teams() -> Vec<TeamProfile> {
    vec![TeamProfile {
        id: "crew".to_owned(),
        name: "Team room".to_owned(),
        description: "Ask several agents at once".to_owned(),
        member_ids: Vec::new(),
        created_by: None,
    }]
}

/// Loads `TeamProfile`s from `<cell>/.valence/teams.json`.
pub fn load_teams(cell_dir: &Path) -> Result<Vec<TeamProfile>, UiError> {
    let path = cell_dir.join(".valence").join("teams.json");
    if !path.exists() {
        return Ok(default_teams());
    }
    let raw = fs::read_to_string(path)?;
    let teams: Vec<TeamProfile> = serde_json::from_str(&raw)?;
    if teams.is_empty() {
        return Ok(default_teams());
    }
    Ok(teams)
}

/// Persists `TeamProfile`s to `<cell>/.valence/teams.json`.
pub fn save_teams(cell_dir: &Path, teams: &[TeamProfile]) -> Result<(), UiError> {
    let path = cell_dir.join(".valence").join("teams.json");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    write_atomic(&path, &serde_json::to_string_pretty(teams)?)
}

/// Resolves the ordered member agents for `team` (empty `member_ids` includes all agents).
#[must_use]
pub fn team_members(team: &TeamProfile, agents: &[AgentProfile]) -> Vec<AgentProfile> {
    if team.member_ids.is_empty() {
        return agents.to_vec();
    }
    let selected: Vec<AgentProfile> = agents
        .iter()
        .filter(|a| team.member_ids.iter().any(|id| id == &a.id))
        .cloned()
        .collect();
    if selected.is_empty() {
        agents.to_vec()
    } else {
        selected
    }
}

/// Tools available in a Cell: standard tools, `agents`, `teams`, optional embedded `computer`, plus `mcp`.
#[must_use]
pub fn cell_tools(cell_dir: &Path, config: &CellConfig) -> ToolRegistry {
    let mut tools = ToolRegistry::with_standard_tools(cell_dir);
    tools.register(crate::agent_tool::AgentsTool::new(cell_dir, None));
    tools.register(crate::agent_tool::TeamsTool::new(cell_dir, None));
    if config.computer_use != ComputerUseMode::Off {
        tools.register(ComputerTool::new(
            cell_dir,
            config.computer_use != ComputerUseMode::Control,
        ));
    }
    if !config.mcp_servers.is_empty() {
        let mut mcp = McpTool::new(config.mcp_servers.clone());
        let code_graph_on = config
            .mcp_servers
            .iter()
            .any(|s| s.name == CODE_GRAPH_SERVER);
        if let Some(project) = config.code_graph_project.as_ref().filter(|_| code_graph_on) {
            mcp = mcp.with_code_graph_project(project);
        }
        tools.register(mcp);
    }
    tools
}

/// Computes the deterministic `PrefixFrame` for a Cell's active tools and active skills.
pub fn compute_prefix_frame(cell_dir: &Path, tools: &ToolRegistry) -> Result<PrefixFrame, UiError> {
    let skills = SkillTool::new(cell_dir).discover()?;
    let skills_digest: Vec<(String, String)> = skills
        .into_iter()
        .filter(|s| !s.quarantined)
        .map(|s| (s.name, s.description))
        .collect();
    let soul_raw =
        fs::read_to_string(cell_dir.join(".valence").join("SOUL.md")).unwrap_or_default();
    let soul_trimmed: String = soul_raw.trim().chars().take(4_000).collect();
    let constitution = if soul_trimmed.is_empty() {
        DEFAULT_CONSTITUTION.to_owned()
    } else {
        format!("{DEFAULT_CONSTITUTION}\n\n{soul_trimmed}")
    };
    Ok(PrefixFrame::new(
        constitution,
        skills_digest,
        tools.compact_catalog(),
    ))
}

/// Reads chat messages from `<cell>/.valence/chats/<channel_id>.jsonl`.
pub fn load_chat_messages(cell_dir: &Path, channel_id: &str) -> Result<Vec<ChatMessage>, UiError> {
    let clean = sanitize_identifier(channel_id)?;
    let path = cell_dir
        .join(".valence")
        .join("chats")
        .join(format!("{clean}.jsonl"));
    if !path.exists() {
        return Ok(Vec::new());
    }
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut out = Vec::new();
    for line_res in reader.lines() {
        let line = line_res?;
        if line.trim().is_empty() {
            continue;
        }
        out.push(serde_json::from_str(&line)?);
    }
    Ok(out)
}

/// Appends a single `ChatMessage` to `<cell>/.valence/chats/<channel_id>.jsonl`.
pub fn append_chat_message(cell_dir: &Path, msg: &ChatMessage) -> Result<(), UiError> {
    let clean = sanitize_identifier(&msg.channel_id)?;
    let chats_dir = cell_dir.join(".valence").join("chats");
    fs::create_dir_all(&chats_dir)?;
    let path = chats_dir.join(format!("{clean}.jsonl"));
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{}", serde_json::to_string(msg)?)?;
    Ok(())
}

/// Deletes the stored messages of a channel.
pub fn clear_chat(cell_dir: &Path, channel_id: &str) -> Result<(), UiError> {
    let clean = sanitize_identifier(channel_id)?;
    let path = cell_dir
        .join(".valence")
        .join("chats")
        .join(format!("{clean}.jsonl"));
    if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

/// Chat memory for a new task: earlier user and agent messages of a channel as prior turns.
///
/// The window starts on a multiple of ten messages, so it shifts once every ten messages
/// instead of on every message; between shifts the replayed history is byte-identical and the
/// provider cache keeps hitting. Consecutive messages of one side are merged so turns alternate,
/// the window always opens with a user turn, and a message longer than 8,000 characters keeps
/// its first 6,000 and last 2,000.
#[must_use]
pub fn chat_memory(history: &[ChatMessage]) -> Vec<PriorTurn> {
    memory_turns(history, false)
}

/// As `chat_memory`, for the team room: every agent message starts with `[Name]`, so agents can
/// tell who said what. Every agent in the room is given the same turns, so they share a cache.
#[must_use]
pub fn room_memory(history: &[ChatMessage]) -> Vec<PriorTurn> {
    memory_turns(history, true)
}

/// Note that closes a declined plan in a chat.
pub const PLAN_DECLINED: &str = "Plan declined. Nothing was changed.";

fn memory_turns(history: &[ChatMessage], named: bool) -> Vec<PriorTurn> {
    const BLOCK: usize = 10;
    // Head and tail of a long message are kept, with a marker between them. The cut is the
    // same every time a message is replayed, so the replayed turns stay cacheable.
    const HEAD_CHARS: usize = 6_000;
    const TAIL_CHARS: usize = 2_000;
    let spoken: Vec<&ChatMessage> = history
        .iter()
        // A declined plan is replayed as the person's word: without it the agent's memory
        // would end with its own plan and the next message could read as a go-ahead.
        .filter(|m| m.sender_kind == "user" || m.sender_kind == "agent" || m.text == PLAN_DECLINED)
        .collect();
    let start = spoken.len().saturating_sub(BLOCK) / BLOCK * BLOCK;

    let mut turns: Vec<PriorTurn> = Vec::new();
    for message in &spoken[start..] {
        let from_user = message.sender_kind != "agent";
        let total = message.text.chars().count();
        let text: String = if total <= HEAD_CHARS + TAIL_CHARS {
            message.text.clone()
        } else {
            let head: String = message.text.chars().take(HEAD_CHARS).collect();
            let tail: String = message.text.chars().skip(total - TAIL_CHARS).collect();
            format!(
                "{head}\n[... {} characters left out ...]\n{tail}",
                total - HEAD_CHARS - TAIL_CHARS
            )
        };
        // A stopped agent is told what it had finished, or "continue" would repeat it.
        let text = if message.mode != "stopped" {
            text
        } else if message.tool_events.is_empty() {
            format!("{text}\nNo step had finished.")
        } else {
            format!(
                "{text}\nSteps finished before the stop:\n- {}",
                message.tool_events.join("\n- ")
            )
        };
        let text = if named && !from_user {
            format!("[{}] {text}", message.sender_name)
        } else if message.sender_kind == "system" {
            "[I declined the plan above. Nothing was changed; do not carry it out.]".to_owned()
        } else {
            text
        };
        match turns.last_mut() {
            Some(last) if last.from_user == from_user => {
                last.text.push_str("\n\n");
                last.text.push_str(&text);
            }
            None if !from_user => {}
            _ => turns.push(PriorTurn { from_user, text }),
        }
    }
    turns
}

/// Validates and normalizes channel/agent/secret identifiers (`[a-z0-9_-]`).
pub fn sanitize_identifier(raw: &str) -> Result<String, UiError> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(UiError::BadRequest(format!(
            "invalid identifier `{raw}`: use 1-64 alphanumeric, `-`, or `_` characters"
        )));
    }
    Ok(trimmed)
}

/// Builds a realistic deterministic mock adapter for simulated single-agent runs/chats.
#[must_use]
pub fn build_simulated_agent_adapter(
    agent_name: &str,
    tier: ElementTier,
    prompt: &str,
) -> MockScriptedAdapter {
    MockScriptedAdapter::new(vec![
        ModelResponse {
            text: format!("[{agent_name}] Inspecting Cell files via jailed `fs` tool."),
            tool_calls: vec![ToolCall {
                id: format!("sim_{}", Uuid::new_v4()),
                name: "fs".to_owned(),
                arguments: json!({"action": "list", "path": "."}),
            }],
            usage: TokenUsage {
                input_tokens: 4_400,
                cached_input_tokens: 0,
                output_tokens: 45,
                thinking_tokens: 0,
            },
            model_id: tier.model_id().to_owned(),
        },
        ModelResponse {
            text: format!("[{agent_name}] Checking episodic memory via `memory` tool."),
            tool_calls: vec![ToolCall {
                id: format!("sim_{}", Uuid::new_v4()),
                name: "memory".to_owned(),
                arguments: json!({
                    "action": "remember",
                    "topic": agent_name.to_ascii_lowercase(),
                    "fact": format!("{agent_name} processed: {prompt}")
                }),
            }],
            usage: TokenUsage {
                input_tokens: 4_900,
                cached_input_tokens: 4_300,
                output_tokens: 55,
                thinking_tokens: 0,
            },
            model_id: tier.model_id().to_owned(),
        },
        ModelResponse {
            text: format!(
                "[{agent_name}] Completed on {} with pinned prefix cache. Inspected Cell workspace and recorded episodic note for `{prompt}`.",
                tier.model_id()
            ),
            tool_calls: Vec::new(),
            usage: TokenUsage {
                input_tokens: 5_200,
                cached_input_tokens: 4_850,
                output_tokens: 85,
                thinking_tokens: if tier == ElementTier::Hydrogen {
                    0
                } else {
                    140
                },
            },
            model_id: tier.model_id().to_owned(),
        },
        // Consumed only when a peer review is requested.
        simulated_reply(
            tier,
            "APPROVE\n- Simulated review: the answer matches the task.",
        ),
    ])
}

/// Scripted read-only run for plan mode: one look at the Cell, then a plan.
#[must_use]
pub fn build_simulated_plan_adapter(
    agent_name: &str,
    tier: ElementTier,
    prompt: &str,
) -> MockScriptedAdapter {
    let mut look = simulated_reply(tier, &format!("[{agent_name}] Looking before planning."));
    look.tool_calls = vec![ToolCall {
        id: format!("sim_{}", Uuid::new_v4()),
        name: "fs".to_owned(),
        arguments: json!({"action": "list", "path": "."}),
    }];
    MockScriptedAdapter::new(vec![
        look,
        simulated_reply(
            tier,
            &format!(
                "Plan for `{prompt}`:\n1. Inspect the files involved.\n2. Make the change.\n3. Verify and report.\nNothing was changed. Approve to run it."
            ),
        ),
    ])
}

fn simulated_reply(tier: ElementTier, text: &str) -> ModelResponse {
    ModelResponse {
        text: text.to_owned(),
        tool_calls: Vec::new(),
        usage: TokenUsage {
            input_tokens: 4_600,
            cached_input_tokens: 4_300,
            output_tokens: 60,
            thinking_tokens: 0,
        },
        model_id: tier.model_id().to_owned(),
    }
}

/// Strips Windows `\\?\` extended-length path prefix for clean display.
#[must_use]
pub fn clean_display_path(path: &Path) -> String {
    let raw = path.display().to_string();
    raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_owned()
}

/// Concurrent-safe mock adapter matching each scripted response by keyword in the request prompt.
#[derive(Debug)]
pub struct RoutedMockAdapter {
    routes: Vec<(String, ModelResponse)>,
}

impl ModelAdapter for RoutedMockAdapter {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        Box::pin(async move {
            let joined: String = request
                .messages
                .iter()
                .map(|m| m.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let found = self
                .routes
                .iter()
                .find(|(needle, _)| joined.contains(needle.as_str()))
                .or_else(|| self.routes.first())
                .map(|(_, resp)| resp.clone());
            found.ok_or(valence_gemini::ProviderError::MockQueueEmpty)
        })
    }
}

/// Builds a simulated adapter for parallel multi-agent worker fans.
#[must_use]
pub fn build_simulated_fork_adapter(items: &[(String, ElementTier, String)]) -> RoutedMockAdapter {
    let routes = items
        .iter()
        .map(|(agent_name, tier, slice_prompt)| {
            let needle = if agent_name.starts_with("worker-") {
                slice_prompt.clone()
            } else {
                format!("[Agent Role: {agent_name}")
            };
            let resp = ModelResponse {
                text: format!(
                    "[{agent_name} on {}] Completed parallel slice: {slice_prompt}",
                    tier.model_id()
                ),
                tool_calls: Vec::new(),
                usage: TokenUsage {
                    input_tokens: 4_550,
                    cached_input_tokens: 4_300,
                    output_tokens: 92,
                    thinking_tokens: if *tier == ElementTier::Hydrogen {
                        0
                    } else {
                        90
                    },
                },
                model_id: tier.model_id().to_owned(),
            };
            (needle, resp)
        })
        // Last, so it is never the fallback: the room's second opinion.
        .chain(std::iter::once((
            "ANSWER UNDER REVIEW".to_owned(),
            ModelResponse {
                text: "APPROVE\n- The replies answer the request.".to_owned(),
                tool_calls: Vec::new(),
                usage: TokenUsage {
                    input_tokens: 900,
                    cached_input_tokens: 0,
                    output_tokens: 20,
                    thinking_tokens: 40,
                },
                model_id: ElementTier::Carbon.model_id().to_owned(),
            },
        )))
        .collect();
    RoutedMockAdapter { routes }
}
