use crate::error::OrchestratorError;
use crate::router::TriElementRouter;
use chrono::Utc;
use saydo_core::{
    BudgetBreaker, BudgetLimit, ElementTier, EventKind, EventLedger, ModelChoice, TaskSpec,
    TokenUsage, rates_for_model,
};
use saydo_gemini::{
    Message, ModelAdapter, ModelRequest, PrefixCompiler, PrefixDriftGuard, PrefixFrame, Role,
    SystemSteering, ThinkingLevel, ToolCall, ToolResult, ToolSchema, VolatileSuffix,
    has_unparsed_saydo_tool_block,
};
use saydo_sentinel::{CapabilityGrant, Sentinel, SentinelError};
use saydo_tools::{
    DEFAULT_SPILL_BATCH_CHARS, SPILLED_OUTPUT_PREFIX, ToolError, ToolRegistry, spill_tool_output,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;
use tokio::task::JoinSet;

/// Name of the engine-intercepted Advisor pseudo-tool.
pub const ADVISOR_TOOL: &str = "advisor";

const ADVISOR_SYSTEM: &str = "You are the Advisor: a senior reviewer consulted by a working agent. \
You cannot run tools. Read the brief, then reply in at most 120 words: the most likely mistake or \
risk, then the next concrete step. If the agent should stop and ask the human, start with ASK_HUMAN.";

const REVIEWER_SYSTEM: &str = "You are a peer reviewer. The first line must be exactly APPROVE or \
REVISE. Then at most five short bullets: errors, missing steps, unsupported claims. When file \
tools are available, open the changed files to verify the code itself before deciding. Do not \
rewrite the answer.";

/// Ledger copies of tool output are clipped to this many characters.
const LEDGER_OUTPUT_CHARS: usize = 16_000;
/// `TaskOutcome::tool_events` keeps at most this many lines.
const MAX_TOOL_EVENTS: usize = 50;

/// When a working agent may consult the stronger Advisor model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvisorMode {
    /// No Advisor: the `advisor` tool is not declared.
    #[default]
    Off,
    /// The agent decides: it may call the `advisor` tool.
    OnDemand,
    /// As `OnDemand`, and a stuck agent gets one consult instead of moving the whole loop to Neon.
    Auto,
}

/// Configuration knobs governing an `Orchestrator`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OrchestratorConfig {
    /// Actor name for the primary coordinator.
    pub actor_name: String,
    /// Global USD/token ceiling enforced by `BudgetBreaker`.
    pub budget_limit: BudgetLimit,
    /// Per-worker USD limit when spawning parallel subagents via `fork_workers`.
    pub per_worker_budget: BudgetLimit,
    /// Number of distinct tools a task must use before a Hydrogen run moves to Carbon.
    pub complex_schema_threshold: usize,
    /// Advisor consult policy.
    pub advisor: AdvisorMode,
    /// Tier that answers Advisor consults.
    pub advisor_tier: ElementTier,
    /// Maximum Advisor consults per task.
    pub max_advisor_calls: usize,
    /// Tool output longer than this is spilled to `.saydo/dumps/` (or clipped for `fs`) before
    /// it enters the prompt.
    pub max_tool_output_chars: usize,
    /// Combined tool output across parallel tool calls in one turn above which the largest
    /// spillable outputs are spilled to `.saydo/dumps/` (~10k tokens by default). `0` disables.
    pub max_turn_tool_output_chars: usize,
    /// Spill oversized non-`fs` tool outputs atomically to `.saydo/dumps/` with a compact
    /// schema/head+tail preview instead of discarding the middle permanently.
    pub spill_large_outputs: bool,
    /// History size (characters) above which old tool output is dropped from the prompt.
    pub compact_after_chars: usize,
    /// Number of most recent messages compaction never touches.
    pub keep_recent_messages: usize,
    /// Share of the USD budget held back for the answer. Once only this much is left, the next
    /// turn runs without tools, so a task that runs low still answers instead of failing.
    pub final_answer_reserve: f64,
    /// Unified pre-tool `ExecutionGate` configuration (GateGuard first-touch + parallel batch-deny).
    #[serde(default)]
    pub gate_config: saydo_sentinel::GateConfig,
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        Self {
            actor_name: "coordinator".to_owned(),
            budget_limit: BudgetLimit::default(),
            per_worker_budget: BudgetLimit {
                max_usd: 0.50,
                max_total_tokens: 500_000,
            },
            complex_schema_threshold: 4,
            advisor: AdvisorMode::Off,
            advisor_tier: ElementTier::Neon,
            max_advisor_calls: 2,
            max_tool_output_chars: 6_000,
            max_turn_tool_output_chars: DEFAULT_SPILL_BATCH_CHARS,
            spill_large_outputs: true,
            compact_after_chars: 48_000,
            keep_recent_messages: 6,
            final_answer_reserve: 0.15,
            gate_config: saydo_sentinel::GateConfig::default(),
        }
    }
}

/// How a task ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    /// The model gave a final answer.
    #[default]
    Completed,
    /// The model stopped with a plan-only reply and did not execute work.
    Incomplete,
    /// The turn limit was reached without a final answer.
    MaxTurns,
    /// The task stopped on an error (forked workers only; `run_task` returns `Err` instead).
    Failed,
    /// A person stopped the task before the model gave a final answer.
    Stopped,
}

/// The answer of a task that a person stopped.
pub const STOPPED_ANSWER: &str = "Stopped by you. Steps that finished before the stop are kept. \
                                  A model call that was cut off may still be billed by the provider.";

/// Lets a person stop a running task. Clones share one signal; a new signal never fires on its
/// own. A stop takes effect between steps and during a model call. A tool call that has started
/// finishes and is logged, so the ledger and the receipts stay complete; desktop input is the
/// exception: it is cut between its steps and during a `wait`, and the cut call is logged.
#[derive(Debug, Clone)]
pub struct StopSignal(Arc<tokio::sync::watch::Sender<bool>>);

impl Default for StopSignal {
    fn default() -> Self {
        Self(Arc::new(tokio::sync::watch::Sender::new(false)))
    }
}

impl StopSignal {
    /// Asks every task that holds this signal to stop at its next safe point.
    pub fn stop(&self) {
        self.0.send_replace(true);
    }

    /// Whether `stop` was called.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        *self.0.borrow()
    }

    /// A receiver that reads `true` once `stop` is called; readable from blocking threads.
    #[must_use]
    pub fn watch(&self) -> tokio::sync::watch::Receiver<bool> {
        self.0.subscribe()
    }

    /// Resolves once `stop` is called.
    pub async fn stopped(&self) {
        let mut seen = self.0.subscribe();
        // The sender lives in `self`, so this wait cannot end on a closed channel.
        let _ = seen.wait_for(|stopped| *stopped).await;
    }
}

/// Complete telemetry & answer returned from executing one `TaskSpec`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TaskOutcome {
    /// Task identifier.
    pub task_id: String,
    /// Final textual answer produced by the model (or partial status if turn limit hit).
    pub answer: String,
    /// Ordered sequence of Gemini 4 Element Tiers used per model turn.
    pub tier_trajectory: Vec<ElementTier>,
    /// Immutable `PrefixFrame` SHA-256 fingerprint used across all turns.
    pub prefix_fingerprint: String,
    /// Aggregated token usage across turns, Advisor consults included.
    pub total_usage: TokenUsage,
    /// Total USD cost for this task, Advisor consults included.
    pub total_cost_usd: f64,
    /// Number of model turns executed.
    pub turns_executed: usize,
    /// Final ledger sequence number written.
    pub last_ledger_seq: Option<u64>,
    /// How the task ended.
    #[serde(default)]
    pub status: TaskStatus,
    /// Advisor consults made during the task.
    #[serde(default)]
    pub advisor_calls: usize,
    /// Characters of tool output kept out of the prompt by clipping and compaction.
    #[serde(default)]
    pub saved_prompt_chars: u64,
    /// One short line per tool call, e.g. `fs.read src/lib.rs ok`.
    #[serde(default)]
    pub tool_events: Vec<String>,
    /// What the tool calls changed: file hashes before and after a write, exit codes of
    /// commands, each with the `ledger_seq` of its ledger entry. At most as many as
    /// `tool_events`.
    #[serde(default)]
    pub receipts: Vec<Value>,
    /// Models that answered the task's turns, in first-use order (`claude-code:...` for a
    /// local CLI, `ollama:...` for Ollama).
    #[serde(default)]
    pub models: Vec<String>,
    /// Number of turns where the leading `(system_prefix, hydrated_tools)` fingerprint drifted
    /// from an earlier turn in the same task (0 means prompt cache stayed pinned).
    #[serde(default)]
    pub prefix_drift_count: u64,
    /// Number of oversized tool outputs spilled to `.saydo/dumps/` during this task.
    #[serde(default)]
    pub spilled_outputs: usize,
}

/// Verdict of a one-call peer review.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewOutcome {
    /// `true` when the reviewer answered APPROVE.
    pub approved: bool,
    /// Reviewer text (verdict line included).
    pub notes: String,
    /// USD cost of the review call.
    pub cost_usd: f64,
}

/// Aggregated report returned from parallel shared-prefix subagent execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForkReport {
    /// Parent task ID that spawned the worker pool.
    pub parent_task_id: String,
    /// Parent `prefix_fingerprint`.
    pub parent_prefix_fingerprint: String,
    /// True when every worker executed with the exact same `prefix_fingerprint`.
    pub shared_prefix_verified: bool,
    /// Individual worker outcomes in submission order. A failed worker has `status = Failed`.
    pub worker_outcomes: Vec<TaskOutcome>,
    /// Total combined cost across all workers.
    pub combined_cost_usd: f64,
}

/// Text and cost of a single tool-less model call (Advisor consult, peer review).
struct OneShot {
    text: String,
    usage: TokenUsage,
    cost_usd: f64,
    /// Model that answered, as reported by the adapter.
    model_id: String,
}

/// One short line describing a live progress update during a running task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveProgressEvent {
    /// Event category: `"thinking"`, `"thought"`, `"action"`, `"action_done"`, or `"answer"`
    /// (the actor's whole answer, as soon as it has one).
    pub kind: String,
    /// Actor that produced this event.
    pub actor: String,
    /// Concise human-readable status or reasoning line.
    pub summary: String,
    /// Tool success flag when `kind == "action_done"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// Short human-readable detail (e.g. failure reason when `ok == Some(false)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Unix epoch milliseconds when emitted.
    pub timestamp_ms: i64,
}

/// Callback receiving live task progress updates.
pub type ProgressSink = Arc<dyn Fn(LiveProgressEvent) + Send + Sync>;

#[derive(Clone)]
struct ProgressHandle(ProgressSink);

impl std::fmt::Debug for ProgressHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ProgressHandle").field(&"..").finish()
    }
}

/// A destructive command the Sentinel holds until the person allows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConsentRequest {
    /// The agent that asked.
    pub actor: String,
    /// The tool it called, `shell` today.
    pub tool: String,
    /// The destructive form, such as `git push --force`.
    pub what: String,
    /// The whole command, which runs once if allowed.
    pub command: String,
}

/// The person's answer, as the UI delivers it. `false` is also what a turn that ends first
/// reads.
pub type ConsentAnswer = std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>;

/// Asks the person about a held command; the Sentinel decides, the model never does.
pub type ConsentSink = Arc<dyn Fn(ConsentRequest) -> ConsentAnswer + Send + Sync>;

#[derive(Clone)]
struct ConsentHandle(ConsentSink);

impl std::fmt::Debug for ConsentHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ConsentHandle").field(&"..").finish()
    }
}

/// Core Saydo runtime uniting `TriElementRouter`, `BudgetBreaker`, `PrefixCompiler`,
/// `Sentinel`, `ToolRegistry`, `ModelAdapter`, and `EventLedger`.
#[derive(Debug)]
pub struct Orchestrator<A: ModelAdapter> {
    adapter: Arc<A>,
    sentinel: Sentinel,
    tools: ToolRegistry,
    compiler: PrefixCompiler,
    ledger: EventLedger,
    budget: BudgetBreaker,
    config: OrchestratorConfig,
    stop: StopSignal,
    progress: Option<ProgressHandle>,
    consent: Option<ConsentHandle>,
    command_authority: saydo_sentinel::CommandAuthority,
    command_verifier: saydo_sentinel::CommandVerifier,
    execution_gate: saydo_sentinel::ExecutionGate,
    drift_guard: Arc<PrefixDriftGuard>,
    drift_session_key: Option<String>,
    root_parent_seq: Option<u64>,
}

impl<A: ModelAdapter + 'static> Orchestrator<A> {
    /// Constructs a new `Orchestrator` from its composed deep modules.
    #[must_use]
    pub fn new(
        adapter: Arc<A>,
        sentinel: Sentinel,
        tools: ToolRegistry,
        frame: PrefixFrame,
        mut ledger: EventLedger,
        config: OrchestratorConfig,
    ) -> Self {
        let budget = BudgetBreaker::new(config.budget_limit);
        let session_id = uuid::Uuid::new_v4().to_string();
        let mut raw_key = [0_u8; 32];
        raw_key[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        raw_key[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        let key = saydo_sentinel::SessionKey::from_bytes(raw_key);
        let command_authority = saydo_sentinel::CommandAuthority::new(&session_id, key.clone());
        let command_verifier = saydo_sentinel::CommandVerifier::new(session_id, key);
        let mut execution_gate = saydo_sentinel::ExecutionGate::new(config.gate_config.clone());
        if let Some(taint_path) = ledger
            .path()
            .and_then(std::path::Path::parent)
            .map(|p| p.join("taint.json"))
        {
            let had_taint_history = ledger.has_taint_history();
            execution_gate = execution_gate.with_taint_path_history(taint_path, had_taint_history);
            if execution_gate.take_taint_initialized() {
                let _ = ledger.append(
                    "system",
                    None,
                    EventKind::TaintInitialized,
                    json!({
                        "initialized_by": "orchestrator",
                        "decision": "initialized",
                    }),
                );
            }
        }
        Self {
            adapter,
            sentinel,
            tools,
            compiler: PrefixCompiler::new(frame),
            ledger,
            budget,
            config,
            stop: StopSignal::default(),
            progress: None,
            consent: None,
            command_authority,
            command_verifier,
            execution_gate,
            drift_guard: Arc::new(PrefixDriftGuard::new()),
            drift_session_key: None,
            root_parent_seq: None,
        }
    }

    /// Attaches a session-scoped `PrefixDriftGuard` (e.g., keyed by folder and channel on
    /// `AppState`) so prompt-prefix changes across chat messages are detected.
    #[must_use]
    pub fn with_drift_guard(
        mut self,
        guard: Arc<PrefixDriftGuard>,
        session_key: impl Into<String>,
    ) -> Self {
        self.drift_guard = guard;
        self.drift_session_key = Some(session_key.into());
        self
    }

    fn with_root_parent_seq(mut self, seq: Option<u64>) -> Self {
        self.root_parent_seq = seq;
        self
    }

    /// Lets a person allow a destructive command once, while the turn waits. Without a sink
    /// (the command line, a Routine) such a command is refused, and the refusal names the
    /// prefix to allow under Settings, Safety.
    #[must_use]
    pub fn with_consent(mut self, sink: ConsentSink) -> Self {
        self.consent = Some(ConsentHandle(sink));
        self
    }

    /// Attaches a sink receiving live thinking and tool execution updates for this run and any forked workers.
    #[must_use]
    pub fn with_progress(mut self, sink: ProgressSink) -> Self {
        self.progress = Some(ProgressHandle(sink));
        self
    }

    fn emit_progress(&self, kind: &str, actor: &str, summary: impl Into<String>, ok: Option<bool>) {
        self.emit_progress_detail(kind, actor, summary, ok, None);
    }

    fn emit_progress_detail(
        &self,
        kind: &str,
        actor: &str,
        summary: impl Into<String>,
        ok: Option<bool>,
        detail: Option<String>,
    ) {
        if let Some(handle) = &self.progress {
            (handle.0)(LiveProgressEvent {
                kind: kind.to_owned(),
                actor: actor.to_owned(),
                // The same scrub as the receipt: a step never shows a secret.
                summary: self.sentinel.scrub_observation(&summary.into()),
                ok,
                detail: detail.map(|d| self.sentinel.scrub_observation(&d)),
                timestamp_ms: Utc::now().timestamp_millis(),
            });
        }
    }

    /// A sink that shows the text the model is writing as a `"draft"` step of `actor`, or
    /// `None` when nobody watches.
    fn draft_sink(&self, actor: &str) -> Option<saydo_gemini::DraftSink> {
        let handle = self.progress.clone()?;
        let (actor, sentinel) = (actor.to_owned(), self.sentinel.clone());
        Some(Arc::new(move |text: &str| {
            (handle.0)(LiveProgressEvent {
                kind: "draft".to_owned(),
                actor: actor.clone(),
                summary: sentinel.scrub_observation(text),
                ok: None,
                detail: None,
                timestamp_ms: Utc::now().timestamp_millis(),
            });
        }))
    }

    /// A sink that shows a short live status line (e.g. reasoning progress) as a `"thinking"`
    /// step of `actor`, or `None` when nobody watches.
    fn status_sink(&self, actor: &str) -> Option<saydo_gemini::StatusSink> {
        let handle = self.progress.clone()?;
        let (actor, sentinel) = (actor.to_owned(), self.sentinel.clone());
        Some(Arc::new(move |text: &str| {
            (handle.0)(LiveProgressEvent {
                kind: "thinking".to_owned(),
                actor: actor.clone(),
                summary: sentinel.scrub_observation(text),
                ok: None,
                detail: None,
                timestamp_ms: Utc::now().timestamp_millis(),
            });
        }))
    }

    /// Calls the model, passing its text on as drafts and live status lines while it runs when
    /// someone watches.
    async fn generate_live(
        &self,
        actor: &str,
        request: &ModelRequest,
    ) -> Result<saydo_gemini::ModelResponse, saydo_gemini::ProviderError> {
        match (self.draft_sink(actor), self.status_sink(actor)) {
            (Some(draft), Some(status)) => {
                saydo_gemini::with_status_sink(
                    status,
                    saydo_gemini::with_draft_sink(draft, self.adapter.generate(request)),
                )
                .await
            }
            _ => self.adapter.generate(request).await,
        }
    }

    /// Makes this orchestrator, and every worker it forks, stop when `stop` fires.
    /// ponytail: an advisor consult or a peer review in flight is not cut off; the stop waits
    /// for that one call. Wrap `one_shot` the same way if that wait is ever too long.
    #[must_use]
    pub fn with_stop(mut self, stop: StopSignal) -> Self {
        self.stop = stop;
        self
    }

    /// Exposes the read-only `EventLedger`.
    #[must_use]
    pub const fn ledger(&self) -> &EventLedger {
        &self.ledger
    }

    /// Exposes the mutable `EventLedger` for verification or external events.
    pub fn ledger_mut(&mut self) -> &mut EventLedger {
        &mut self.ledger
    }

    /// Exposes the `PrefixFrame` pinned by this orchestrator.
    #[must_use]
    pub fn prefix_frame(&self) -> &PrefixFrame {
        self.compiler.frame()
    }

    /// Exposes the `BudgetBreaker`.
    #[must_use]
    pub const fn budget(&self) -> &BudgetBreaker {
        &self.budget
    }

    /// Exposes the `Sentinel`.
    #[must_use]
    pub const fn sentinel(&self) -> &Sentinel {
        &self.sentinel
    }

    /// Exposes the mutable `Sentinel` (for example to apply per-agent write path restrictions).
    pub fn sentinel_mut(&mut self) -> &mut Sentinel {
        &mut self.sentinel
    }

    /// Exposes the `ToolRegistry`.
    #[must_use]
    pub const fn tools(&self) -> &ToolRegistry {
        &self.tools
    }

    /// Executes a `TaskSpec` with automatic Tri-Element escalation, cache-preserving steering,
    /// Sentinel enforcement, BudgetBreaker checks, and hash-chained ledger logging.
    ///
    /// Every tool schema is declared on every turn so the declared set never changes mid-task.
    /// Tool output is clipped before it enters the prompt, and old tool output is dropped once
    /// the history passes `compact_after_chars`. The last permitted turn runs without tools so
    /// the model has to answer.
    pub async fn run_task(&mut self, task: &TaskSpec) -> Result<TaskOutcome, OrchestratorError> {
        let actor = self.config.actor_name.clone();
        let start_entry = self.ledger.append(
            &actor,
            self.root_parent_seq,
            EventKind::TaskStarted,
            scrub_json(
                &self.sentinel,
                json!({
                    "task_id": task.id,
                    "prompt": task.prompt,
                    "lineage": task.lineage,
                    "prefix_fingerprint": self.compiler.frame().fingerprint,
                }),
            ),
        )?;
        let parent = Some(start_entry.seq);

        let mut router = TriElementRouter::for_task(task);
        let mut turns: Vec<Message> = task
            .prior_turns
            .iter()
            .map(|turn| {
                let role = if turn.from_user {
                    Role::User
                } else {
                    Role::Model
                };
                Message::text(role, turn.text.clone())
            })
            .collect();
        turns.push(Message::text(Role::User, opening_message(task)));

        let mut steering: Vec<SystemSteering> = Vec::new();
        let advisor_on = self.config.advisor != AdvisorMode::Off;
        let include_ui_crew = task_mentions_ui_or_crew(task);
        let mut schemas: Vec<ToolSchema> = self
            .tools
            .all_schemas()
            .into_iter()
            .filter(|s| include_ui_crew || !is_ui_crew_tool(&s.name))
            .collect();
        if advisor_on {
            schemas.push(advisor_schema());
        }

        let mut outcome = TaskOutcome {
            task_id: task.id.clone(),
            prefix_fingerprint: self.compiler.frame().fingerprint.clone(),
            status: TaskStatus::MaxTurns,
            ..TaskOutcome::default()
        };
        let mut distinct_tools: BTreeSet<String> = BTreeSet::new();
        let mut last_io_fingerprint: Option<u64> = None;
        let mut prev_io_fingerprint: Option<u64> = None;
        let mut identical_io_streak = 0_usize;
        let mut oscillation_streak = 0_usize;
        let mut observe_only_streak = 0_usize;
        let mut typed_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        let mut edited_since_verify = false;
        let mut nudged_verify = false;
        let mut nudged_plan_only = false;
        let mut warned_runway = false;
        let mut malformed_tool_retries = 0_usize;
        // Cost of the most expensive model turn so far, for sizing the reserve.
        let mut largest_turn_usd = 0.0_f64;
        let mut largest_turn_tokens = 0_u64;

        'turns: for turn_idx in 0..task.max_turns {
            if self.stop.is_stopped() {
                outcome.status = TaskStatus::Stopped;
                break;
            }
            if let Err(err) = self.budget.check_can_proceed(&actor) {
                self.ledger.append(
                    &actor,
                    parent,
                    EventKind::BudgetHalted,
                    json!({ "reason": err.to_string() }),
                )?;
                return Err(OrchestratorError::Core(err));
            }

            let before_chars = history_chars(&turns);
            if before_chars > self.config.compact_after_chars {
                let saved = compact_history(&mut turns, self.config.keep_recent_messages);
                if saved > 0 {
                    outcome.saved_prompt_chars += saved;
                    outcome.prefix_drift_count = outcome.prefix_drift_count.saturating_add(1);
                    self.ledger.append(
                        &actor,
                        parent,
                        EventKind::ContextCompacted,
                        json!({ "history_chars": before_chars, "saved_chars": saved }),
                    )?;
                }
            }

            let last_turn = turn_idx + 1 == task.max_turns;
            // The reserve covers USD and tokens. It is a share of the limit or, when turns are
            // expensive, one and a half times the largest turn so far, whichever is more.
            // ponytail: a turn more than 1.5 times larger than any before it can still trip the
            // breaker; estimate the next prompt's size if that shows up in ledgers.
            let limit = self.config.budget_limit;
            let share = self.config.final_answer_reserve;
            let reserve_usd = (limit.max_usd * share).max(1.5 * largest_turn_usd);
            let reserve_tokens = ((limit.max_total_tokens as f64 * share) as u64)
                .max(largest_turn_tokens.saturating_add(largest_turn_tokens / 2));
            // Left after `factor` reserves are set aside? (1: tool turn, 2: advisor consult.)
            let affordable = |budget: &BudgetBreaker, factor: u64| {
                let left = budget.snapshot();
                // An unlimited USD budget has an unlimited reserve as well, hence the first test.
                (left.remaining_usd.is_infinite()
                    || left.remaining_usd > factor as f64 * reserve_usd)
                    && left.remaining_tokens > factor.saturating_mul(reserve_tokens)
            };
            let budget_low = turn_idx > 0 && !affordable(&self.budget, 1);
            let tools_off = budget_low || (last_turn && turn_idx > 0);
            if tools_off {
                steering.push(SystemSteering {
                    reason: if budget_low {
                        "budget_low"
                    } else {
                        "final_turn"
                    }
                    .to_owned(),
                    directive: "Last turn: tools are off. Answer now with what you have and say \
                                what is unfinished."
                        .to_owned(),
                });
            } else if !warned_runway && turn_idx > 0 {
                let turns_left = task.max_turns.saturating_sub(turn_idx + 1);
                let tight_turns = task.max_turns >= 4 && turns_left <= 2;
                let tight_budget = !affordable(&self.budget, 2);
                if tight_turns || tight_budget {
                    warned_runway = true;
                    let directive = if tight_budget {
                        "Low runway: the spending limit reserve is nearly reached and tools will \
                         turn off on the next turn. Stop broad reading/searching and apply your \
                         pending file edits now."
                    } else {
                        "Low runway: only 1-2 tool turns remain before tools turn off. Stop broad \
                         reading/searching and apply your pending file edits now."
                    };
                    steering.push(SystemSteering {
                        reason: "low_runway".to_owned(),
                        directive: directive.to_owned(),
                    });
                }
            }

            let tier = router.current_tier();
            let snapshot = self.budget.snapshot();
            let mut compiled = self.compiler.compile(
                tier,
                task.choice
                    .effort
                    .unwrap_or_else(|| router.thinking_level()),
                &turns,
                &steering,
                schemas.clone(),
                &VolatileSuffix {
                    timestamp: Utc::now(),
                    budget_remaining_usd: snapshot.remaining_usd,
                    active_tier: tier,
                },
            );

            // The answer turn keeps the schemas, so the request prefix stays the same, and
            // switches tool calling off. A call that comes back anyway is not run (see below).
            compiled.request.tools_disabled = tools_off;
            // Set after compiling: a pin changes where the request goes, never the prefix.
            compiled.request.choice.clone_from(&task.choice);

            let drift_bytes = leading_prefix_bytes(&compiled.request);
            let drift_session = self.drift_session_key.as_deref().unwrap_or(&task.id);
            let drift = self.drift_guard.check(drift_session, &drift_bytes);
            if drift.drifted_from.is_some() {
                outcome.prefix_drift_count = outcome.prefix_drift_count.saturating_add(1);
            }

            let thinking_line = if tools_off {
                if budget_low {
                    format!(
                        "Wrapping up (spending limit reserve reached, turn {})…",
                        turn_idx + 1
                    )
                } else {
                    format!(
                        "Wrapping up (turn {}/{}, final answer)…",
                        turn_idx + 1,
                        task.max_turns
                    )
                }
            } else {
                format!("Thinking (turn {})…", turn_idx + 1)
            };
            self.emit_progress("thinking", &actor, thinking_line, None);

            let response = tokio::select! {
                biased;
                () = self.stop.stopped() => {
                    outcome.status = TaskStatus::Stopped;
                    break;
                }
                response = self.generate_live(&actor, &compiled.request) => response?,
            };
            outcome.turns_executed += 1;
            if !outcome.models.contains(&response.model_id) {
                outcome.models.push(response.model_id.clone());
            }
            outcome.tier_trajectory.push(tier);
            outcome.total_usage.add_assign(&response.usage);
            let turn_usd = response
                .usage
                .cost_usd(rates_for_model(&response.model_id, tier));
            outcome.total_cost_usd += turn_usd;
            largest_turn_usd = largest_turn_usd.max(turn_usd);
            largest_turn_tokens = largest_turn_tokens.max(response.usage.total_tokens());
            // The call is already paid for: keep its result even when it trips the breaker.
            let budget_trip = self
                .budget
                .record_cost(&actor, turn_usd, response.usage.total_tokens())
                .err();

            self.ledger.append(
                &actor,
                parent,
                EventKind::ModelCalled,
                json!({
                    "tier": tier,
                    "model_id": response.model_id,
                    "provider": task.choice.provider,
                    "prefix_fingerprint": compiled.prefix_fingerprint,
                    "prefix_drifted": drift.drifted_from.is_some(),
                    "cache_hit_ratio": response.usage.cache_hit_ratio(),
                    "usage": response.usage,
                    "text": self.sentinel.scrub_observation(&response.text),
                    "tool_calls": scrub_json(&self.sentinel, json!(response.tool_calls)),
                }),
            )?;

            turns.push(Message {
                role: Role::Model,
                text: response.text.clone(),
                tool_calls: response.tool_calls.clone(),
                tool_results: Vec::new(),
            });

            if !response.tool_calls.is_empty() && !response.text.trim().is_empty() {
                let thought: String = response.text.trim().chars().take(240).collect();
                self.emit_progress("thought", &actor, thought, None);
            }

            // With tools off, the text is the answer even when the model asks for a tool
            // anyway. That call is never run.
            if response.tool_calls.is_empty() || (tools_off && !response.text.trim().is_empty()) {
                // Recover when a BYOA CLI model emits a malformed or truncated `saydo_tool` JSON
                // block instead of silently marking the turn completed with unexecuted tool text.
                if response.tool_calls.is_empty()
                    && has_unparsed_saydo_tool_block(&response.text)
                    && malformed_tool_retries < 2
                    && !tools_off
                    && !last_turn
                    && budget_trip.is_none()
                {
                    malformed_tool_retries += 1;
                    self.emit_progress("thinking", &actor, "Retrying malformed tool call…", None);
                    let steer = SystemSteering {
                        reason: "malformed_tool_call".to_owned(),
                        directive: "Your previous reply contained a malformed or truncated `saydo_tool` JSON block that could not be parsed, so NO tool ran. Re-emit the tool call as valid JSON with top-level `\"name\"` and `\"arguments\"` (for files use `\"name\": \"fs\"` with `\"action\": \"write\"` or `\"edit\"`, and properly escape quotes/newlines inside string values)."
                            .to_owned(),
                    };
                    self.ledger.append(
                        &actor,
                        parent,
                        EventKind::SteeringInjected,
                        scrub_json(&self.sentinel, json!(steer)),
                    )?;
                    steering.push(steer);
                    continue 'turns;
                }
                // Don't treat a plan-only reply with no tool calls as Completed: nudge once,
                // and mark Incomplete if the model still stops without doing any work.
                if response.tool_calls.is_empty()
                    && !schemas.is_empty()
                    && distinct_tools.is_empty()
                    && looks_like_plan_only(&response.text)
                {
                    if !nudged_plan_only && !tools_off && !last_turn && budget_trip.is_none() {
                        nudged_plan_only = true;
                        let steer = SystemSteering {
                            reason: "plan_only".to_owned(),
                            directive: "You stated a plan without calling any tool. Execute the \
                                        plan now using your tools; do not stop until the work is \
                                        done or report why you are blocked."
                                .to_owned(),
                        };
                        self.ledger.append(
                            &actor,
                            parent,
                            EventKind::SteeringInjected,
                            scrub_json(&self.sentinel, json!(steer)),
                        )?;
                        steering.push(steer);
                        continue 'turns;
                    }
                    outcome.answer = response.text;
                    outcome.status = TaskStatus::Incomplete;
                    break;
                }
                // gitagent-style check: nudge once if files were edited with no verification run.
                let allowed_exec = self.sentinel.exec_allowlist();
                if response.tool_calls.is_empty()
                    && task.verify_after_edit
                    && edited_since_verify
                    && !nudged_verify
                    && !allowed_exec.is_empty()
                    && !tools_off
                    && !last_turn
                    && budget_trip.is_none()
                {
                    nudged_verify = true;
                    let prefixes = allowed_exec
                        .iter()
                        .map(|p| format!("`{p}`"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let steer = SystemSteering {
                        reason: "verify_after_edit".to_owned(),
                        directive: format!(
                            "You edited files without running a verification command afterward. \
                             Allowlisted shell prefixes: {prefixes}. Run a matching verification \
                             command with `shell` if one applies; do NOT try unallowed commands — \
                             if none applies, state that explicitly and report what changed."
                        ),
                    };
                    self.ledger.append(
                        &actor,
                        parent,
                        EventKind::SteeringInjected,
                        scrub_json(&self.sentinel, json!(steer)),
                    )?;
                    steering.push(steer);
                    continue 'turns;
                }
                outcome.answer = response.text;
                outcome.status = TaskStatus::Completed;
                if let Some(err) = budget_trip {
                    self.ledger.append(
                        &actor,
                        parent,
                        EventKind::BudgetHalted,
                        json!({ "reason": err.to_string(), "answer_kept": true }),
                    )?;
                }
                break;
            }
            if let Some(err) = budget_trip {
                self.ledger.append(
                    &actor,
                    parent,
                    EventKind::BudgetHalted,
                    json!({ "reason": err.to_string(), "tier": tier }),
                )?;
                return Err(OrchestratorError::Core(err));
            }
            if last_turn || budget_low {
                outcome.answer = response.text;
                break;
            }

            let mut results = Vec::with_capacity(response.tool_calls.len());
            let mut had_errors = false;
            let mut signature_parts = Vec::new();
            let mut io_hasher = std::collections::hash_map::DefaultHasher::new();
            let distinct_before = distinct_tools.len();
            self.execution_gate.begin_batch();

            for call in &response.tool_calls {
                // Calls the model asked for but that have not started are not run after a stop.
                if self.stop.is_stopped() {
                    outcome.status = TaskStatus::Stopped;
                    break 'turns;
                }
                signature_parts.push(format!("{}:{}", call.name, call.arguments));
                self.emit_progress("action", &actor, describe_call_live(call), None);

                let mut result = if advisor_on && call.name == ADVISOR_TOOL {
                    let question = call
                        .arguments
                        .get("question")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let reply = if outcome.advisor_calls >= self.config.max_advisor_calls {
                        Err(
                            "ADVISOR_LIMIT: no consults left for this task; decide yourself."
                                .to_owned(),
                        )
                    } else if !affordable(&self.budget, 2) {
                        // The consult would eat the budget reserved for the final answer.
                        Err("ADVISOR_LIMIT: budget is low; decide yourself.".to_owned())
                    } else {
                        outcome.advisor_calls += 1;
                        match self
                            .consult_advisor(&actor, parent, task, &turns, question, "requested")
                            .await
                        {
                            Ok(shot) => {
                                outcome.total_usage.add_assign(&shot.usage);
                                outcome.total_cost_usd += shot.cost_usd;
                                Ok(shot.text)
                            }
                            Err(err) => Err(format!("ADVISOR_UNAVAILABLE: {err}")),
                        }
                    };
                    // A refused consult is not a tool failure and must not feed escalation.
                    let ok = reply.is_ok();
                    let (Ok(output) | Err(output)) = reply;
                    ToolResult {
                        call_id: call.id.clone(),
                        name: call.name.clone(),
                        ok,
                        output,
                        images: Vec::new(),
                    }
                } else {
                    distinct_tools.insert(call.name.clone());
                    let result = self
                        .dispatch_logged(&actor, parent, call, &mut outcome.receipts)
                        .await?;
                    had_errors |= !result.ok;
                    result
                };

                let (bounded, cut, spilled) = self.bound_tool_output(call, &result.output);
                outcome.saved_prompt_chars += cut;
                if spilled {
                    outcome.spilled_outputs += 1;
                }
                result.output = bounded;
                {
                    use std::hash::Hash;
                    call.name.hash(&mut io_hasher);
                    call.arguments.to_string().hash(&mut io_hasher);
                    result.ok.hash(&mut io_hasher);
                    result.output.hash(&mut io_hasher);
                }
                if result.ok {
                    let action = call.arguments.get("action").and_then(Value::as_str);
                    if call.name == "fs" && matches!(action, Some("write" | "edit")) {
                        edited_since_verify = true;
                    } else if call.name == "shell" && action == Some("exec") {
                        edited_since_verify = false;
                    }
                }
                let failure_detail = (!result.ok).then(|| summarize_failure(&result.output));
                self.emit_progress_detail(
                    "action_done",
                    &actor,
                    describe_call(call, result.ok),
                    Some(result.ok),
                    failure_detail.clone(),
                );
                if outcome.tool_events.len() < MAX_TOOL_EVENTS {
                    let event_summary = match &failure_detail {
                        Some(detail) => format!(
                            "{} — {detail}",
                            describe_call(call, false).trim_end_matches(" failed")
                        ),
                        None => describe_call(call, true),
                    };
                    outcome
                        .tool_events
                        .push(self.sentinel.scrub_observation(&event_summary));
                }
                results.push(result);
            }

            // Dual-threshold batch guard: if parallel tool outputs together exceed the turn
            // budget, spill the largest remaining spillable outputs to `.saydo/dumps/`.
            let (batch_saved, batch_spilled) =
                self.enforce_turn_output_budget(&response.tool_calls, &mut results);
            outcome.saved_prompt_chars += batch_saved;
            outcome.spilled_outputs += batch_spilled;

            turns.push(Message {
                role: Role::Tool,
                text: String::new(),
                tool_calls: Vec::new(),
                tool_results: results,
            });

            // Direct desktop control completes immediately without burning a second model turn
            // unless an action failed or the model explicitly requested continuation (`done: false`).
            if !had_errors
                && !self.stop.is_stopped()
                && is_direct_computer_control_done(&response.tool_calls)
            {
                let fallback_answer = turns
                    .last()
                    .map(|m| {
                        m.tool_results
                            .iter()
                            .map(|r| r.output.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let pre = response.text.trim();
                outcome.answer = if pre.is_empty() {
                    fallback_answer
                } else {
                    pre.to_owned()
                };
                outcome.status = TaskStatus::Completed;
                break 'turns;
            }

            // A turn that only asked the advisor is neither a clean tool turn nor an error:
            // it must not de-escalate the router or reset its error streak.
            if advisor_on && response.tool_calls.iter().all(|c| c.name == ADVISOR_TOOL) {
                continue;
            }

            // Loop detector: repeated identical calls, A<->B oscillation, observe-only streaks,
            // and repeated identical desktop text typing.
            let io_fp = {
                use std::hash::Hasher;
                io_hasher.finish()
            };
            if last_io_fingerprint == Some(io_fp) {
                identical_io_streak = identical_io_streak.saturating_add(1);
                oscillation_streak = 0;
            } else if prev_io_fingerprint == Some(io_fp) && last_io_fingerprint.is_some() {
                oscillation_streak = oscillation_streak.saturating_add(1);
                prev_io_fingerprint = last_io_fingerprint;
                last_io_fingerprint = Some(io_fp);
                identical_io_streak = 1;
            } else {
                prev_io_fingerprint = last_io_fingerprint;
                last_io_fingerprint = Some(io_fp);
                identical_io_streak = 1;
                oscillation_streak = 0;
            }
            let repeated_io = identical_io_streak >= 3;
            if repeated_io {
                identical_io_streak = 0;
            }
            let oscillating = oscillation_streak >= 2;
            if oscillating {
                oscillation_streak = 0;
            }

            let all_desktop_observe = !response.tool_calls.is_empty()
                && response.tool_calls.iter().all(|c| {
                    c.name == "computer"
                        && matches!(
                            c.arguments.get("action").and_then(Value::as_str),
                            Some(
                                "screenshot" | "snapshot" | "windows" | "controls" | "screen_info"
                            )
                        )
                });
            if all_desktop_observe {
                observe_only_streak = observe_only_streak.saturating_add(1);
            } else {
                observe_only_streak = 0;
            }
            let observe_stuck = observe_only_streak >= 3;
            if observe_stuck {
                observe_only_streak = 0;
            }

            let mut retype_stuck = false;
            for call in &response.tool_calls {
                if call.name == "computer"
                    && matches!(
                        call.arguments.get("action").and_then(Value::as_str),
                        Some("type_text" | "type_element")
                    )
                    && let Some(text) = call.arguments.get("text").and_then(Value::as_str)
                {
                    let key = text.trim().to_ascii_lowercase();
                    if key.chars().count() >= 8 {
                        let count = typed_counts.entry(key).or_insert(0);
                        *count = count.saturating_add(1);
                        if *count >= 3 {
                            retype_stuck = true;
                            *count = 0;
                        }
                    }
                }
            }

            // Signal complexity once, on the turn the threshold is crossed, so a task that
            // legitimately uses many tools does not bounce back to Carbon after every recovery.
            let threshold = self.config.complex_schema_threshold;
            let crossed = distinct_before < threshold && distinct_tools.len() >= threshold;
            let Some(transition) =
                router.observe_turn(had_errors, Some(signature_parts.join("|")), crossed)
            else {
                let loop_directive = if repeated_io {
                    Some((
                        "loop_detected",
                        "You repeated the same tool call and got the same output 3 times. Change your approach instead of repeating it.",
                    ))
                } else if oscillating {
                    Some((
                        "oscillation_detected",
                        "You are alternating between the same two tool steps without making progress. Break the cycle by trying a different control, shortcut, or reporting what is blocking you.",
                    ))
                } else if observe_stuck {
                    Some((
                        "observe_loop_detected",
                        "You observed the screen 3 turns in a row without acting. Click a visible target, use `controls` / keyboard navigation, or report what is missing.",
                    ))
                } else if retype_stuck {
                    Some((
                        "retype_loop_detected",
                        "You typed the same text 3 times. The field may auto-format, truncate, or lack focus — inspect the field's actual state instead of retyping it.",
                    ))
                } else {
                    None
                };
                if let Some((reason, directive)) = loop_directive {
                    let steer = SystemSteering {
                        reason: reason.to_owned(),
                        directive: directive.to_owned(),
                    };
                    self.ledger.append(
                        &actor,
                        parent,
                        EventKind::SteeringInjected,
                        json!(steer),
                    )?;
                    steering.push(steer);
                }
                continue;
            };

            let stuck = transition.to == ElementTier::Neon && transition.from != ElementTier::Neon;
            let advice = if self.config.advisor == AdvisorMode::Auto
                && stuck
                && outcome.advisor_calls < self.config.max_advisor_calls
                && turn_idx + 2 < task.max_turns
                && affordable(&self.budget, 2)
            {
                outcome.advisor_calls += 1;
                self.consult_advisor(&actor, parent, task, &turns, "", &transition.reason)
                    .await
                    .ok()
            } else {
                None
            };

            let steer = if let Some(shot) = advice {
                // One Neon consult instead of running every remaining turn on Neon.
                // A loop caught on Hydrogen still moves up one step, to Carbon.
                router.hold_at(transition.from.max(ElementTier::Carbon));
                outcome.total_usage.add_assign(&shot.usage);
                outcome.total_cost_usd += shot.cost_usd;
                SystemSteering {
                    reason: "advisor_consulted".to_owned(),
                    // Steering is resent on every later turn: keep the advice short.
                    directive: format!(
                        "Advisor ({}) says: {}",
                        self.config.advisor_tier,
                        clip_middle(&shot.text, 1_500).0
                    ),
                }
            } else {
                self.ledger.append(
                    &actor,
                    parent,
                    EventKind::TierEscalated,
                    json!({
                        "from": transition.from,
                        "to": transition.to,
                        "reason": transition.reason,
                    }),
                )?;
                SystemSteering {
                    reason: transition.reason,
                    directive: transition.steering_directive,
                }
            };
            self.ledger
                .append(&actor, parent, EventKind::SteeringInjected, json!(steer))?;
            steering.push(steer);
        }

        if outcome.status == TaskStatus::Stopped {
            STOPPED_ANSWER.clone_into(&mut outcome.answer);
        } else if outcome.answer.is_empty() {
            outcome.answer = if outcome.status == TaskStatus::Completed {
                "The model returned an empty answer.".to_owned()
            } else {
                "Task reached max_turns limit without a final text response.".to_owned()
            };
        }

        // The answer is shown as soon as it exists; a review or other workers may still run.
        if outcome.status == TaskStatus::Completed {
            self.emit_progress("answer", &actor, outcome.answer.as_str(), None);
        }

        let completed = self.ledger.append(
            &actor,
            parent,
            EventKind::TaskCompleted,
            json!({
                "task_id": task.id,
                "answer": self.sentinel.scrub_observation(&outcome.answer),
                "status": outcome.status,
                "turns_executed": outcome.turns_executed,
                "total_cost_usd": outcome.total_cost_usd,
                "advisor_calls": outcome.advisor_calls,
                "saved_prompt_chars": outcome.saved_prompt_chars,
                "prefix_drift_count": outcome.prefix_drift_count,
                "spilled_outputs": outcome.spilled_outputs,
            }),
        )?;
        outcome.last_ledger_seq = Some(completed.seq);
        Ok(outcome)
    }

    /// Dispatches one tool call and writes the matching ledger events. A denied or failed call
    /// comes back as a `ToolResult` with `ok = false` so the model can read why.
    /// Holds a destructive command until the person allows it, then runs it once under a
    /// grant of exactly that command. Stop, a decline, or nobody to ask refuses it; the model
    /// reads why and cannot answer for the person.
    fn flush_taint_events(
        &mut self,
        actor: &str,
        parent: Option<u64>,
    ) -> Result<(), OrchestratorError> {
        for ev in self.execution_gate.take_taint_events() {
            let kind = match ev.kind {
                saydo_sentinel::TaintAuditKind::Set => EventKind::TaintSet,
                saydo_sentinel::TaintAuditKind::Blocked => EventKind::TaintBlocked,
                saydo_sentinel::TaintAuditKind::Allowed => EventKind::TaintAllowed,
                saydo_sentinel::TaintAuditKind::Cleared => EventKind::TaintCleared,
            };
            let scrubbed_reason = self.sentinel.scrub_observation(&ev.reason);
            self.ledger.append(
                actor,
                parent,
                kind,
                json!({
                    "label": ev.label.as_str(),
                    "source_tool": ev.source_tool,
                    "sink": ev.sink,
                    "host": ev.host,
                    "decision": ev.decision,
                    "reason": scrubbed_reason,
                }),
            )?;
        }
        Ok(())
    }

    async fn ask_consent(
        &mut self,
        actor: &str,
        call: &ToolCall,
        what: String,
        command: String,
    ) -> Result<(ToolResult, Option<Value>), ToolError> {
        let is_taint = what.starts_with("taint:");
        let action_label = if is_taint {
            what.as_str()
        } else {
            match call.name.as_str() {
                "computer" => "computer.control",
                "agents" => "agents.update",
                _ => "shell.exec",
            }
        };
        let refused = |reason: String| {
            Err(ToolError::Sentinel(SentinelError::CapabilityDenied {
                action: action_label.to_owned(),
                reason,
            }))
        };
        let Some(consent) = &self.consent else {
            let reason = if is_taint {
                format!(
                    "This cell read untrusted data, so sending via `{command}` ({what}) is blocked until you approve it or clear taint."
                )
            } else {
                match call.name.as_str() {
                    "computer" => format!(
                        "`{what}` requires human confirmation, and nobody is here to allow \
                         it (`{command}`)"
                    ),
                    "agents" => format!(
                        "`{what}` widens an agent's write limits, and nobody is here to allow \
                         it (`{command}`)"
                    ),
                    _ => format!(
                        "`{what}` deletes, replaces or ends something, and nobody is here to allow \
                         it; allow `{command}` under Settings, Safety"
                    ),
                }
            };
            return refused(reason);
        };
        self.emit_progress(
            "consent",
            actor,
            if is_taint {
                format!("Tainted cell — waiting for your OK before sending: `{command}`")
            } else {
                format!("Waiting for your OK: `{command}` ({what})")
            },
            None,
        );
        let request = ConsentRequest {
            actor: actor.to_owned(),
            tool: call.name.clone(),
            what: what.clone(),
            command: command.clone(),
        };
        let allowed = tokio::select! {
            allowed = (consent.0)(request) => allowed,
            () = self.stop.stopped() => false,
        };
        if self.stop.is_stopped() {
            return refused(format!("stopped before you answered for `{command}`"));
        }
        if !allowed {
            return refused(if is_taint {
                format!("you did not approve tainted send `{command}` ({what})")
            } else {
                format!("you did not allow `{command}` ({what})")
            });
        }
        self.emit_progress("action", actor, describe_call_live(call), None);
        if is_taint {
            // Re-run taint evaluation with approved_taint=true so `secret` leaks stay blocked.
            match self.execution_gate.evaluate_with_vault(
                &call.name,
                &call.arguments,
                Some(self.sentinel.policy()),
                Some(self.sentinel.vault()),
                true,
            ) {
                saydo_sentinel::GateVerdict::Deny { reason, .. } => return refused(reason),
                saydo_sentinel::GateVerdict::NeedsConsent {
                    what: w,
                    command: c,
                } => {
                    return refused(format!(
                        "taint check still requires approval for `{c}` ({w})"
                    ));
                }
                saydo_sentinel::GateVerdict::Allow { .. } => {}
            }
        }
        let mut once = self.sentinel.clone();
        if !is_taint {
            match call.name.as_str() {
                "computer" => once.grant(CapabilityGrant::ComputerActionOnce { deed: command }),
                "agents" => {}
                _ => once.grant(CapabilityGrant::ExecPrefix { prefix: command }),
            }
        }
        let (result, receipt) =
            saydo_tools::with_consent_approved(self.dispatch_signed_call(call, Some(&once)))
                .await?;
        // The receipt (and with it the ledger) says that a person allowed this one call.
        let mut receipt = receipt.unwrap_or_else(|| json!({}));
        receipt["consent"] = json!("allowed_once");
        if is_taint {
            receipt["taint_approved"] = json!(true);
        } else {
            receipt["destructive_form"] = json!(what);
        }
        Ok((result, Some(receipt)))
    }

    async fn dispatch_signed_call(
        &mut self,
        call: &ToolCall,
        sentinel_override: Option<&Sentinel>,
    ) -> Result<(ToolResult, Option<Value>), ToolError> {
        let args_canonical =
            serde_json::to_string(&call.arguments).map_err(|err| ToolError::InvalidArgs {
                tool: call.name.clone(),
                reason: format!("failed to canonicalize tool arguments: {err}"),
            })?;
        let cap = self.command_authority.mint(&call.name, &args_canonical)?;
        let sentinel = sentinel_override.unwrap_or(&self.sentinel);
        saydo_tools::with_input_stop(
            self.stop.watch(),
            self.tools.dispatch_signed(
                call,
                &args_canonical,
                &cap,
                &mut self.command_verifier,
                sentinel,
            ),
        )
        .await
    }

    async fn dispatch_logged(
        &mut self,
        actor: &str,
        parent: Option<u64>,
        call: &ToolCall,
        receipts: &mut Vec<Value>,
    ) -> Result<ToolResult, OrchestratorError> {
        let dispatched = match self.execution_gate.evaluate_with_vault(
            &call.name,
            &call.arguments,
            Some(self.sentinel.policy()),
            Some(self.sentinel.vault()),
            false,
        ) {
            saydo_sentinel::GateVerdict::Deny { rule, reason } => {
                Err(ToolError::Sentinel(SentinelError::CapabilityDenied {
                    action: format!("{}:{rule}", call.name),
                    reason,
                }))
            }
            saydo_sentinel::GateVerdict::NeedsConsent { what, command } => {
                self.ask_consent(actor, call, what, command).await
            }
            saydo_sentinel::GateVerdict::Allow { .. } => {
                match self.dispatch_signed_call(call, None).await {
                    Err(ToolError::Sentinel(SentinelError::NeedsConsent { what, command })) => {
                        self.ask_consent(actor, call, what, command).await
                    }
                    other => other,
                }
            }
        };
        let mut receipt = None;
        let (kind, ok, output, images) = match dispatched {
            Ok((result, made)) => {
                receipt = made;
                self.execution_gate.record_completed_call_with_vault(
                    &call.name,
                    &call.arguments,
                    result.ok,
                    &result.output,
                    Some(self.sentinel.workspace_root()),
                    Some(self.sentinel.vault()),
                );
                self.flush_taint_events(actor, parent)?;
                self.ledger.append(
                    actor,
                    parent,
                    EventKind::ToolAuthorized,
                    json!({ "tool": call.name, "call_id": call.id }),
                )?;
                (
                    EventKind::ToolExecuted,
                    result.ok,
                    result.output,
                    result.images,
                )
            }
            Err(ToolError::Sentinel(err)) => {
                self.flush_taint_events(actor, parent)?;
                (
                    EventKind::ToolDenied,
                    false,
                    format!(
                        "SENTINEL_DENIED: {}",
                        self.sentinel.scrub_observation(&err.to_string())
                    ),
                    Vec::new(),
                )
            }
            Err(err) => {
                self.flush_taint_events(actor, parent)?;
                (
                    EventKind::ToolExecuted,
                    false,
                    format!(
                        "TOOL_ERROR: {}",
                        self.sentinel.scrub_observation(&err.to_string())
                    ),
                    Vec::new(),
                )
            }
        };

        let (logged, _) = clip_middle(&output, LEDGER_OUTPUT_CHARS);
        let logged = self.sentinel.scrub_observation(&logged);
        let payload = if matches!(kind, EventKind::ToolDenied) {
            json!({ "tool": call.name, "call_id": call.id, "reason": logged })
        } else {
            let mut payload = json!({
                "tool": call.name,
                "call_id": call.id,
                "ok": ok,
                "output": logged,
                "output_chars": output.chars().count(),
            });
            if let Some(receipt) = &receipt {
                payload["receipt"] = scrub_json(&self.sentinel, receipt.clone());
            }
            payload
        };
        let logged_at = self.ledger.append(actor, parent, kind, payload)?.seq;
        if let Some(mut receipt) = receipt
            && receipts.len() < MAX_TOOL_EVENTS
        {
            receipt["ledger_seq"] = json!(logged_at);
            receipts.push(receipt);
        }

        Ok(ToolResult {
            call_id: call.id.clone(),
            name: call.name.clone(),
            ok,
            output,
            images,
        })
    }

    /// One tool-less model call with its own small system prompt, charged to `budget_actor`.
    async fn one_shot(
        &mut self,
        budget_actor: &str,
        tier: ElementTier,
        choice: ModelChoice,
        system: &str,
        user_text: String,
    ) -> Result<OneShot, OrchestratorError> {
        self.budget.check_can_proceed(&self.config.actor_name)?;
        let frame = PrefixFrame::new(system, Vec::new(), Vec::new());
        let request = ModelRequest {
            tier,
            thinking_level: choice.effort.unwrap_or(ThinkingLevel::Medium),
            system_prefix: frame.render_system_prefix(),
            prefix_fingerprint: frame.fingerprint,
            messages: vec![Message::text(Role::User, user_text)],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice,
        };
        let response = self.adapter.generate(&request).await?;
        let cost_usd = response
            .usage
            .cost_usd(rates_for_model(&response.model_id, tier));
        // A trip here is reported by the caller's next `check_can_proceed`; the paid text is kept.
        self.budget
            .record_cost(budget_actor, cost_usd, response.usage.total_tokens())
            .ok();
        Ok(OneShot {
            text: response.text,
            usage: response.usage,
            cost_usd,
            model_id: response.model_id,
        })
    }

    /// Asks the Advisor tier one question about a compact brief (task, last eight messages,
    /// question) instead of replaying the whole history on the expensive tier.
    async fn consult_advisor(
        &mut self,
        actor: &str,
        parent: Option<u64>,
        task: &TaskSpec,
        turns: &[Message],
        question: &str,
        trigger: &str,
    ) -> Result<OneShot, OrchestratorError> {
        let tier = self.config.advisor_tier;
        let question = if question.trim().is_empty() {
            format!("The agent is stuck ({trigger}). What should it do next?")
        } else {
            clip_middle(question, 1_000).0
        };
        let brief = format!(
            "TASK:\n{}\n\nRECENT WORK (oldest first):\n{}\n\nQUESTION:\n{question}",
            clip_middle(&task.prompt, 2_000).0,
            render_recent(turns, 8, 600),
        );
        let brief_chars = brief.chars().count();
        // The consult goes to the agent's backend, the one known to work for it, but on the
        // advisor tier's model: a pinned model or effort belongs to the agent, not its advisor.
        let choice = ModelChoice {
            provider: task.choice.provider,
            ..ModelChoice::default()
        };
        let shot = self
            .one_shot(
                &format!("{actor}/advisor"),
                tier,
                choice,
                ADVISOR_SYSTEM,
                brief,
            )
            .await?;
        self.ledger.append(
            actor,
            parent,
            EventKind::AdvisorConsulted,
            json!({
                "tier": tier,
                "trigger": trigger,
                "question": self.sentinel.scrub_observation(&question),
                "advice": self.sentinel.scrub_observation(&shot.text),
                "brief_chars": brief_chars,
                "model_id": shot.model_id,
                "usage": shot.usage,
                "cost_usd": shot.cost_usd,
            }),
        )?;
        Ok(shot)
    }

    fn format_review_prompt(
        reviewer_focus: &str,
        task_prompt: &str,
        answer: &str,
        suffix: &str,
    ) -> String {
        format!(
            "REVIEWER FOCUS: {}\n\nTASK:\n{}\n\nANSWER UNDER REVIEW:\n{}{suffix}",
            clip_middle(reviewer_focus, 500).0,
            clip_middle(task_prompt, 4_000).0,
            clip_middle(answer, 8_000).0,
        )
    }

    fn finish_review(
        &mut self,
        reviewer: &str,
        notes: String,
        model_id: &str,
        usage: &TokenUsage,
        cost_usd: f64,
        with_tools: bool,
    ) -> Result<ReviewOutcome, OrchestratorError> {
        let verdict = notes
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default()
            .to_uppercase();
        // An empty review asks for nothing, so it must not trigger a paid revision.
        let approved =
            verdict.is_empty() || (verdict.contains("APPROVE") && !verdict.contains("REVISE"));
        let mut payload = json!({
            "approved": approved,
            "notes": notes,
            "model_id": model_id,
            "usage": usage,
            "cost_usd": cost_usd,
        });
        if with_tools {
            payload["with_tools"] = json!(true);
        }
        self.ledger
            .append(reviewer, None, EventKind::PeerReviewed, payload)?;
        Ok(ReviewOutcome {
            approved,
            notes,
            cost_usd,
        })
    }

    /// Peer review: one Carbon call that reads a finished answer and replies APPROVE or REVISE
    /// with short notes. The reviewer sees the task and the answer only, never the work history.
    /// `choice` is the reviewer's own backend, model and effort.
    pub async fn review_answer(
        &mut self,
        reviewer: &str,
        choice: &ModelChoice,
        reviewer_focus: &str,
        task_prompt: &str,
        answer: &str,
    ) -> Result<ReviewOutcome, OrchestratorError> {
        let user_text = Self::format_review_prompt(reviewer_focus, task_prompt, answer, "");
        self.emit_progress("thinking", reviewer, "Reviewing the answer…", None);
        let shot = self
            .one_shot(
                reviewer,
                ElementTier::Carbon,
                choice.clone(),
                REVIEWER_SYSTEM,
                user_text,
            )
            .await?;
        self.finish_review(
            reviewer,
            shot.text,
            &shot.model_id,
            &shot.usage,
            shot.cost_usd,
            false,
        )
    }

    /// Peer review with read-only workspace tools (`fs`, `vcs`) and a summary of changed files
    /// from `receipts`, so the reviewer can inspect actual code rather than only the answer text.
    pub async fn review_answer_with_tools(
        &mut self,
        reviewer: &str,
        choice: &ModelChoice,
        reviewer_focus: &str,
        task_prompt: &str,
        answer: &str,
        receipts: &[Value],
    ) -> Result<ReviewOutcome, OrchestratorError> {
        let mut changed_lines = Vec::new();
        for receipt in receipts.iter().take(24) {
            let path = receipt
                .get("path")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(p) = path {
                let mut line = format!("- {p}");
                if let Some(diff) = receipt
                    .get("diff")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    let (snippet, _) = clip_middle(diff, 600);
                    line.push_str(&format!("\n{snippet}"));
                }
                changed_lines.push(line);
            }
        }
        let files_section = if changed_lines.is_empty() {
            String::new()
        } else {
            format!("\n\nFILES CHANGED:\n{}", changed_lines.join("\n"))
        };
        let suffix = format!(
            "{files_section}\n\n\
             Use read-only file tools (`fs` read/list/search, `vcs` diff/status) to inspect the \
             actual files if needed. Start your final reply with APPROVE or REVISE on the first line."
        );
        let prompt = Self::format_review_prompt(reviewer_focus, task_prompt, answer, &suffix);

        let read_only_sentinel = self.sentinel.read_only();
        let all_schemas: Vec<ToolSchema> = self
            .tools
            .all_schemas()
            .into_iter()
            .filter(|s| matches!(s.name.as_str(), "fs" | "vcs"))
            .collect();
        if all_schemas.is_empty() {
            return self
                .review_answer(
                    reviewer,
                    choice,
                    reviewer_focus,
                    task_prompt,
                    &format!("{answer}{files_section}"),
                )
                .await;
        }

        self.emit_progress(
            "thinking",
            reviewer,
            "Reviewing the answer and files…",
            None,
        );
        let frame = PrefixFrame::new(REVIEWER_SYSTEM, Vec::new(), Vec::new());
        let mut messages = vec![Message::text(Role::User, prompt)];
        let mut total_usage = TokenUsage::default();
        let mut total_cost_usd = 0.0_f64;
        let mut last_model_id = String::new();
        let mut final_text = String::new();
        const MAX_REVIEW_TURNS: usize = 6;

        for turn in 0..MAX_REVIEW_TURNS {
            if self.stop.is_stopped() {
                break;
            }
            self.budget.check_can_proceed(&self.config.actor_name)?;
            let last_turn = turn + 1 == MAX_REVIEW_TURNS;
            let request = ModelRequest {
                tier: ElementTier::Carbon,
                thinking_level: choice.effort.unwrap_or(ThinkingLevel::Medium),
                system_prefix: frame.render_system_prefix(),
                prefix_fingerprint: frame.fingerprint.clone(),
                messages: messages.clone(),
                hydrated_tools: if last_turn {
                    Vec::new()
                } else {
                    all_schemas.clone()
                },
                tools_disabled: last_turn,
                choice: choice.clone(),
            };
            let response = tokio::select! {
                res = self.adapter.generate(&request) => res?,
                () = self.stop.stopped() => break,
            };
            let cost_usd = response
                .usage
                .cost_usd(rates_for_model(&response.model_id, ElementTier::Carbon));
            total_usage.add_assign(&response.usage);
            total_cost_usd += cost_usd;
            last_model_id = response.model_id.clone();
            self.budget
                .record_cost(reviewer, cost_usd, response.usage.total_tokens())
                .ok();

            if response.tool_calls.is_empty() || last_turn {
                final_text = response.text;
                break;
            }

            messages.push(Message {
                role: Role::Model,
                text: response.text.clone(),
                tool_calls: response.tool_calls.clone(),
                tool_results: Vec::new(),
            });
            let mut results = Vec::with_capacity(response.tool_calls.len());
            for call in &response.tool_calls {
                if self.stop.is_stopped() {
                    break;
                }
                if !matches!(call.name.as_str(), "fs" | "vcs") {
                    let reason = format!(
                        "reviewer is read-only: tool `{}` is not permitted",
                        call.name
                    );
                    self.ledger.append(
                        reviewer,
                        None,
                        EventKind::ToolDenied,
                        json!({
                            "tool": call.name,
                            "call_id": call.id,
                            "reason": reason,
                            "review": true,
                        }),
                    )?;
                    results.push(ToolResult {
                        call_id: call.id.clone(),
                        name: call.name.clone(),
                        ok: false,
                        output: reason,
                        images: Vec::new(),
                    });
                    continue;
                }
                let dispatched = match self.execution_gate.evaluate_with_vault(
                    &call.name,
                    &call.arguments,
                    Some(read_only_sentinel.policy()),
                    Some(read_only_sentinel.vault()),
                    false,
                ) {
                    saydo_sentinel::GateVerdict::Deny { rule, reason } => {
                        Err(ToolError::Sentinel(SentinelError::CapabilityDenied {
                            action: format!("{}:{rule}", call.name),
                            reason,
                        }))
                    }
                    saydo_sentinel::GateVerdict::NeedsConsent { what, command } => {
                        Err(ToolError::Sentinel(SentinelError::CapabilityDenied {
                            action: call.name.clone(),
                            reason: format!(
                                "reviewer is read-only and cannot ask consent for `{command}` ({what})"
                            ),
                        }))
                    }
                    saydo_sentinel::GateVerdict::Allow { .. } => {
                        self.dispatch_signed_call(call, Some(&read_only_sentinel))
                            .await
                    }
                };
                let (kind, ok, output, images) = match dispatched {
                    Ok((res, _)) => {
                        self.execution_gate.record_completed_call_with_vault(
                            &call.name,
                            &call.arguments,
                            res.ok,
                            &res.output,
                            Some(read_only_sentinel.workspace_root()),
                            Some(read_only_sentinel.vault()),
                        );
                        self.flush_taint_events(reviewer, None)?;
                        self.ledger.append(
                            reviewer,
                            None,
                            EventKind::ToolAuthorized,
                            json!({
                                "tool": call.name,
                                "call_id": call.id,
                                "review": true,
                            }),
                        )?;
                        (EventKind::ToolExecuted, res.ok, res.output, res.images)
                    }
                    Err(ToolError::Sentinel(err)) => {
                        self.flush_taint_events(reviewer, None)?;
                        (
                            EventKind::ToolDenied,
                            false,
                            format!(
                                "SENTINEL_DENIED: {}",
                                read_only_sentinel.scrub_observation(&err.to_string())
                            ),
                            Vec::new(),
                        )
                    }
                    Err(err) => {
                        self.flush_taint_events(reviewer, None)?;
                        (
                            EventKind::ToolExecuted,
                            false,
                            format!(
                                "TOOL_ERROR: {}",
                                read_only_sentinel.scrub_observation(&err.to_string())
                            ),
                            Vec::new(),
                        )
                    }
                };
                let (logged, _) = clip_middle(&output, LEDGER_OUTPUT_CHARS);
                let logged = read_only_sentinel.scrub_observation(&logged);
                let payload = if matches!(kind, EventKind::ToolDenied) {
                    json!({
                        "tool": call.name,
                        "call_id": call.id,
                        "reason": logged,
                        "review": true,
                    })
                } else {
                    json!({
                        "tool": call.name,
                        "call_id": call.id,
                        "ok": ok,
                        "output": logged,
                        "output_chars": output.chars().count(),
                        "review": true,
                    })
                };
                self.ledger.append(reviewer, None, kind, payload)?;
                let (clipped_output, _) = clip_middle(&output, self.config.max_tool_output_chars);
                results.push(ToolResult {
                    call_id: call.id.clone(),
                    name: call.name.clone(),
                    ok,
                    output: clipped_output,
                    images,
                });
            }
            messages.push(Message {
                role: Role::Tool,
                text: String::new(),
                tool_calls: Vec::new(),
                tool_results: results,
            });
        }

        if self.stop.is_stopped() {
            return Ok(ReviewOutcome {
                approved: true,
                notes: String::new(),
                cost_usd: total_cost_usd,
            });
        }

        self.finish_review(
            reviewer,
            final_text,
            &last_model_id,
            &total_usage,
            total_cost_usd,
            true,
        )
    }

    /// Forks subagent tasks as `worker-1..n`. See `fork_named_workers`.
    pub async fn fork_workers(
        &mut self,
        parent_task_id: &str,
        subtasks: Vec<TaskSpec>,
    ) -> Result<ForkReport, OrchestratorError> {
        self.fork_named_workers(parent_task_id, subtasks, &[], &[])
            .await
    }

    /// Forks multiple subagent tasks concurrently across `tokio::task::JoinSet`,
    /// cloning the parent `PrefixFrame` verbatim so every worker hits Gemini 4's shared KV cache.
    ///
    /// `names[i]` is the ledger and budget actor of worker `i` (`worker-{i+1}` when absent).
    /// Each worker may spend at most `per_worker_budget`, and never more than an equal share of
    /// what the parent has left. A worker that fails is reported with `TaskStatus::Failed`; the
    /// other workers' results and every worker's spend are kept. Workers named in `read_only`
    /// run under a read-only Sentinel (advisors: no file writes, no commands).
    pub async fn fork_named_workers(
        &mut self,
        parent_task_id: &str,
        subtasks: Vec<TaskSpec>,
        names: &[String],
        read_only: &[String],
    ) -> Result<ForkReport, OrchestratorError> {
        self.fork_named_workers_scoped(
            parent_task_id,
            subtasks,
            names,
            read_only,
            &std::collections::HashMap::new(),
        )
        .await
    }

    /// Like [`Self::fork_named_workers`], additionally applying per-worker `allowed_write_paths`
    /// restrictions on each worker's `Sentinel` so agents cannot overwrite files owned by peers.
    pub async fn fork_named_workers_scoped(
        &mut self,
        parent_task_id: &str,
        subtasks: Vec<TaskSpec>,
        names: &[String],
        read_only: &[String],
        write_scopes: &std::collections::HashMap<String, Vec<String>>,
    ) -> Result<ForkReport, OrchestratorError> {
        self.budget.check_can_proceed(&self.config.actor_name)?;
        let parent_fp = self.compiler.frame().fingerprint.clone();
        let fork_event = self.ledger.append(
            &self.config.actor_name,
            None,
            EventKind::SubagentForked,
            json!({
                "parent_task_id": parent_task_id,
                "worker_count": subtasks.len(),
                "shared_prefix_fingerprint": parent_fp,
            }),
        )?;

        let mut worker_limit = self.config.per_worker_budget;
        // Each worker gets an equal share of what is left, in USD and in tokens.
        let left = self.budget.snapshot();
        let workers = subtasks.len().max(1);
        worker_limit.max_usd = worker_limit
            .max_usd
            .min(left.remaining_usd / workers as f64);
        worker_limit.max_total_tokens = worker_limit
            .max_total_tokens
            .min(left.remaining_tokens / workers as u64);

        let file_backed = self.ledger.path().is_some();
        let mut join_set = JoinSet::new();
        for (idx, mut subtask) in subtasks.into_iter().enumerate() {
            subtask.lineage.parent_task_id = Some(parent_task_id.to_owned());
            let worker_actor = names
                .get(idx)
                .cloned()
                .unwrap_or_else(|| format!("worker-{}", idx + 1));
            let adapter = Arc::clone(&self.adapter);
            let mut sentinel = if read_only.contains(&worker_actor) {
                self.sentinel.read_only()
            } else {
                self.sentinel.clone()
            };
            if let Some(paths) = write_scopes.get(&worker_actor)
                && !paths.is_empty()
            {
                sentinel.restrict_write_paths(paths.clone());
            }
            let tools = self.tools.clone();
            let shared_frame = self.compiler.frame().clone();
            let mut worker_cfg = self.config.clone();
            worker_cfg.actor_name = worker_actor.clone();
            worker_cfg.budget_limit = worker_limit;
            let worker_ledger = self.ledger.fork_handle();
            let stop = self.stop.clone();
            let progress = self.progress.clone();
            let consent = self.consent.clone();
            let drift_guard = Arc::clone(&self.drift_guard);
            let worker_drift_key = match &self.drift_session_key {
                Some(parent_key) => format!("{parent_key}:{worker_actor}"),
                None => format!(
                    "{}:{worker_actor}",
                    self.sentinel.workspace_root().display()
                ),
            };
            let fork_seq = fork_event.seq;

            join_set.spawn(async move {
                let mut worker = Orchestrator::new(
                    adapter,
                    sentinel,
                    tools,
                    shared_frame,
                    worker_ledger,
                    worker_cfg,
                )
                .with_drift_guard(drift_guard, worker_drift_key)
                .with_root_parent_seq(Some(fork_seq))
                .with_stop(stop);
                if let Some(handle) = progress {
                    worker = worker.with_progress(handle.0);
                }
                if let Some(handle) = consent {
                    worker = worker.with_consent(handle.0);
                }
                let result =
                    saydo_tools::with_tool_actor(worker_actor.clone(), worker.run_task(&subtask))
                        .await;
                let spent = worker.budget().snapshot();
                let entries = if file_backed {
                    Vec::new()
                } else {
                    worker.ledger().entries().to_vec()
                };
                (
                    idx,
                    worker_actor,
                    subtask.id,
                    result,
                    entries,
                    spent.total_usd,
                    spent.total_tokens,
                )
            });
        }

        let mut collected = Vec::new();
        // A worker that crashed is reported only after the others' spend and events are kept.
        let mut crashed = None;
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok(done) => collected.push(done),
                Err(e) => crashed = Some(OrchestratorError::WorkerJoin(e.to_string())),
            }
        }
        collected.sort_by_key(|item| item.0);
        if file_backed {
            self.ledger.sync()?;
        }

        let mut worker_outcomes = Vec::with_capacity(collected.len());
        let mut combined_cost_usd = 0.0;
        let mut shared_prefix_verified = true;
        let mut budget_trip = None;

        for (_, worker_actor, task_id, result, entries, spent_usd, spent_tokens) in collected {
            combined_cost_usd += spent_usd;
            // Spend is recorded as the worker priced it (turn by turn, tier by tier).
            if let Err(err) = self
                .budget
                .record_cost(&worker_actor, spent_usd, spent_tokens)
            {
                budget_trip.get_or_insert(err);
            }

            if !file_backed {
                for entry in entries {
                    if !matches!(entry.kind, EventKind::TaskStarted) {
                        self.ledger.append_at(
                            &worker_actor,
                            Some(fork_event.seq),
                            entry.kind,
                            entry.payload,
                            entry.timestamp,
                        )?;
                    }
                }
            }

            let outcome = match result {
                Ok(outcome) => outcome,
                Err(err) => {
                    let reason = self.sentinel.scrub_observation(&err.to_string());
                    self.ledger.append(
                        &worker_actor,
                        Some(fork_event.seq),
                        EventKind::TaskCompleted,
                        json!({ "task_id": task_id, "status": TaskStatus::Failed, "answer": reason }),
                    )?;
                    TaskOutcome {
                        task_id,
                        answer: format!("Worker failed: {reason}"),
                        prefix_fingerprint: parent_fp.clone(),
                        total_cost_usd: spent_usd,
                        status: TaskStatus::Failed,
                        ..TaskOutcome::default()
                    }
                }
            };
            if outcome.prefix_fingerprint != parent_fp {
                shared_prefix_verified = false;
            }
            worker_outcomes.push(outcome);
        }
        if let Some(err) = crashed {
            return Err(err);
        }

        if let Some(err) = budget_trip {
            self.ledger.append(
                &self.config.actor_name,
                Some(fork_event.seq),
                EventKind::BudgetHalted,
                json!({ "reason": err.to_string(), "results_kept": true }),
            )?;
        }

        Ok(ForkReport {
            parent_task_id: parent_task_id.to_owned(),
            parent_prefix_fingerprint: parent_fp,
            shared_prefix_verified,
            worker_outcomes,
            combined_cost_usd,
        })
    }

    /// Bounds a single tool output before it enters prompt history: spills oversized non-`fs`
    /// outputs atomically to `.saydo/dumps/` with a compact schema/preview, or clips `fs`/exempt
    /// outputs in the middle.
    fn bound_tool_output(&self, call: &ToolCall, output: &str) -> (String, u64, bool) {
        let max = self.config.max_tool_output_chars;
        let before_chars = output.chars().count();
        if max == 0 || before_chars <= max {
            return (output.to_owned(), 0, false);
        }
        if self.config.spill_large_outputs && is_spillable_call(call) {
            let label = tool_label(call);
            if let Ok(summary) = spill_tool_output(
                self.sentinel.workspace_root(),
                &label,
                output,
                max.min(1_000),
            ) && summary.rendered.chars().count() < before_chars
            {
                return (summary.rendered, summary.saved_chars, true);
            }
        }
        let (clipped, cut) = clip_middle(output, max);
        (clipped, cut, false)
    }

    /// Dual-threshold batch guard: when parallel tool calls in a single turn collectively exceed
    /// `max_turn_tool_output_chars`, spills the largest remaining spillable outputs until within
    /// budget.
    fn enforce_turn_output_budget(
        &self,
        calls: &[ToolCall],
        results: &mut [ToolResult],
    ) -> (u64, usize) {
        let budget = self.config.max_turn_tool_output_chars;
        if !self.config.spill_large_outputs || budget == 0 || results.len() < 2 {
            return (0, 0);
        }
        let mut total_chars: usize = results.iter().map(|r| r.output.chars().count()).sum();
        if total_chars <= budget {
            return (0, 0);
        }

        let mut candidates: Vec<(usize, usize)> = results
            .iter()
            .enumerate()
            .filter_map(|(idx, res)| {
                let call = calls.get(idx)?;
                if !is_spillable_call(call) || res.output.starts_with(SPILLED_OUTPUT_PREFIX) {
                    return None;
                }
                let chars = res.output.chars().count();
                (chars > 1_000).then_some((idx, chars))
            })
            .collect();
        candidates.sort_by_key(|a| std::cmp::Reverse(a.1));

        let mut saved_total = 0_u64;
        let mut spilled_count = 0_usize;
        for (idx, before_chars) in candidates {
            if total_chars <= budget {
                break;
            }
            let Some(call) = calls.get(idx) else {
                continue;
            };
            let label = tool_label(call);
            if let Ok(summary) = spill_tool_output(
                self.sentinel.workspace_root(),
                &label,
                &results[idx].output,
                500,
            ) {
                let after_chars = summary.rendered.chars().count();
                if after_chars >= before_chars {
                    continue;
                }
                total_chars = total_chars
                    .saturating_sub(before_chars)
                    .saturating_add(after_chars);
                saved_total += summary.saved_chars;
                spilled_count += 1;
                results[idx].output = summary.rendered;
            }
        }
        (saved_total, spilled_count)
    }
}

/// Returns `true` when `call` produces ephemeral output worth spilling to `.saydo/dumps/`.
/// `fs` reads already live in the workspace; `advisor` replies are short; `mcp.tools` schema
/// listings are exempt so the model sees full tool catalogs.
fn is_spillable_call(call: &ToolCall) -> bool {
    if call.name == "fs" || call.name == ADVISOR_TOOL {
        return false;
    }
    if call.name == "mcp" && call.arguments.get("action").and_then(Value::as_str) == Some("tools") {
        return false;
    }
    true
}

fn tool_label(call: &ToolCall) -> String {
    match call.arguments.get("action").and_then(Value::as_str) {
        Some(action) => format!("{}.{action}", call.name),
        None => call.name.clone(),
    }
}

/// Deterministic serialization of the leading prefix (`system_prefix` + `hydrated_tools`) fed
/// into `PrefixDriftGuard` to detect silent prompt-cache invalidation.
///
/// Intentionally excludes `tools_disabled`: wrap-up turns keep the exact same tool schemas and
/// only suppress tool calling, so they must not overwrite the session fingerprint and trigger a
/// false drift warning on Turn 1 of the next chat message.
fn leading_prefix_bytes(request: &ModelRequest) -> Vec<u8> {
    let mut buf = Vec::with_capacity(request.system_prefix.len() + 256);
    buf.extend_from_slice(request.system_prefix.as_bytes());
    buf.push(0);
    if let Ok(tools_json) = serde_json::to_vec(&request.hydrated_tools) {
        buf.extend_from_slice(&tools_json);
    }
    buf
}

/// First user message of a task. The lineage header is only sent when the task belongs to a
/// real mission; for standalone tasks it would repeat the prompt.
fn opening_message(task: &TaskSpec) -> String {
    let lineage = &task.lineage;
    if lineage.mission_id == "mission-default" {
        return task.prompt.clone();
    }
    format!(
        "[GOAL mission=\"{}\" goal=\"{}\"]\n{}",
        lineage.mission_title, lineage.goal_title, task.prompt
    )
}

fn advisor_schema() -> ToolSchema {
    ToolSchema {
        name: ADVISOR_TOOL.to_owned(),
        description: "Ask a stronger model for a second opinion: when stuck, before a risky or \
                      irreversible step, or before calling a hard task done. It sees the task \
                      and your recent work. Costs more than a normal turn; use it sparingly."
            .to_owned(),
        parameters: json!({
            "type": "object",
            "properties": {
                "question": {
                    "type": "string",
                    "description": "What you need decided, in one or two sentences."
                }
            },
            "required": ["question"]
        }),
    }
}

/// One short line describing a tool call, e.g. `fs.read src/lib.rs ok`.
fn describe_call(call: &ToolCall, ok: bool) -> String {
    let text = |key: &str| call.arguments.get(key).and_then(Value::as_str);
    let mut line = call.name.clone();
    if let Some(action) = text("action") {
        line.push('.');
        line.push_str(action);
    }
    if call.name == "fs" && text("action") == Some("search") {
        if let Some(query) = text("query") {
            line.push_str(" \"");
            line.extend(query.chars().take(60));
            line.push('"');
            if let Some(path) = text("path")
                && path != "."
                && !path.is_empty()
            {
                line.push_str(" in ");
                line.extend(path.chars().take(40));
            }
        } else if let Some(path) = text("path") {
            line.push(' ');
            line.extend(path.chars().take(80));
        }
    } else {
        let target = [
            "command", "query", "path", "name", "topic", "tool", "server", "question",
        ]
        .iter()
        .find_map(|key| text(key));
        if let Some(target) = target {
            line.push(' ');
            line.extend(target.chars().take(80));
        }
    }
    line.push_str(if ok { " ok" } else { " failed" });
    line
}

/// Distills a failed tool output into a short plain-language label for the live trace.
fn summarize_failure(output: &str) -> String {
    let trimmed = output.trim();
    if let Some(rest) = trimmed.strip_prefix("SENTINEL_DENIED:") {
        if rest.contains("read-only") {
            return "blocked · read-only".to_owned();
        }
        if rest.contains("does not match any granted ExecPrefix") {
            return "blocked · not in allowlist".to_owned();
        }
        if rest.contains("metacharacters") {
            return "blocked · shell chaining".to_owned();
        }
        if rest.contains("did not allow") {
            return "declined by you".to_owned();
        }
        if rest.contains("stopped before") {
            return "stopped".to_owned();
        }
        return "blocked by safety".to_owned();
    }
    if let Some(rest) = trimmed.strip_prefix("TOOL_ERROR:") {
        let lower = rest.to_ascii_lowercase();
        if lower.contains("timed out") {
            return "timed out".to_owned();
        }
        if lower.contains("no such file")
            || lower.contains("cannot find the file")
            || lower.contains("cannot find the path")
            || lower.contains("os error 2")
            || lower.contains("os error 3")
            || lower.contains("not found")
        {
            return "not found".to_owned();
        }
        if lower.contains("permission denied")
            || lower.contains("access is denied")
            || lower.contains("os error 5")
        {
            return "permission denied".to_owned();
        }
        return "tool error".to_owned();
    }
    if let Some(rest) = trimmed.strip_prefix("exit code ") {
        let code: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        if !code.is_empty() {
            return format!("exit {code}");
        }
    }
    if trimmed.contains("`old_text` was not found") {
        return "text not found".to_owned();
    }
    if trimmed.contains("`old_text` matches ") {
        return "multiple matches".to_owned();
    }
    "failed".to_owned()
}

fn describe_call_live(call: &ToolCall) -> String {
    let text = |key: &str| call.arguments.get(key).and_then(Value::as_str);
    if call.name == "computer" {
        return match text("action").unwrap_or("action") {
            "focus_window" => {
                if let Some(title) = text("window_title") {
                    format!("Focusing window \"{title}\"…")
                } else {
                    "Focusing window…".to_owned()
                }
            }
            "sequence" => {
                let count = call
                    .arguments
                    .get("steps")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                format!("Running {count} desktop actions…")
            }
            "click" | "double_click" | "right_click" => {
                let x = call.arguments.get("x").and_then(Value::as_i64).unwrap_or(0);
                let y = call.arguments.get("y").and_then(Value::as_i64).unwrap_or(0);
                format!("Moving cursor to ({x}, {y}) and clicking…")
            }
            "move" => {
                let x = call.arguments.get("x").and_then(Value::as_i64).unwrap_or(0);
                let y = call.arguments.get("y").and_then(Value::as_i64).unwrap_or(0);
                format!("Moving cursor to ({x}, {y})…")
            }
            "drag" => {
                let x1 = call
                    .arguments
                    .get("from_x")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let y1 = call
                    .arguments
                    .get("from_y")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let x2 = call
                    .arguments
                    .get("to_x")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let y2 = call
                    .arguments
                    .get("to_y")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                format!("Dragging cursor ({x1}, {y1}) -> ({x2}, {y2})…")
            }
            "hotkey" => {
                let keys = call
                    .arguments
                    .get("keys")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("+")
                    })
                    .unwrap_or_default();
                format!("Pressing {keys}…")
            }
            "key" => format!("Pressing key {}…", text("key").unwrap_or("")),
            "type_text" => "Typing text…".to_owned(),
            "scroll" => "Scrolling screen…".to_owned(),
            "screenshot" | "snapshot" => "Looking at screen…".to_owned(),
            other => format!("Desktop: {other}…"),
        };
    }
    let summary = describe_call(call, true);
    format!("Running {}…", summary.trim_end_matches(" ok"))
}

fn is_direct_computer_control_done(calls: &[ToolCall]) -> bool {
    !calls.is_empty()
        && calls.iter().all(|call| {
            if call.name != "computer" {
                return false;
            }
            if call.arguments.get("done").and_then(Value::as_bool) == Some(false) {
                return false;
            }
            matches!(
                call.arguments.get("action").and_then(Value::as_str),
                Some(
                    "open_url"
                        | "open_app"
                        | "focus_window"
                        | "sequence"
                        | "move"
                        | "click"
                        | "double_click"
                        | "right_click"
                        | "drag"
                        | "scroll"
                        | "type_text"
                        | "key"
                        | "hotkey"
                        | "wait"
                )
            )
        })
}

/// Keeps the first two thirds and the last third of `max` characters and reports how many
/// characters were cut. `max = 0` disables clipping.
fn clip_middle(text: &str, max: usize) -> (String, u64) {
    let total = text.chars().count();
    if max == 0 || total <= max {
        return (text.to_owned(), 0);
    }
    let head = max * 2 / 3;
    let tail = max - head;
    let cut = total - max;
    let mut out: String = text.chars().take(head).collect();
    out.push_str(&format!(
        "\n[... {cut} chars elided; narrow the request to see them, e.g. fs read with start_line/end_line ...]\n"
    ));
    out.extend(text.chars().skip(total - tail));
    (out, cut as u64)
}

fn message_chars(message: &Message) -> usize {
    message.text.len()
        + message
            .tool_calls
            .iter()
            .map(|call| call.arguments.to_string().len())
            .sum::<usize>()
        + message
            .tool_results
            .iter()
            .map(|result| result.output.len())
            .sum::<usize>()
}

fn history_chars(turns: &[Message]) -> usize {
    turns.iter().map(message_chars).sum()
}

/// Replaces tool output and large string arguments outside the `keep_recent` newest messages
/// with a one-line stub. Returns the characters removed. Call/result pairing is untouched.
// ponytail: prune only, no model-written summary. Add a rolling summary if agents start
// re-reading files they already read.
fn compact_history(turns: &mut [Message], keep_recent: usize) -> u64 {
    const KEEP_BELOW: usize = 200;
    let cutoff = turns.len().saturating_sub(keep_recent);
    let mut saved = 0usize;
    for message in &mut turns[..cutoff] {
        for result in &mut message.tool_results {
            // Advice was paid for and cannot be fetched again for free: keep it.
            if result.name != ADVISOR_TOOL && result.output.len() > KEEP_BELOW {
                let stub = format!(
                    "[{} chars of {} output dropped to save context; run the tool again if needed]",
                    result.output.len(),
                    result.name
                );
                saved += result.output.len().saturating_sub(stub.len());
                result.output = stub;
            }
        }
        for call in &mut message.tool_calls {
            let Some(arguments) = call.arguments.as_object_mut() else {
                continue;
            };
            for value in arguments.values_mut() {
                let len = value.as_str().map_or(0, str::len);
                if len > KEEP_BELOW {
                    // Not counted as saved: an adapter that replays the raw model turn (for
                    // thought signatures) sends the original arguments again.
                    *value = Value::String(format!("[{len} chars dropped to save context]"));
                }
            }
        }
    }
    saved as u64
}

/// Renders the newest `count` messages as plain text, each part clipped to `per_message` chars.
fn render_recent(turns: &[Message], count: usize, per_message: usize) -> String {
    let mut out = String::new();
    for message in &turns[turns.len().saturating_sub(count)..] {
        if !message.text.is_empty() {
            let who = match message.role {
                Role::Model => "agent",
                Role::Tool => "tool",
                Role::User | Role::System => "user",
            };
            out.push_str(&format!(
                "{who}: {}\n",
                clip_middle(&message.text, per_message).0
            ));
        }
        for call in &message.tool_calls {
            out.push_str(&format!(
                "agent called {} {}\n",
                call.name,
                clip_middle(&call.arguments.to_string(), per_message).0
            ));
        }
        for result in &message.tool_results {
            out.push_str(&format!(
                "{} {}: {}\n",
                result.name,
                if result.ok { "ok" } else { "failed" },
                clip_middle(&result.output, per_message).0
            ));
        }
    }
    out
}

fn is_ui_crew_tool(name: &str) -> bool {
    matches!(name, "agents" | "teams" | "plugins" | "board" | "a2ui")
}

fn task_mentions_ui_or_crew(task: &TaskSpec) -> bool {
    if !task.prior_turns.is_empty() {
        return true;
    }
    let lower = task.prompt.to_ascii_lowercase();
    const KEYWORDS: &[&str] = &[
        "agent",
        "team",
        "roster",
        "coworker",
        "subagent",
        "sub-agent",
        "worker",
        "delegate",
        "spawn",
        "hire",
        "crew",
        "plugin",
        "board",
        "whiteboard",
        "diagram",
        "canvas",
        "sketch",
        "draw",
        "a2ui",
        "widget",
        "chart",
        "dashboard",
        "card",
        "form",
        "table",
        "surface",
        "roam",
        "panel",
        "layout",
        "ui",
    ];
    KEYWORDS.iter().any(|kw| lower.contains(kw))
}

fn scrub_json(sentinel: &Sentinel, value: Value) -> Value {
    match value {
        Value::String(s) => Value::String(sentinel.scrub_observation(&s)),
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|v| scrub_json(sentinel, v)).collect())
        }
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (k, scrub_json(sentinel, v)))
                .collect(),
        ),
        other => other,
    }
}

fn looks_like_plan_only(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 400 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    const PLAN_PREFIXES: &[&str] = &[
        "i'll start by",
        "i will start by",
        "i'll begin by",
        "i will begin by",
        "let me start by",
        "let me inspect",
        "let me check",
        "let me read",
        "let me examine",
        "let me look",
        "i'll inspect",
        "i will inspect",
        "i'll check",
        "i will check",
        "i'll read",
        "i will read",
        "i'll examine",
        "i will examine",
        "i'll look",
        "i will look",
        "first, i'll",
        "first, i will",
        "first i'll",
        "first i will",
    ];
    PLAN_PREFIXES.iter().any(|p| lower.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use saydo_core::GoalLineage;
    use saydo_gemini::{MockScriptedAdapter, ModelResponse, ToolCall};
    use saydo_sentinel::CapabilityGrant;
    use tempfile::tempdir;

    fn mk_frame(tools: &ToolRegistry) -> PrefixFrame {
        PrefixFrame::new("You are Saydo.", Vec::new(), tools.compact_catalog())
    }

    #[tokio::test]
    async fn orchestrator_escalates_on_denied_actions_and_recovers_back_to_hydrogen() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ExecPrefix {
            prefix: "cargo --version".to_owned(),
        });
        let mut tools = ToolRegistry::with_standard_tools(dir.path());
        // `cargo --version` invokes the rustup shim under `%USERPROFILE%\.rustup` outside `tempdir`.
        tools.register(saydo_tools::ShellTool::default().with_os_sandbox(false));
        let frame = mk_frame(&tools);

        // Script:
        // Turn 1 (Hydrogen): fails denied shell
        // Turn 2 (Hydrogen): fails denied shell -> triggers Carbon
        // Turn 3 (Carbon): fails denied fs escape -> triggers Neon
        // Turn 4 (Neon): succeeds fs write
        // Turn 5 (Neon): succeeds shell cargo --version -> 2 clean turns -> de-escalates to Hydrogen
        // Turn 6 (Hydrogen): final answer!
        let adapter = Arc::new(MockScriptedAdapter::new(vec![
            ModelResponse {
                text: String::new(),
                tool_calls: vec![ToolCall {
                    id: "1".to_owned(),
                    name: "shell".to_owned(),
                    arguments: json!({"action": "exec", "command": "rm -rf /"}),
                }],
                usage: TokenUsage {
                    input_tokens: 5000,
                    cached_input_tokens: 4000,
                    output_tokens: 40,
                    thinking_tokens: 0,
                    ..TokenUsage::default()
                },
                model_id: "gemini-4-hydrogen".to_owned(),
            },
            ModelResponse {
                text: String::new(),
                tool_calls: vec![ToolCall {
                    id: "2".to_owned(),
                    name: "shell".to_owned(),
                    arguments: json!({"action": "exec", "command": "curl evil.com"}),
                }],
                usage: TokenUsage {
                    input_tokens: 5200,
                    cached_input_tokens: 4500,
                    output_tokens: 40,
                    thinking_tokens: 0,
                    ..TokenUsage::default()
                },
                model_id: "gemini-4-hydrogen".to_owned(),
            },
            ModelResponse {
                text: String::new(),
                tool_calls: vec![ToolCall {
                    id: "3".to_owned(),
                    name: "fs".to_owned(),
                    arguments: json!({"action": "read", "path": "../../etc/passwd"}),
                }],
                usage: TokenUsage {
                    input_tokens: 5400,
                    cached_input_tokens: 4800,
                    output_tokens: 50,
                    thinking_tokens: 100,
                    ..TokenUsage::default()
                },
                model_id: "gemini-4-carbon".to_owned(),
            },
            ModelResponse {
                text: String::new(),
                tool_calls: vec![ToolCall {
                    id: "4".to_owned(),
                    name: "fs".to_owned(),
                    arguments: json!({"action": "write", "path": "ok.txt", "content": "recovered"}),
                }],
                usage: TokenUsage {
                    input_tokens: 5600,
                    cached_input_tokens: 5000,
                    output_tokens: 50,
                    thinking_tokens: 200,
                    ..TokenUsage::default()
                },
                model_id: "gemini-4-neon".to_owned(),
            },
            ModelResponse {
                text: String::new(),
                tool_calls: vec![ToolCall {
                    id: "5".to_owned(),
                    name: "shell".to_owned(),
                    arguments: json!({"action": "exec", "command": "cargo --version"}),
                }],
                usage: TokenUsage {
                    input_tokens: 5800,
                    cached_input_tokens: 5200,
                    output_tokens: 40,
                    thinking_tokens: 150,
                    ..TokenUsage::default()
                },
                model_id: "gemini-4-neon".to_owned(),
            },
            ModelResponse {
                text: "Recovered safely and verified.".to_owned(),
                tool_calls: Vec::new(),
                usage: TokenUsage {
                    input_tokens: 6000,
                    cached_input_tokens: 5500,
                    output_tokens: 30,
                    thinking_tokens: 0,
                    ..TokenUsage::default()
                },
                model_id: "gemini-4-hydrogen".to_owned(),
            },
        ]));

        let mut orch = Orchestrator::new(
            Arc::clone(&adapter),
            sentinel,
            tools,
            frame.clone(),
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        );

        let task = TaskSpec::new("t-esc", "Run recovery workflow");
        let outcome = orch.run_task(&task).await.unwrap();
        assert_eq!(
            outcome.tier_trajectory,
            vec![
                ElementTier::Hydrogen,
                ElementTier::Hydrogen,
                ElementTier::Carbon,
                ElementTier::Neon,
                ElementTier::Neon,
                ElementTier::Hydrogen,
            ]
        );
        assert_eq!(outcome.prefix_fingerprint, frame.fingerprint);
        assert_eq!(
            orch.ledger().verify_chain().unwrap(),
            orch.ledger().entries().len()
        );

        // The write left a receipt: a new file (no hash before), the hash of what was written,
        // and the ledger entry that holds the same receipt. The model saw none of it.
        let written = outcome
            .receipts
            .iter()
            .find(|r| r["kind"] == "file")
            .expect("a receipt for the file write");
        assert_eq!(written["path"], "ok.txt");
        assert!(written["before_sha256"].is_null());
        assert_eq!(
            written["after_sha256"],
            "f6e09cc89f85dcd21d987a4c4af142fe5bbb741de93d375af548f1d4f1d2063b"
        );
        let logged = orch
            .ledger()
            .entries()
            .iter()
            .find(|e| Some(e.seq) == written["ledger_seq"].as_u64())
            .expect("the ledger entry the receipt points to");
        assert_eq!(
            logged.payload["receipt"]["after_sha256"],
            written["after_sha256"]
        );

        // Verify PrefixFrame stayed invariant across all 6 model requests!
        let reqs = adapter.recorded_requests();
        assert!(!format!("{reqs:?}").contains("after_sha256"));
        assert_eq!(reqs.len(), 6);
        assert!(
            reqs.iter()
                .all(|r| r.prefix_fingerprint == frame.fingerprint)
        );
    }

    #[tokio::test]
    async fn fork_workers_shares_identical_prefix_fingerprint() {
        let dir = tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let mut tools = ToolRegistry::with_standard_tools(dir.path());
        // `cargo --version` invokes the rustup shim under `%USERPROFILE%\.rustup` outside `tempdir`.
        tools.register(saydo_tools::ShellTool::default().with_os_sandbox(false));
        let frame = mk_frame(&tools);

        let adapter = Arc::new(MockScriptedAdapter::new(vec![
            ModelResponse {
                text: "Worker A done".to_owned(),
                tool_calls: Vec::new(),
                usage: TokenUsage {
                    input_tokens: 4200,
                    cached_input_tokens: 4100,
                    output_tokens: 20,
                    thinking_tokens: 0,
                    ..TokenUsage::default()
                },
                model_id: "gemini-4-hydrogen".to_owned(),
            },
            ModelResponse {
                text: "Worker B done".to_owned(),
                tool_calls: Vec::new(),
                usage: TokenUsage {
                    input_tokens: 4200,
                    cached_input_tokens: 4100,
                    output_tokens: 20,
                    thinking_tokens: 0,
                    ..TokenUsage::default()
                },
                model_id: "gemini-4-hydrogen".to_owned(),
            },
        ]));

        let mut orch = Orchestrator::new(
            adapter,
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        );

        let subtasks = vec![
            TaskSpec {
                id: "sub-1".to_owned(),
                prompt: "Inspect A".to_owned(),
                lineage: GoalLineage::standalone("sub-1", "Inspect A"),
                initial_tier: None,
                requires_verification: false,
                max_turns: 4,
                prior_turns: Vec::new(),
                choice: ModelChoice::default(),
                verify_after_edit: false,
            },
            TaskSpec {
                id: "sub-2".to_owned(),
                prompt: "Inspect B".to_owned(),
                lineage: GoalLineage::standalone("sub-2", "Inspect B"),
                initial_tier: None,
                requires_verification: false,
                max_turns: 4,
                prior_turns: Vec::new(),
                choice: ModelChoice::default(),
                verify_after_edit: false,
            },
        ];

        let report = orch.fork_workers("parent-1", subtasks).await.unwrap();
        assert!(report.shared_prefix_verified);
        assert_eq!(report.worker_outcomes.len(), 2);
    }

    fn reply(text: &str, calls: Vec<ToolCall>) -> ModelResponse {
        ModelResponse {
            text: text.to_owned(),
            tool_calls: calls,
            usage: TokenUsage {
                input_tokens: 1000,
                cached_input_tokens: 0,
                output_tokens: 50,
                thinking_tokens: 0,
                ..TokenUsage::default()
            },
            model_id: "mock".to_owned(),
        }
    }

    fn call(id: &str, name: &str, arguments: serde_json::Value) -> ToolCall {
        ToolCall {
            id: id.to_owned(),
            name: name.to_owned(),
            arguments,
        }
    }

    fn mk_orch(
        dir: &std::path::Path,
        script: Vec<ModelResponse>,
        config: OrchestratorConfig,
    ) -> (Arc<MockScriptedAdapter>, Orchestrator<MockScriptedAdapter>) {
        let sentinel = Sentinel::for_workspace(dir).unwrap();
        let tools = ToolRegistry::with_standard_tools(dir);
        let frame = mk_frame(&tools);
        let adapter = Arc::new(MockScriptedAdapter::new(script));
        let orch = Orchestrator::new(
            Arc::clone(&adapter),
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            config,
        );
        (adapter, orch)
    }

    /// Answers from a script. Once the script is used up a call never returns, like a model
    /// that is still thinking.
    struct StallingAdapter {
        script: std::sync::Mutex<Vec<ModelResponse>>,
        calls: tokio::sync::watch::Sender<usize>,
    }

    impl ModelAdapter for StallingAdapter {
        fn generate<'a>(
            &'a self,
            _request: &'a ModelRequest,
        ) -> saydo_gemini::ModelAdapterFuture<'a> {
            Box::pin(async move {
                let next = {
                    let mut script = self.script.lock().unwrap();
                    (!script.is_empty()).then(|| script.remove(0))
                };
                self.calls.send_modify(|calls| *calls += 1);
                match next {
                    Some(response) => Ok(response),
                    None => std::future::pending().await,
                }
            })
        }
    }

    /// A turn whose script runs `git clean -n` (a destructive form by its name; `-n` only
    /// lists, so nothing is lost wherever the temp folder lies) with only `git` allowed,
    /// then answers. What matters is whether the command ran at all.
    fn held_command_orch(dir: &std::path::Path) -> (StopSignal, Orchestrator<MockScriptedAdapter>) {
        let mut sentinel = Sentinel::for_workspace(dir).unwrap();
        sentinel.grant(CapabilityGrant::ExecPrefix {
            prefix: "git".to_owned(),
        });
        let tools = ToolRegistry::with_standard_tools(dir);
        let frame = mk_frame(&tools);
        let exec = json!({"action": "exec", "command": "git clean -n"});
        let adapter = Arc::new(MockScriptedAdapter::new(vec![
            reply("", vec![call("1", "shell", exec)]),
            reply("done", Vec::new()),
        ]));
        let stop = StopSignal::default();
        let orch = Orchestrator::new(
            adapter,
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        )
        .with_stop(stop.clone());
        (stop, orch)
    }

    fn tool_events(orch: &Orchestrator<MockScriptedAdapter>) -> Vec<(EventKind, String)> {
        orch.ledger()
            .entries()
            .iter()
            .filter(|e| {
                matches!(
                    e.kind,
                    EventKind::ToolAuthorized | EventKind::ToolExecuted | EventKind::ToolDenied
                )
            })
            .map(|e| {
                let text = e.payload["reason"]
                    .as_str()
                    .or_else(|| e.payload["output"].as_str())
                    .unwrap_or_default();
                (e.kind, text.to_owned())
            })
            .collect()
    }

    #[tokio::test]
    async fn a_destructive_command_waits_for_the_person_and_runs_once_when_allowed() {
        let dir = tempdir().unwrap();
        let (_, orch) = held_command_orch(dir.path());
        let asked: Arc<std::sync::Mutex<Option<ConsentRequest>>> = Arc::default();
        let seen = Arc::clone(&asked);
        let mut orch = orch.with_consent(Arc::new(move |request| {
            *seen.lock().unwrap() = Some(request);
            Box::pin(async { true })
        }));
        let outcome = orch
            .run_task(&TaskSpec::new("t-allow", "Drop the stash"))
            .await
            .unwrap();
        assert_eq!(outcome.answer, "done");
        let asked = asked.lock().unwrap().clone().unwrap();
        assert_eq!(asked.what, "git clean");
        assert_eq!(asked.command, "git clean -n");
        assert_eq!(asked.tool, "shell");
        // Allowed once: authorized, then run, and the receipt says so.
        let events = tool_events(&orch);
        assert_eq!(events[0].0, EventKind::ToolAuthorized);
        assert_eq!(events[1].0, EventKind::ToolExecuted);
        assert!(
            events
                .iter()
                .all(|(kind, _)| *kind != EventKind::ToolDenied)
        );
        assert_eq!(outcome.receipts[0]["consent"], json!("allowed_once"));
        assert_eq!(outcome.receipts[0]["destructive_form"], json!("git clean"));
        // The grant was for this call only: the policy still asks.
        assert!(matches!(
            orch.sentinel.authorize_and_resolve_exec("git clean -n"),
            Err(SentinelError::NeedsConsent { .. })
        ));
    }

    #[tokio::test]
    async fn a_declined_or_unattended_destructive_command_is_refused_and_the_model_told() {
        let dir = tempdir().unwrap();
        let (_, orch) = held_command_orch(dir.path());
        let mut orch = orch.with_consent(Arc::new(|_| Box::pin(async { false })));
        orch.run_task(&TaskSpec::new("t-decline", "Drop the stash"))
            .await
            .unwrap();
        let events = tool_events(&orch);
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].0, EventKind::ToolDenied);
        assert!(events[0].1.contains("you did not allow `git clean -n`"));

        // Nobody to ask (the command line, a Routine): refused, with the prefix to allow.
        let (_, mut orch) = held_command_orch(dir.path());
        orch.run_task(&TaskSpec::new("t-nobody", "Drop the stash"))
            .await
            .unwrap();
        let events = tool_events(&orch);
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].0, EventKind::ToolDenied);
        assert!(events[0].1.contains("nobody is here"));
        assert!(events[0].1.contains("Settings, Safety"));
    }

    #[tokio::test]
    async fn a_stop_answers_no_for_a_command_still_waiting() {
        let dir = tempdir().unwrap();
        let (stop, orch) = held_command_orch(dir.path());
        // The person presses Stop as soon as the card appears; the sink never answers.
        let stopper = stop.clone();
        let mut orch = orch
            .with_progress(Arc::new(move |event| {
                if event.kind == "consent" {
                    stopper.stop();
                }
            }))
            .with_consent(Arc::new(|_| Box::pin(std::future::pending())));
        let outcome = orch
            .run_task(&TaskSpec::new("t-stop-consent", "Drop the stash"))
            .await
            .unwrap();
        assert_eq!(outcome.status, TaskStatus::Stopped);
        let events = tool_events(&orch);
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].0, EventKind::ToolDenied);
        assert!(events[0].1.contains("stopped before you answered"));
    }

    #[tokio::test]
    async fn a_stop_cuts_the_model_call_and_keeps_what_already_ran() {
        let dir = tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let mut tools = ToolRegistry::with_standard_tools(dir.path());
        // `cargo --version` invokes the rustup shim under `%USERPROFILE%\.rustup` outside `tempdir`.
        tools.register(saydo_tools::ShellTool::default().with_os_sandbox(false));
        let frame = mk_frame(&tools);
        let write = json!({"action": "write", "path": "kept.txt", "content": "done"});
        let adapter = Arc::new(StallingAdapter {
            script: std::sync::Mutex::new(vec![reply("", vec![call("1", "fs", write)])]),
            calls: tokio::sync::watch::Sender::new(0),
        });
        let stop = StopSignal::default();
        let mut orch = Orchestrator::new(
            Arc::clone(&adapter),
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        )
        .with_stop(stop.clone());

        // The person presses Stop while the second model call is in flight.
        let mut calls = adapter.calls.subscribe();
        let press_stop = async {
            calls.wait_for(|calls| *calls == 2).await.unwrap();
            stop.stop();
        };
        let task = TaskSpec::new("t-stop", "Write, then think");
        let (outcome, ()) = tokio::join!(orch.run_task(&task), press_stop);
        let outcome = outcome.unwrap();

        assert_eq!(outcome.status, TaskStatus::Stopped);
        assert_eq!(outcome.answer, STOPPED_ANSWER);
        // The step before the stop ran, is logged and has its receipt.
        assert_eq!(outcome.turns_executed, 1);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("kept.txt")).unwrap(),
            "done"
        );
        assert_eq!(outcome.receipts.len(), 1);
        let entries = orch.ledger().entries();
        assert!(entries.iter().any(|e| e.kind == EventKind::ToolExecuted));
        let last = entries.last().unwrap();
        assert_eq!(last.kind, EventKind::TaskCompleted);
        assert_eq!(last.payload["status"], json!(TaskStatus::Stopped));

        // A signal that has fired stops a later task before it calls the model at all.
        let again = orch
            .run_task(&TaskSpec::new("t-stop-2", "More"))
            .await
            .unwrap();
        assert_eq!(again.status, TaskStatus::Stopped);
        assert_eq!(*adapter.calls.borrow(), 2);
    }

    #[tokio::test]
    async fn a_stop_cuts_desktop_input_that_has_started() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ComputerUseControl);
        let mut tools = ToolRegistry::new();
        // Live mode; a lone `wait` sends no input, so the test never touches the desktop.
        tools.register(saydo_tools::ComputerTool::new(dir.path(), false));
        let frame = mk_frame(&tools);
        let wait = json!({"action": "wait", "ms": 5_000});
        let adapter = Arc::new(MockScriptedAdapter::new(vec![
            reply("", vec![call("1", "computer", wait)]),
            reply("never reached", Vec::new()),
        ]));
        let stop = StopSignal::default();
        let mut orch = Orchestrator::new(
            adapter,
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        )
        .with_stop(stop.clone());

        let press_stop = async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            stop.stop();
        };
        let started = std::time::Instant::now();
        let task = TaskSpec::new("t-cut", "Wait on the desktop");
        let (outcome, ()) = tokio::join!(orch.run_task(&task), press_stop);

        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert_eq!(outcome.unwrap().status, TaskStatus::Stopped);
        let cut = orch
            .ledger()
            .entries()
            .iter()
            .find(|e| e.kind == EventKind::ToolExecuted)
            .unwrap();
        assert_eq!(cut.payload["ok"], false);
        assert!(
            cut.payload["output"]
                .as_str()
                .unwrap()
                .contains("desktop input cut: stopped")
        );
    }

    fn has_event(orch: &Orchestrator<MockScriptedAdapter>, wanted: &EventKind) -> bool {
        orch.ledger().entries().iter().any(|e| &e.kind == wanted)
    }

    #[tokio::test]
    async fn a_pinned_choice_rides_on_every_request_and_leaves_the_prefix_alone() {
        use saydo_core::Provider;
        let dir = tempdir().unwrap();
        let config = || OrchestratorConfig {
            advisor: AdvisorMode::OnDemand,
            ..OrchestratorConfig::default()
        };
        let script = || {
            vec![
                reply(
                    "",
                    vec![call("1", ADVISOR_TOOL, json!({"question": "Ok?"}))],
                ),
                reply("Yes.", Vec::new()),
                reply("Done.", Vec::new()),
                reply("APPROVE", Vec::new()),
            ]
        };
        let pinned = ModelChoice {
            provider: Some(Provider::ClaudeCode),
            model: Some("opus".to_owned()),
            effort: Some(ThinkingLevel::Extra),
        };
        let reviewer = ModelChoice {
            provider: Some(Provider::CodexCli),
            ..ModelChoice::default()
        };

        let (adapter, mut orch) = mk_orch(dir.path(), script(), config());
        let mut task = TaskSpec::new("t-pin", "Tidy up");
        task.choice = pinned.clone();
        orch.run_task(&task).await.unwrap();
        orch.review_answer("rev", &reviewer, "risks", "Tidy up", "Done.")
            .await
            .unwrap();
        let reqs = adapter.recorded_requests();

        // Worker turns: the pin as given; the tier still says Hydrogen but the model is fixed.
        for worker_turn in [&reqs[0], &reqs[2]] {
            assert_eq!(worker_turn.choice, pinned);
            assert_eq!(worker_turn.thinking_level, ThinkingLevel::Extra);
            assert_eq!(worker_turn.model_id(), "opus");
        }
        // Advisor consult: same backend, but the advisor tier's model and the default effort.
        assert_eq!(reqs[1].choice.provider, Some(Provider::ClaudeCode));
        assert_eq!(reqs[1].model_id(), ElementTier::Neon.model_id());
        assert_eq!(reqs[1].thinking_level, ThinkingLevel::Medium);
        // Peer review: the reviewer's own choice.
        assert_eq!(reqs[3].choice, reviewer);

        // Without a pin the effort follows the tier, and the prefix is byte-identical.
        let (plain, mut orch) = mk_orch(dir.path(), script(), config());
        orch.run_task(&TaskSpec::new("t-auto", "Tidy up"))
            .await
            .unwrap();
        let auto = plain.recorded_requests();
        assert_eq!(auto[0].choice, ModelChoice::default());
        assert_eq!(auto[0].thinking_level, ThinkingLevel::Low);
        assert_eq!(auto[0].model_id(), ElementTier::Hydrogen.model_id());
        assert_eq!(auto[0].prefix_fingerprint, reqs[0].prefix_fingerprint);
        assert_eq!(auto[0].system_prefix, reqs[0].system_prefix);
    }

    #[tokio::test]
    async fn advisor_tool_is_one_compact_neon_call_charged_to_its_own_actor() {
        let dir = tempdir().unwrap();
        let config = OrchestratorConfig {
            advisor: AdvisorMode::OnDemand,
            ..OrchestratorConfig::default()
        };
        let script = vec![
            reply(
                "",
                vec![call(
                    "1",
                    ADVISOR_TOOL,
                    json!({"question": "Delete or keep?"}),
                )],
            ),
            reply("Keep it; ask the human first.", Vec::new()),
            reply("Kept.", Vec::new()),
        ];
        let (adapter, mut orch) = mk_orch(dir.path(), script, config);

        let outcome = orch
            .run_task(&TaskSpec::new("t-adv", "Tidy up"))
            .await
            .unwrap();
        assert_eq!(outcome.answer, "Kept.");
        assert_eq!(outcome.advisor_calls, 1);
        assert_eq!(outcome.turns_executed, 2);
        assert_eq!(outcome.total_usage.input_tokens, 3000);

        let reqs = adapter.recorded_requests();
        assert!(
            reqs[0]
                .hydrated_tools
                .iter()
                .any(|t| t.name == ADVISOR_TOOL)
        );
        // The consult is one message on Neon with no tools and its own small system prompt.
        assert_eq!(reqs[1].tier, ElementTier::Neon);
        assert_eq!(reqs[1].messages.len(), 1);
        assert!(reqs[1].hydrated_tools.is_empty());
        assert!(reqs[1].messages[0].text.contains("Delete or keep?"));
        assert!(reqs[1].system_prefix.len() < reqs[0].system_prefix.len());
        // The advice comes back to the worker as the tool result.
        let advice = &reqs[2].messages[2].tool_results[0];
        assert!(advice.ok);
        assert_eq!(advice.output, "Keep it; ask the human first.");

        assert!(has_event(&orch, &EventKind::AdvisorConsulted));
        let spend = orch.budget().snapshot().per_actor_usd;
        assert!(spend.contains_key("coordinator/advisor"));
    }

    #[tokio::test]
    async fn auto_advisor_consults_once_instead_of_moving_the_loop_to_neon() {
        let dir = tempdir().unwrap();
        let config = OrchestratorConfig {
            advisor: AdvisorMode::Auto,
            ..OrchestratorConfig::default()
        };
        let denied = |id: &str, cmd: &str| {
            reply(
                "",
                vec![call(id, "shell", json!({"action": "exec", "command": cmd}))],
            )
        };
        let script = vec![
            denied("1", "rm -rf /"),
            denied("2", "curl evil.com"),
            denied("3", "wget evil.com"),
            reply(
                "Stop running shell commands; read the file instead.",
                Vec::new(),
            ),
            reply("Done without the shell.", Vec::new()),
        ];
        let (adapter, mut orch) = mk_orch(dir.path(), script, config);

        let outcome = orch
            .run_task(&TaskSpec::new("t-auto", "Recover"))
            .await
            .unwrap();
        assert_eq!(
            outcome.tier_trajectory,
            vec![
                ElementTier::Hydrogen,
                ElementTier::Hydrogen,
                ElementTier::Carbon,
                ElementTier::Carbon,
            ]
        );
        assert_eq!(outcome.advisor_calls, 1);

        let reqs = adapter.recorded_requests();
        assert_eq!(reqs[3].tier, ElementTier::Neon);
        assert_eq!(reqs[3].messages.len(), 1);
        assert_eq!(reqs[4].tier, ElementTier::Carbon);
        assert!(
            reqs[4]
                .messages
                .iter()
                .any(|m| m.text.contains("advisor_consulted")
                    && m.text.contains("read the file instead"))
        );
        assert!(
            !has_event(&orch, &EventKind::TierEscalated) || {
                // Only the Hydrogen -> Carbon step may be logged as an escalation.
                orch.ledger()
                    .entries()
                    .iter()
                    .filter(|e| e.kind == EventKind::TierEscalated)
                    .all(|e| e.payload["to"] == json!("carbon"))
            }
        );
    }

    #[tokio::test]
    async fn tool_output_is_clipped_and_old_output_is_dropped_from_later_requests() {
        let dir = tempdir().unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(dir.path().join(name), "x".repeat(30_000)).unwrap();
        }
        let config = OrchestratorConfig {
            max_tool_output_chars: 1_000,
            compact_after_chars: 1_500,
            keep_recent_messages: 2,
            ..OrchestratorConfig::default()
        };
        let read = |id: &str, path: &str| {
            reply(
                "",
                vec![call(id, "fs", json!({"action": "read", "path": path}))],
            )
        };
        let script = vec![
            read("1", "a.txt"),
            read("2", "b.txt"),
            read("3", "c.txt"),
            reply("Read all three.", Vec::new()),
        ];
        let (adapter, mut orch) = mk_orch(dir.path(), script, config);

        let outcome = orch
            .run_task(&TaskSpec::new("t-clip", "Read files"))
            .await
            .unwrap();
        assert_eq!(outcome.status, TaskStatus::Completed);
        assert!(outcome.saved_prompt_chars > 80_000);
        assert_eq!(outcome.tool_events[0], "fs.read a.txt ok");
        assert!(has_event(&orch, &EventKind::ContextCompacted));

        let reqs = adapter.recorded_requests();
        let sizes: Vec<usize> = reqs
            .iter()
            .map(|r| r.messages.iter().map(message_chars).sum())
            .collect();
        // Three 30k reads would put 90k characters in the last request; it carries under 4k.
        assert!(sizes[3] < 4_000, "last request carried {} chars", sizes[3]);
        let last = &reqs[3].messages;
        assert!(
            last[2].tool_results[0]
                .output
                .contains("dropped to save context")
        );
        assert!(last[6].tool_results[0].output.contains("chars elided"));
        // Every tool is declared on every turn: the declared set never shrinks.
        assert!(reqs.iter().all(|r| r.hydrated_tools.len() == 4));
    }

    #[tokio::test]
    async fn last_turn_has_no_tools_and_prior_turns_are_replayed() {
        let dir = tempdir().unwrap();
        let script = vec![
            reply(
                "",
                vec![call("1", "fs", json!({"action": "list", "path": "."}))],
            ),
            reply("Here is what I have.", Vec::new()),
        ];
        let (adapter, mut orch) = mk_orch(dir.path(), script, OrchestratorConfig::default());

        let mut task = TaskSpec::new("t-last", "And now?");
        task.max_turns = 2;
        task.prior_turns = vec![
            saydo_core::PriorTurn {
                from_user: true,
                text: "Earlier question".to_owned(),
            },
            saydo_core::PriorTurn {
                from_user: false,
                text: "Earlier answer".to_owned(),
            },
        ];
        let outcome = orch.run_task(&task).await.unwrap();
        assert_eq!(outcome.status, TaskStatus::Completed);
        assert_eq!(outcome.answer, "Here is what I have.");

        let reqs = adapter.recorded_requests();
        assert_eq!(reqs[0].messages[0].text, "Earlier question");
        assert_eq!(reqs[0].messages[1].role, Role::Model);
        // No lineage header on a standalone task: the prompt is sent as written.
        assert_eq!(reqs[0].messages[2].text, "And now?");
        assert!(reqs[1].tools_disabled && !reqs[0].tools_disabled);
        assert!(
            reqs[1]
                .messages
                .iter()
                .any(|m| m.text.contains("final_turn"))
        );
    }

    #[tokio::test]
    async fn a_loop_caught_on_hydrogen_is_held_at_carbon_after_the_consult() {
        let dir = tempdir().unwrap();
        let config = OrchestratorConfig {
            advisor: AdvisorMode::Auto,
            ..OrchestratorConfig::default()
        };
        let same_denied = |id: &str| {
            reply(
                "",
                vec![call(
                    id,
                    "shell",
                    json!({"action": "exec", "command": "rm -rf /"}),
                )],
            )
        };
        let script = vec![
            same_denied("1"),
            same_denied("2"),
            reply("Stop repeating that command.", Vec::new()),
            reply("Stopped.", Vec::new()),
        ];
        let (adapter, mut orch) = mk_orch(dir.path(), script, config);

        let outcome = orch
            .run_task(&TaskSpec::new("t-cycle", "Clean up"))
            .await
            .unwrap();
        // The cycle rule fires on Hydrogen; the consult must still move the loop up one step.
        assert_eq!(
            outcome.tier_trajectory,
            vec![
                ElementTier::Hydrogen,
                ElementTier::Hydrogen,
                ElementTier::Carbon
            ]
        );
        assert_eq!(adapter.recorded_requests()[2].tier, ElementTier::Neon);
    }

    #[tokio::test]
    async fn asking_the_advisor_does_not_reset_the_error_streak() {
        let dir = tempdir().unwrap();
        let config = OrchestratorConfig {
            advisor: AdvisorMode::OnDemand,
            ..OrchestratorConfig::default()
        };
        let denied = |id: &str, cmd: &str| {
            reply(
                "",
                vec![call(id, "shell", json!({"action": "exec", "command": cmd}))],
            )
        };
        let script = vec![
            denied("1", "rm -rf /"),
            reply(
                "",
                vec![call("2", ADVISOR_TOOL, json!({"question": "Now?"}))],
            ),
            reply("Try something else.", Vec::new()),
            denied("3", "curl evil.com"),
            reply("Gave up on the shell.", Vec::new()),
        ];
        let (adapter, mut orch) = mk_orch(dir.path(), script, config);

        orch.run_task(&TaskSpec::new("t-streak", "Recover"))
            .await
            .unwrap();
        // Two tool errors with a consult in between still count as two in a row.
        assert_eq!(adapter.recorded_requests()[4].tier, ElementTier::Carbon);
    }

    #[tokio::test]
    async fn a_read_only_fork_worker_cannot_write() {
        let dir = tempdir().unwrap();
        let write = call(
            "1",
            "fs",
            json!({"action": "write", "path": "advice.txt", "content": "x"}),
        );
        let script = vec![reply("", vec![write]), reply("Advice only.", Vec::new())];
        let (_, mut orch) = mk_orch(dir.path(), script, OrchestratorConfig::default());

        let advisor = vec!["advisor".to_owned()];
        let report = orch
            .fork_named_workers(
                "parent-ro",
                vec![TaskSpec::new("s1", "Advise")],
                &advisor,
                &advisor,
            )
            .await
            .unwrap();
        assert_eq!(report.worker_outcomes[0].answer, "Advice only.");
        assert!(!dir.path().join("advice.txt").exists());
        assert!(has_event(&orch, &EventKind::ToolDenied));
    }

    #[tokio::test]
    async fn compaction_keeps_advice_and_an_empty_review_approves() {
        let long = "x".repeat(500);
        let result = |name: &str| ToolResult {
            call_id: name.to_owned(),
            name: name.to_owned(),
            ok: true,
            output: long.clone(),
            images: Vec::new(),
        };
        let mut turns = vec![
            Message {
                role: Role::Tool,
                text: String::new(),
                tool_calls: Vec::new(),
                tool_results: vec![result(ADVISOR_TOOL), result("fs")],
            },
            Message::text(Role::User, "newest"),
        ];
        assert!(compact_history(&mut turns, 1) > 0);
        assert_eq!(turns[0].tool_results[0].output, long);
        assert!(turns[0].tool_results[1].output.contains("dropped"));

        let dir = tempdir().unwrap();
        let script = vec![
            reply("", Vec::new()),
            reply("\n\nAPPROVE\n- fine", Vec::new()),
        ];
        let (_, mut orch) = mk_orch(dir.path(), script, OrchestratorConfig::default());
        for _ in 0..2 {
            let review = orch
                .review_answer(
                    "advisor",
                    &ModelChoice::default(),
                    "risks",
                    "Task",
                    "Answer",
                )
                .await
                .unwrap();
            assert!(review.approved, "{:?}", review.notes);
        }
    }

    #[tokio::test]
    async fn low_budget_forces_the_answer_turn_instead_of_tripping_the_breaker() {
        let dir = tempdir().unwrap();
        let list = || vec![call("1", "fs", json!({"action": "list", "path": "."}))];
        let turn_cost = reply("", Vec::new())
            .usage
            .cost_usd(ElementTier::Hydrogen.default_rates());
        // Room for three turns, half of it reserved: after one tool turn the reserve is all
        // that is left, so turn two must be the answer.
        let config = OrchestratorConfig {
            budget_limit: BudgetLimit {
                max_usd: turn_cost * 3.0,
                max_total_tokens: 1_000_000,
            },
            final_answer_reserve: 0.7,
            ..OrchestratorConfig::default()
        };
        let script = vec![
            reply("", list()),
            reply("Ran low. Found one file.", Vec::new()),
            reply("", list()),
        ];
        let (adapter, mut orch) = mk_orch(dir.path(), script, config);

        let outcome = orch
            .run_task(&TaskSpec::new("t-reserve", "List things"))
            .await
            .unwrap();
        assert_eq!(outcome.status, TaskStatus::Completed);
        assert_eq!(outcome.answer, "Ran low. Found one file.");
        assert_eq!(outcome.turns_executed, 2);
        assert!(outcome.total_cost_usd <= turn_cost * 3.0);
        assert!(!has_event(&orch, &EventKind::BudgetHalted));
        let reqs = adapter.recorded_requests();
        assert!(reqs[1].tools_disabled && !reqs[0].tools_disabled);
        assert!(
            reqs[1]
                .messages
                .iter()
                .any(|m| m.text.contains("budget_low"))
        );
    }

    #[tokio::test]
    async fn expensive_turns_and_the_token_limit_also_bring_the_answer_turn_forward() {
        // Three different folders: a repeated call would look like a loop and escalate.
        let list = |path: &str| vec![call("1", "fs", json!({"action": "list", "path": path}))];
        let usage = reply("", Vec::new()).usage;
        let turn_usd = usage.cost_usd(ElementTier::Hydrogen.default_rates());
        // Room for four turns and a little. The default share (15 %) is less than one turn,
        // so only the reserve sized from the largest turn stops the fourth turn being a tool
        // turn that leaves nothing for the answer.
        let tight_usd = BudgetLimit {
            max_usd: turn_usd * 4.2,
            max_total_tokens: 1_000_000,
        };
        let tight_tokens = BudgetLimit {
            max_usd: 100.0,
            max_total_tokens: usage.total_tokens() * 42 / 10,
        };
        // No limit in USD: the reserve must not turn every second turn into the answer turn.
        let no_usd_limit = BudgetLimit {
            max_usd: f64::INFINITY,
            max_total_tokens: 1_000_000,
        };
        for budget_limit in [tight_usd, tight_tokens, no_usd_limit] {
            let unlimited = budget_limit.max_usd.is_infinite();
            let dir = tempdir().unwrap();
            std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
            let config = OrchestratorConfig {
                budget_limit,
                ..OrchestratorConfig::default()
            };
            let script = vec![
                reply("", list(".")),
                reply("", list("a")),
                reply("", list("a/b")),
                reply("Stopped in time.", Vec::new()),
            ];
            let (adapter, mut orch) = mk_orch(dir.path(), script, config);
            let outcome = orch
                .run_task(&TaskSpec::new("t-reserve-sized", "List things"))
                .await
                .unwrap();
            assert_eq!(outcome.answer, "Stopped in time.");
            assert_eq!(outcome.turns_executed, 4);
            assert!(!has_event(&orch, &EventKind::BudgetHalted));
            // The fourth turn was the forced answer turn, not a tool turn that got lucky.
            let steered = |idx: usize| {
                let reqs = adapter.recorded_requests();
                reqs[idx]
                    .messages
                    .iter()
                    .any(|m| m.text.contains("budget_low"))
            };
            assert!(!steered(1) && !steered(2) && steered(3) != unlimited);
        }
    }

    /// Opt-in: needs `GEMINI_API_KEY` and `SAYDO_GEMINI_E2E=1`, and spends a few tokens. It
    /// is the only check that the real API accepts the answer-turn request shape.
    #[tokio::test]
    async fn live_gemini_accepts_an_answer_turn_with_tools_switched_off() {
        use saydo_gemini::{Gemini4Adapter, GeminiApiMode};
        let key = std::env::var("GEMINI_API_KEY").unwrap_or_default();
        if key.is_empty() || std::env::var("SAYDO_GEMINI_E2E").is_err() {
            eprintln!("skipped: set GEMINI_API_KEY and SAYDO_GEMINI_E2E=1 for the live call");
            return;
        }
        let request = ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "Answer in one short sentence.".to_owned(),
            prefix_fingerprint: String::new(),
            messages: vec![Message::text(Role::User, "Say hello.")],
            hydrated_tools: vec![advisor_schema()],
            tools_disabled: true,
            choice: ModelChoice::default(),
        };
        for mode in [GeminiApiMode::Interactions, GeminiApiMode::GenerateContent] {
            let adapter = Gemini4Adapter::new(key.clone(), mode).unwrap();
            let response = adapter.generate(&request).await.unwrap();
            assert!(response.tool_calls.is_empty(), "{mode:?}");
            assert!(!response.text.is_empty(), "{mode:?}");
            eprintln!("ran: live answer turn accepted in {mode:?} mode");
        }
    }

    #[tokio::test]
    async fn forked_workers_share_the_tokens_that_are_left() {
        let dir = tempdir().unwrap();
        let list = || vec![call("1", "fs", json!({"action": "list", "path": "."}))];
        // 3000 tokens for three workers. One reply is 1050 tokens, so each worker's share is
        // used up by its first turn.
        let config = OrchestratorConfig {
            budget_limit: BudgetLimit {
                max_usd: 100.0,
                max_total_tokens: 3_000,
            },
            per_worker_budget: BudgetLimit {
                max_usd: 100.0,
                max_total_tokens: 500_000,
            },
            ..OrchestratorConfig::default()
        };
        let script = (0..9).map(|_| reply("", list())).collect();
        let (adapter, mut orch) = mk_orch(dir.path(), script, config);
        let subtasks = ["A", "B", "C"]
            .map(|p| {
                let mut task = TaskSpec::new(format!("s-{p}"), p);
                task.max_turns = 3;
                task
            })
            .to_vec();
        orch.fork_workers("parent-tokens", subtasks).await.ok();
        assert_eq!(adapter.recorded_requests().len(), 3);
    }

    #[tokio::test]
    async fn a_paid_answer_with_a_stray_tool_call_on_the_answer_turn_is_kept() {
        let dir = tempdir().unwrap();
        let list = || vec![call("1", "fs", json!({"action": "list", "path": "."}))];
        let turn_cost = reply("", Vec::new())
            .usage
            .cost_usd(ElementTier::Hydrogen.default_rates());
        // One and a half turns of budget: turn two runs with tools off and trips the breaker.
        let config = OrchestratorConfig {
            budget_limit: BudgetLimit {
                max_usd: turn_cost * 1.5,
                max_total_tokens: 1_000_000,
            },
            ..OrchestratorConfig::default()
        };
        // The model answers and asks for a tool anyway.
        let script = vec![reply("", list()), reply("Found one file.", list())];
        let (adapter, mut orch) = mk_orch(dir.path(), script, config);

        let outcome = orch
            .run_task(&TaskSpec::new("t-stray", "List things"))
            .await
            .unwrap();
        assert!(adapter.recorded_requests()[1].tools_disabled);
        assert_eq!(outcome.answer, "Found one file.");
        assert_eq!(outcome.status, TaskStatus::Completed);
        assert!(has_event(&orch, &EventKind::BudgetHalted));
    }

    #[tokio::test]
    async fn budget_trip_on_the_answering_turn_keeps_the_paid_answer() {
        let dir = tempdir().unwrap();
        let config = OrchestratorConfig {
            budget_limit: BudgetLimit {
                max_usd: 0.000_001,
                max_total_tokens: 1_000_000,
            },
            ..OrchestratorConfig::default()
        };
        let (_, mut orch) = mk_orch(dir.path(), vec![reply("Paid answer.", Vec::new())], config);

        let outcome = orch
            .run_task(&TaskSpec::new("t-budget", "Answer"))
            .await
            .unwrap();
        assert_eq!(outcome.answer, "Paid answer.");
        assert!(has_event(&orch, &EventKind::BudgetHalted));
        // The breaker is tripped: the next task is refused before any model call.
        assert!(
            orch.run_task(&TaskSpec::new("t-next", "More"))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn fork_keeps_other_results_and_spend_when_one_worker_fails() {
        let dir = tempdir().unwrap();
        // Two workers, one scripted reply: whichever worker runs second fails.
        let script = vec![reply("Worker done", Vec::new())];
        let (_, mut orch) = mk_orch(dir.path(), script, OrchestratorConfig::default());

        let names = vec!["researcher".to_owned(), "verifier".to_owned()];
        let report = orch
            .fork_named_workers(
                "parent-2",
                vec![TaskSpec::new("s1", "A"), TaskSpec::new("s2", "B")],
                &names,
                &[],
            )
            .await
            .unwrap();

        let statuses: Vec<TaskStatus> = report.worker_outcomes.iter().map(|o| o.status).collect();
        assert_eq!(statuses.len(), 2);
        assert!(statuses.contains(&TaskStatus::Completed));
        assert!(statuses.contains(&TaskStatus::Failed));
        assert!(report.combined_cost_usd > 0.0);
        let snapshot = orch.budget().snapshot();
        assert!((snapshot.total_usd - report.combined_cost_usd).abs() < 1e-12);
        // Ledger actors are the agent names, not worker-N.
        assert!(
            orch.ledger()
                .entries()
                .iter()
                .any(|e| e.actor == "researcher")
        );
        assert_eq!(
            orch.ledger().verify_chain().unwrap(),
            orch.ledger().entries().len()
        );
    }

    #[tokio::test]
    async fn direct_computer_control_completes_in_one_turn_unless_done_false() {
        struct MockComputerTool;
        impl saydo_tools::Tool for MockComputerTool {
            fn descriptor(&self) -> saydo_gemini::ToolDescriptor {
                saydo_gemini::ToolDescriptor {
                    name: "computer".to_owned(),
                    summary: "mock computer".to_owned(),
                    actions: vec![
                        "hotkey".to_owned(),
                        "screenshot".to_owned(),
                        "open_url".to_owned(),
                    ],
                }
            }
            fn schema(&self) -> ToolSchema {
                ToolSchema {
                    name: "computer".to_owned(),
                    description: "mock computer".to_owned(),
                    parameters: json!({"type": "object"}),
                }
            }
            fn execute<'a>(
                &'a self,
                args: Value,
                _sentinel: &'a Sentinel,
            ) -> saydo_tools::ToolFuture<'a> {
                Box::pin(async move {
                    let act = args.get("action").and_then(Value::as_str).unwrap_or("");
                    Ok(saydo_tools::ToolOutput::ok(format!("Executed: {act}")))
                })
            }
        }

        let dir = tempdir().unwrap();
        let mut tools = ToolRegistry::new();
        tools.register(MockComputerTool);
        let frame = mk_frame(&tools);
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();

        // Direct control (`hotkey`) finishes in 1 turn without a follow-up model call.
        let one_turn_adapter = Arc::new(saydo_gemini::MockScriptedAdapter::new(vec![reply(
            "Opened a new window.",
            vec![ToolCall {
                id: "c1".to_owned(),
                name: "computer".to_owned(),
                arguments: json!({"action": "hotkey", "keys": ["ctrl", "n"]}),
            }],
        )]));
        let mut orch1 = Orchestrator::new(
            one_turn_adapter,
            sentinel.clone(),
            tools.clone(),
            frame.clone(),
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        );
        let out1 = orch1
            .run_task(&TaskSpec::new("t-fast", "Open a new window"))
            .await
            .unwrap();
        assert_eq!(out1.status, TaskStatus::Completed);
        assert_eq!(out1.turns_executed, 1);
        assert_eq!(out1.answer, "Opened a new window.");

        // `done: false` proceeds to turn 2.
        let two_turn_adapter = Arc::new(saydo_gemini::MockScriptedAdapter::new(vec![
            reply(
                "",
                vec![ToolCall {
                    id: "c1".to_owned(),
                    name: "computer".to_owned(),
                    arguments: json!({"action": "open_url", "url": "https://example.com", "done": false}),
                }],
            ),
            reply("Finished follow-up.", Vec::new()),
        ]));
        let mut orch2 = Orchestrator::new(
            two_turn_adapter,
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        );
        let out2 = orch2
            .run_task(&TaskSpec::new("t-two", "Open and verify"))
            .await
            .unwrap();
        assert_eq!(out2.status, TaskStatus::Completed);
        assert_eq!(out2.turns_executed, 2);
        assert_eq!(out2.answer, "Finished follow-up.");
    }

    #[tokio::test]
    async fn verify_after_edit_nudges_once_and_loop_detector_steers() {
        let dir = tempdir().unwrap();
        let mut tools = ToolRegistry::with_standard_tools(dir.path());
        // `cargo --version` invokes the rustup shim under `%USERPROFILE%\.rustup` outside `tempdir`.
        tools.register(saydo_tools::ShellTool::default().with_os_sandbox(false));
        let frame = mk_frame(&tools);
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ExecPrefix {
            prefix: "cargo --version".to_owned(),
        });

        let adapter = Arc::new(saydo_gemini::MockScriptedAdapter::new(vec![
            reply(
                "Writing file.",
                vec![ToolCall {
                    id: "c1".to_owned(),
                    name: "fs".to_owned(),
                    arguments: json!({"action": "write", "path": "a.txt", "content": "hi"}),
                }],
            ),
            reply("Done without checking.", Vec::new()),
            reply("Verified after nudge.", Vec::new()),
        ]));
        let mut orch = Orchestrator::new(
            adapter,
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        );
        let mut task = TaskSpec::new("t-verify", "Update a.txt");
        task.verify_after_edit = true;
        let out = orch.run_task(&task).await.unwrap();
        assert_eq!(out.status, TaskStatus::Completed);
        assert_eq!(out.turns_executed, 3);
        assert_eq!(out.answer, "Verified after nudge.");
        assert!(orch.ledger().entries().iter().any(|e| {
            e.kind == EventKind::SteeringInjected
                && e.payload["reason"].as_str() == Some("verify_after_edit")
        }));
    }

    #[tokio::test]
    async fn malformed_saydo_tool_block_nudges_and_recovers() {
        let dir = tempdir().unwrap();
        let mut tools = ToolRegistry::with_standard_tools(dir.path());
        // `cargo --version` invokes the rustup shim under `%USERPROFILE%\.rustup` outside `tempdir`.
        tools.register(saydo_tools::ShellTool::default().with_os_sandbox(false));
        let frame = mk_frame(&tools);
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();

        let adapter = Arc::new(saydo_gemini::MockScriptedAdapter::new(vec![
            reply(
                "```saydo_tool\n{\"name\": \"fs\", \"arguments\": {\"action\": \"write\", \"content\": \"broken",
                Vec::new(),
            ),
            reply(
                "Retrying cleanly.",
                vec![ToolCall {
                    id: "c1".to_owned(),
                    name: "fs".to_owned(),
                    arguments: json!({"action": "write", "path": "report.html", "content": "<h1>OK</h1>"}),
                }],
            ),
            reply("Wrote report.html.", Vec::new()),
        ]));
        let mut orch = Orchestrator::new(
            adapter,
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        );
        let out = orch
            .run_task(&TaskSpec::new("t-malformed", "Write report.html"))
            .await
            .unwrap();
        assert_eq!(out.status, TaskStatus::Completed);
        assert_eq!(out.turns_executed, 3);
        assert_eq!(out.answer, "Wrote report.html.");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("report.html")).unwrap(),
            "<h1>OK</h1>"
        );
        assert!(orch.ledger().entries().iter().any(|e| {
            e.kind == EventKind::SteeringInjected
                && e.payload["reason"].as_str() == Some("malformed_tool_call")
        }));
    }

    #[tokio::test]
    async fn live_progress_emits_turn_label_and_failure_detail() {
        let dir = tempdir().unwrap();
        let mut tools = ToolRegistry::with_standard_tools(dir.path());
        // `cargo --version` invokes the rustup shim under `%USERPROFILE%\.rustup` outside `tempdir`.
        tools.register(saydo_tools::ShellTool::default().with_os_sandbox(false));
        let frame = mk_frame(&tools);
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ExecPrefix {
            prefix: "cargo --version".to_owned(),
        });

        let adapter = Arc::new(saydo_gemini::MockScriptedAdapter::new(vec![
            reply(
                "Checking cargo test.",
                vec![ToolCall {
                    id: "c1".to_owned(),
                    name: "shell".to_owned(),
                    arguments: json!({"action": "exec", "command": "cargo test --no-run"}),
                }],
            ),
            reply("Blocked by allowlist.", Vec::new()),
        ]));

        let events = Arc::new(std::sync::Mutex::new(Vec::<LiveProgressEvent>::new()));
        let sink_events = Arc::clone(&events);
        let mut orch = Orchestrator::new(
            adapter,
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        )
        .with_progress(Arc::new(move |ev| {
            sink_events.lock().unwrap().push(ev);
        }));

        let out = orch
            .run_task(&TaskSpec::new("t-detail", "Run cargo test"))
            .await
            .unwrap();
        assert_eq!(out.status, TaskStatus::Completed);

        let recorded = events.lock().unwrap();
        assert!(
            recorded
                .iter()
                .any(|e| e.kind == "thinking" && e.summary == "Thinking (turn 1)…")
        );
        let done = recorded
            .iter()
            .find(|e| e.kind == "action_done")
            .expect("action_done emitted");
        assert_eq!(done.ok, Some(false));
        assert_eq!(done.detail.as_deref(), Some("blocked · not in allowlist"));

        assert_eq!(
            summarize_failure("exit code 101:\nerror[E0425]"),
            "exit 101"
        );
        assert_eq!(
            summarize_failure("TOOL_ERROR: command timed out after 30s"),
            "timed out"
        );
        assert_eq!(
            summarize_failure("`old_text` was not found in Dockerfile"),
            "text not found"
        );
        assert_eq!(
            summarize_failure(
                "TOOL_ERROR: I/O error: The system cannot find the path specified. (os error 3)"
            ),
            "not found"
        );
        assert_eq!(
            describe_call(
                &ToolCall {
                    id: "s1".to_owned(),
                    name: "fs".to_owned(),
                    arguments: json!({"action": "search", "path": ".", "query": "key_value_store"}),
                },
                true
            ),
            "fs.search \"key_value_store\" ok"
        );
        assert_eq!(
            describe_call(
                &ToolCall {
                    id: "s2".to_owned(),
                    name: "fs".to_owned(),
                    arguments: json!({"action": "search", "path": "crates/actor", "query": "SUMMARY"}),
                },
                true
            ),
            "fs.search \"SUMMARY\" in crates/actor ok"
        );
    }

    #[tokio::test]
    async fn low_runway_warns_before_tools_disable_and_explains_wrap_up() {
        let dir = tempdir().unwrap();
        let list = || vec![call("1", "fs", json!({"action": "list", "path": "."}))];
        let script = vec![
            reply("Turn 1", list()),
            reply("Turn 2", list()),
            reply("Turn 3", list()),
            reply("Final answer.", Vec::new()),
        ];
        let (adapter, mut orch) = mk_orch(dir.path(), script, OrchestratorConfig::default());
        let events = Arc::new(std::sync::Mutex::new(Vec::<LiveProgressEvent>::new()));
        let sink_events = Arc::clone(&events);
        orch = orch.with_progress(Arc::new(move |ev| {
            sink_events.lock().unwrap().push(ev);
        }));

        let mut task = TaskSpec::new("t-runway", "Check files");
        task.max_turns = 4;
        let out = orch.run_task(&task).await.unwrap();
        assert_eq!(out.status, TaskStatus::Completed);
        assert_eq!(out.turns_executed, 4);

        let reqs = adapter.recorded_requests();
        // Turn 2 (index 1, 2 turns left) gets the advance low_runway warning while tools are still on.
        assert!(!reqs[1].tools_disabled);
        assert!(
            reqs[1]
                .messages
                .iter()
                .any(|m| m.text.contains("low_runway"))
        );
        // Turn 4 (index 3) disables tools and tells the user why.
        assert!(reqs[3].tools_disabled);
        let recorded = events.lock().unwrap();
        assert!(
            recorded
                .iter()
                .any(|e| e.kind == "thinking"
                    && e.summary == "Wrapping up (turn 4/4, final answer)…")
        );
    }

    #[derive(Debug)]
    struct StubComputerTool;

    impl saydo_tools::Tool for StubComputerTool {
        fn descriptor(&self) -> saydo_gemini::ToolDescriptor {
            saydo_gemini::ToolDescriptor {
                name: "computer".to_owned(),
                summary: "stub computer tool".to_owned(),
                actions: vec![
                    "screenshot".to_owned(),
                    "type_text".to_owned(),
                    "key".to_owned(),
                ],
            }
        }

        fn schema(&self) -> ToolSchema {
            ToolSchema {
                name: "computer".to_owned(),
                description: "stub computer tool".to_owned(),
                parameters: json!({"type": "object"}),
            }
        }

        fn execute<'a>(
            &'a self,
            args: Value,
            sentinel: &'a Sentinel,
        ) -> saydo_tools::ToolFuture<'a> {
            Box::pin(async move {
                let action = args
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if action == "key" {
                    let ctx = saydo_sentinel::DesktopActionContext {
                        action: "key".to_owned(),
                        app_name: "slack.exe".to_owned(),
                        window_title: "#general".to_owned(),
                        keys: vec!["enter".to_owned()],
                        ..Default::default()
                    };
                    sentinel.authorize_desktop_action(&ctx)?;
                    return Ok(saydo_tools::ToolOutput::ok("sent message"));
                }
                Ok(saydo_tools::ToolOutput::ok(format!("stub:{action}")))
            })
        }
    }

    #[tokio::test]
    async fn desktop_loop_guards_steer_on_oscillation_observe_only_and_retype() {
        let dir = tempdir().unwrap();
        let make_orch_with_stub = |script: Vec<ModelResponse>| {
            let adapter = Arc::new(MockScriptedAdapter::new(script));
            let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
            sentinel.grant(CapabilityGrant::ComputerUseControl);
            let mut tools = ToolRegistry::with_standard_tools(dir.path());
            tools.register(StubComputerTool);
            let frame = mk_frame(&tools);
            let orch = Orchestrator::new(
                Arc::clone(&adapter),
                sentinel,
                tools,
                frame,
                EventLedger::in_memory(),
                OrchestratorConfig::default(),
            );
            (adapter, orch)
        };

        // 1. Observe-only streak (3 consecutive distinct observe turns -> observe_loop_detected).
        let (adapter, mut orch) = make_orch_with_stub(vec![
            reply(
                "",
                vec![call("1", "computer", json!({"action": "screenshot"}))],
            ),
            reply(
                "",
                vec![call("2", "computer", json!({"action": "windows"}))],
            ),
            reply(
                "",
                vec![call("3", "computer", json!({"action": "controls"}))],
            ),
            reply("Done.", Vec::new()),
        ]);
        let mut task = TaskSpec::new("t-obs", "Check screen");
        task.max_turns = 5;
        let out = orch.run_task(&task).await.unwrap();
        assert_eq!(out.status, TaskStatus::Completed);
        let reqs = adapter.recorded_requests();
        assert!(
            reqs[3]
                .messages
                .iter()
                .any(|m| m.text.contains("observe_loop_detected"))
        );

        // 2. Retype streak (3 case/whitespace-equivalent >=8 char type_text calls -> retype_loop_detected).
        let type_call = |id: &str, text: &str| {
            vec![call(
                id,
                "computer",
                json!({"action": "type_text", "text": text, "done": false}),
            )]
        };
        let (adapter, mut orch) = make_orch_with_stub(vec![
            reply("", type_call("1", "hello world 123")),
            reply(
                "",
                vec![call("l1", "fs", json!({"action": "list", "path": "."}))],
            ),
            reply("", type_call("2", "Hello World 123")),
            reply(
                "",
                vec![call(
                    "m1",
                    "memory",
                    json!({"action": "recall", "query": "x"}),
                )],
            ),
            reply("", type_call("3", " HELLO WORLD 123 ")),
            reply("Stopped typing.", Vec::new()),
        ]);
        let mut task = TaskSpec::new("t-retype", "Fill form");
        task.max_turns = 7;
        let out = orch.run_task(&task).await.unwrap();
        assert_eq!(out.status, TaskStatus::Completed);
        let reqs = adapter.recorded_requests();
        assert!(
            reqs[5]
                .messages
                .iter()
                .any(|m| m.text.contains("retype_loop_detected"))
        );

        // 3. A <-> B oscillation (A, B, A, B -> oscillation_detected).
        let call_a = || vec![call("a", "fs", json!({"action": "list", "path": "."}))];
        let call_b = || {
            vec![call(
                "b",
                "computer",
                json!({"action": "type_text", "text": "ab", "done": false}),
            )]
        };
        let (adapter, mut orch) = make_orch_with_stub(vec![
            reply("", call_a()),
            reply("", call_b()),
            reply("", call_a()),
            reply("", call_b()),
            reply("Broke cycle.", Vec::new()),
        ]);
        let mut task = TaskSpec::new("t-osc", "Stop oscillating");
        task.max_turns = 6;
        let out = orch.run_task(&task).await.unwrap();
        assert_eq!(out.status, TaskStatus::Completed);
        let reqs = adapter.recorded_requests();
        assert!(
            reqs[4]
                .messages
                .iter()
                .any(|m| m.text.contains("oscillation_detected"))
        );
    }

    #[tokio::test]
    async fn computer_needs_consent_grants_computer_action_once_when_allowed() {
        let dir = tempdir().unwrap();
        let enter_call = || {
            vec![call(
                "k1",
                "computer",
                json!({"action": "key", "key": "enter"}),
            )]
        };
        let adapter = Arc::new(MockScriptedAdapter::new(vec![
            reply("", enter_call()),
            reply("Message sent.", Vec::new()),
        ]));
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ComputerUseControl);
        let mut tools = ToolRegistry::with_standard_tools(dir.path());
        tools.register(StubComputerTool);
        let frame = mk_frame(&tools);
        let seen = Arc::new(std::sync::Mutex::new(Vec::<ConsentRequest>::new()));
        let seen_clone = Arc::clone(&seen);
        let mut orch = Orchestrator::new(
            adapter,
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        )
        .with_consent(Arc::new(move |req| {
            seen_clone.lock().unwrap().push(req);
            Box::pin(async { true })
        }));

        let out = orch
            .run_task(&TaskSpec::new("t-desktop-consent", "Send slack message"))
            .await
            .unwrap();
        assert_eq!(out.status, TaskStatus::Completed);
        let reqs = seen.lock().unwrap();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].tool, "computer");
        assert_eq!(reqs[0].what, "desktop.send");
        assert!(out.receipts.iter().any(|r| r["consent"] == "allowed_once"));
    }

    #[tokio::test]
    async fn computer_needs_consent_refuses_when_declined_or_unattended() {
        let dir = tempdir().unwrap();
        let enter_call = || {
            vec![call(
                "k1",
                "computer",
                json!({"action": "key", "key": "enter"}),
            )]
        };

        // 1. Unattended (consent == None) refuses with a clear human-confirmation message.
        let adapter = Arc::new(MockScriptedAdapter::new(vec![
            reply("", enter_call()),
            reply("Could not send.", Vec::new()),
        ]));
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ComputerUseControl);
        let mut tools = ToolRegistry::with_standard_tools(dir.path());
        tools.register(StubComputerTool);
        let frame = mk_frame(&tools);
        let mut orch = Orchestrator::new(
            Arc::clone(&adapter),
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        );
        let out = orch
            .run_task(&TaskSpec::new("t-desktop-unattended", "Send slack message"))
            .await
            .unwrap();
        assert_eq!(out.status, TaskStatus::Completed);
        let reqs = adapter.recorded_requests();
        assert!(reqs[1].messages.iter().any(|m| {
            m.tool_results
                .iter()
                .any(|r| !r.ok && r.output.contains("requires human confirmation"))
        }));

        // 2. Operator declines (consent returns false) refuses with "you did not allow".
        let adapter = Arc::new(MockScriptedAdapter::new(vec![
            reply("", enter_call()),
            reply("Cancelled.", Vec::new()),
        ]));
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ComputerUseControl);
        let mut tools = ToolRegistry::with_standard_tools(dir.path());
        tools.register(StubComputerTool);
        let frame = mk_frame(&tools);
        let mut orch = Orchestrator::new(
            Arc::clone(&adapter),
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        )
        .with_consent(Arc::new(|_req| Box::pin(async { false })));
        let out = orch
            .run_task(&TaskSpec::new("t-desktop-declined", "Send slack message"))
            .await
            .unwrap();
        assert_eq!(out.status, TaskStatus::Completed);
        let reqs = adapter.recorded_requests();
        assert!(reqs[1].messages.iter().any(|m| {
            m.tool_results
                .iter()
                .any(|r| !r.ok && r.output.contains("you did not allow"))
        }));
    }

    #[tokio::test]
    async fn execution_gate_enforces_first_touch_and_parallel_batch_deny_in_orchestrator() {
        let dir = tempdir().unwrap();
        std::fs::write(
            dir.path().join("app.rs"),
            "fn main() { let a = 1; let b = 2; }\n",
        )
        .unwrap();

        let script = vec![
            // Batch 1: two parallel edits to `app.rs` without prior search -> first-touch + batch-deny.
            reply(
                "",
                vec![
                    call(
                        "e1",
                        "fs",
                        json!({"action": "edit", "path": "app.rs", "old_text": "let a = 1;", "new_text": "let a = 10;"}),
                    ),
                    call(
                        "e2",
                        "fs",
                        json!({"action": "edit", "path": "app.rs", "old_text": "let b = 2;", "new_text": "let b = 20;"}),
                    ),
                ],
            ),
            // Batch 2: after seeing the denial, retry succeeds.
            reply(
                "",
                vec![call(
                    "e3",
                    "fs",
                    json!({"action": "edit", "path": "app.rs", "old_text": "let a = 1;", "new_text": "let a = 10;"}),
                )],
            ),
            reply("Updated app.rs safely.", Vec::new()),
        ];

        let config = OrchestratorConfig {
            gate_config: saydo_sentinel::GateConfig {
                gate_guard: true,
                ..saydo_sentinel::GateConfig::default()
            },
            ..OrchestratorConfig::default()
        };
        let (adapter, mut orch) = mk_orch(dir.path(), script, config);
        let out = orch
            .run_task(&TaskSpec::new("t-gateguard", "Edit app.rs"))
            .await
            .unwrap();
        assert_eq!(out.status, TaskStatus::Completed);

        let reqs = adapter.recorded_requests();
        let batch1_results = &reqs[1]
            .messages
            .iter()
            .find(|m| !m.tool_results.is_empty())
            .unwrap()
            .tool_results;
        assert_eq!(batch1_results.len(), 2);
        assert!(!batch1_results[0].ok);
        assert!(batch1_results[0].output.contains("GateGuard first-touch"));
        assert!(!batch1_results[1].ok);
        assert!(batch1_results[1].output.contains("GateGuard batch-deny"));

        // Second turn applied the edit cleanly.
        let final_src = std::fs::read_to_string(dir.path().join("app.rs")).unwrap();
        assert!(final_src.contains("let a = 10;"));
        assert!(final_src.contains("let b = 2;"));
    }

    #[tokio::test]
    async fn fork_named_workers_scoped_enforces_per_worker_write_boundaries() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();

        // Each worker attempts two writes in parallel: one inside its own scope and one owned by
        // the other worker. `MockScriptedAdapter` serves calls in order, so run two sequential
        // single-worker scoped forks to keep mock ordering deterministic while exercising
        // `fork_named_workers_scoped`.
        let mut scopes = std::collections::HashMap::new();
        scopes.insert("builder".to_owned(), vec!["src/**".to_owned()]);
        scopes.insert("tester".to_owned(), vec!["*.test.js".to_owned()]);

        let (_, mut orch_builder) = mk_orch(
            dir.path(),
            vec![
                reply(
                    "",
                    vec![
                        call(
                            "b1",
                            "fs",
                            json!({"action": "write", "path": "src/game.js", "content": "export const ok = 1;"}),
                        ),
                        call(
                            "b2",
                            "fs",
                            json!({"action": "write", "path": "game.test.js", "content": "tampered"}),
                        ),
                    ],
                ),
                reply("Builder finished.", Vec::new()),
            ],
            OrchestratorConfig::default(),
        );
        let report_b = orch_builder
            .fork_named_workers_scoped(
                "parent-b",
                vec![TaskSpec::new("t-b", "Build game")],
                &["builder".to_owned()],
                &[],
                &scopes,
            )
            .await
            .unwrap();
        assert_eq!(report_b.worker_outcomes[0].status, TaskStatus::Completed);
        assert!(dir.path().join("src/game.js").exists());
        assert!(
            !dir.path().join("game.test.js").exists(),
            "builder must not be able to write tester's game.test.js"
        );

        let (_, mut orch_tester) = mk_orch(
            dir.path(),
            vec![
                reply(
                    "",
                    vec![
                        call(
                            "t1",
                            "fs",
                            json!({"action": "write", "path": "game.test.js", "content": "test('ok', () => {})"}),
                        ),
                        call(
                            "t2",
                            "fs",
                            json!({"action": "write", "path": "src/game.js", "content": "overwritten"}),
                        ),
                    ],
                ),
                reply("Tester finished.", Vec::new()),
            ],
            OrchestratorConfig::default(),
        );
        let report_t = orch_tester
            .fork_named_workers_scoped(
                "parent-t",
                vec![TaskSpec::new("t-t", "Write tests")],
                &["tester".to_owned()],
                &[],
                &scopes,
            )
            .await
            .unwrap();
        assert_eq!(report_t.worker_outcomes[0].status, TaskStatus::Completed);
        assert!(dir.path().join("game.test.js").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("src/game.js")).unwrap(),
            "export const ok = 1;",
            "tester must not overwrite builder's src/game.js"
        );
    }

    #[tokio::test]
    async fn fork_named_workers_file_ledger_writes_immediately_with_valid_chain() {
        let dir = tempdir().unwrap();
        let ledger_path = dir.path().join(".saydo").join("ledger.jsonl");
        let ledger = EventLedger::open(&ledger_path).unwrap();
        let adapter = Arc::new(MockScriptedAdapter::new(vec![
            reply(
                "",
                vec![call(
                    "w1",
                    "fs",
                    json!({"action": "write", "path": "a.txt", "content": "alpha"}),
                )],
            ),
            reply("alpha done", Vec::new()),
            reply(
                "",
                vec![call(
                    "w2",
                    "fs",
                    json!({"action": "write", "path": "b.txt", "content": "beta"}),
                )],
            ),
            reply("beta done", Vec::new()),
        ]));
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tools = ToolRegistry::with_standard_tools(dir.path());
        let frame = PrefixFrame::new("system", Vec::new(), Vec::new());
        let mut orch = Orchestrator::new(
            adapter,
            sentinel,
            tools,
            frame,
            ledger,
            OrchestratorConfig::default(),
        );

        let report = orch
            .fork_named_workers(
                "parent-live",
                vec![
                    TaskSpec::new("t1", "Write a.txt"),
                    TaskSpec::new("t2", "Write b.txt"),
                ],
                &["alice".to_owned(), "bob".to_owned()],
                &[],
            )
            .await
            .unwrap();
        assert_eq!(report.worker_outcomes.len(), 2);

        // Reloading straight from disk must show all ToolExecuted events and pass verify_chain.
        let reloaded = EventLedger::open(&ledger_path).unwrap();
        assert!(reloaded.verify_chain().unwrap() > 1);
        let executed: Vec<_> = reloaded
            .entries()
            .iter()
            .filter(|e| e.kind == EventKind::ToolExecuted)
            .collect();
        assert_eq!(executed.len(), 2);
        let actors: BTreeSet<_> = executed.iter().map(|e| e.actor.as_str()).collect();
        assert!(actors.contains("alice"));
        assert!(actors.contains("bob"));
    }

    #[tokio::test]
    async fn review_answer_with_tools_inspects_files_read_only_and_refuses_writes() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("app.js"), "export const bug = true;").unwrap();
        let adapter = Arc::new(MockScriptedAdapter::new(vec![
            reply(
                "",
                vec![
                    call("r1", "fs", json!({"action": "read", "path": "app.js"})),
                    call(
                        "r2",
                        "fs",
                        json!({"action": "write", "path": "app.js", "content": "hacked"}),
                    ),
                ],
            ),
            reply("REVISE\n- app.js still has bug = true", Vec::new()),
        ]));
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tools = ToolRegistry::with_standard_tools(dir.path());
        let frame = PrefixFrame::new("system", Vec::new(), Vec::new());
        let mut orch = Orchestrator::new(
            Arc::clone(&adapter),
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        );

        let review = orch
            .review_answer_with_tools(
                "reviewer",
                &ModelChoice::default(),
                "check bugs",
                "Fix app.js",
                "I fixed it.",
                &[json!({"path": "app.js", "diff": "+export const bug = true;"})],
            )
            .await
            .unwrap();
        assert!(!review.approved);
        assert!(review.notes.contains("bug = true"));
        // File must remain unchanged because the reviewer runs under a read-only Sentinel.
        assert_eq!(
            std::fs::read_to_string(dir.path().join("app.js")).unwrap(),
            "export const bug = true;"
        );
        // Reviewer's second request must have received the real file content in tool results.
        let reqs = adapter.recorded_requests();
        assert_eq!(reqs.len(), 2);
        let saw_content = reqs[1].messages.iter().any(|m| {
            m.tool_results
                .iter()
                .any(|tr| tr.ok && tr.output.contains("export const bug = true;"))
        });
        assert!(saw_content, "expected reviewer to see app.js contents");
        let saw_denied = reqs[1]
            .messages
            .iter()
            .any(|m| m.tool_results.iter().any(|tr| !tr.ok && tr.name == "fs"));
        assert!(saw_denied, "expected reviewer fs.write to be denied");
    }

    #[tokio::test]
    async fn review_answer_with_tools_logs_disallowed_tool_clips_output_and_honors_stop() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("big.txt"), "A".repeat(4_000)).unwrap();
        let adapter = Arc::new(MockScriptedAdapter::new(vec![
            reply(
                "",
                vec![
                    call("r1", "fs", json!({"action": "read", "path": "big.txt"})),
                    call("r2", "shell", json!({"command": "echo hi"})),
                ],
            ),
            reply("APPROVE\nLooks fine.", Vec::new()),
        ]));
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tools = ToolRegistry::with_standard_tools(dir.path());
        let frame = PrefixFrame::new("system", Vec::new(), Vec::new());
        let cfg = OrchestratorConfig {
            max_tool_output_chars: 300,
            ..OrchestratorConfig::default()
        };
        let mut orch = Orchestrator::new(
            Arc::clone(&adapter),
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            cfg,
        );

        let review = orch
            .review_answer_with_tools(
                "reviewer",
                &ModelChoice::default(),
                "check",
                "task",
                "answer",
                &[],
            )
            .await
            .unwrap();
        assert!(review.approved);

        // Disallowed `shell` call must be recorded as `EventKind::ToolDenied` in the ledger.
        let denied_shell = orch.ledger().entries().iter().any(|e| {
            e.kind == EventKind::ToolDenied
                && e.payload.get("tool").and_then(Value::as_str) == Some("shell")
        });
        assert!(denied_shell, "expected ToolDenied ledger entry for shell");

        // `fs` read output passed to the reviewer must be clipped to `max_tool_output_chars`.
        let reqs = adapter.recorded_requests();
        let fs_result = reqs[1]
            .messages
            .iter()
            .flat_map(|m| &m.tool_results)
            .find(|tr| tr.name == "fs")
            .unwrap();
        assert!(
            fs_result.output.chars().count() < 1_000,
            "expected clipped output (<1000 chars for 4000-char file), got {} chars",
            fs_result.output.chars().count()
        );

        // When stop is already triggered, review_answer_with_tools exits without calling the adapter.
        let stop = StopSignal::default();
        stop.stop();
        let adapter2 = Arc::new(MockScriptedAdapter::new(vec![reply(
            "REVISE\nShould not run",
            Vec::new(),
        )]));
        let mut orch2 = Orchestrator::new(
            Arc::clone(&adapter2),
            Sentinel::for_workspace(dir.path()).unwrap(),
            ToolRegistry::with_standard_tools(dir.path()),
            PrefixFrame::new("system", Vec::new(), Vec::new()),
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        )
        .with_stop(stop);
        let stopped_review = orch2
            .review_answer_with_tools(
                "reviewer",
                &ModelChoice::default(),
                "check",
                "task",
                "answer",
                &[],
            )
            .await
            .unwrap();
        assert!(adapter2.recorded_requests().is_empty());
        assert!(stopped_review.notes.is_empty());
        assert!(
            !orch2
                .ledger()
                .entries()
                .iter()
                .any(|e| e.kind == EventKind::PeerReviewed),
            "stopped review must not log a fake PeerReviewed entry"
        );
    }

    #[tokio::test]
    async fn ask_consent_handles_agents_update_deny_and_allow_without_exec_grant() {
        struct MockAgentsTool;
        impl saydo_tools::Tool for MockAgentsTool {
            fn descriptor(&self) -> saydo_gemini::ToolDescriptor {
                saydo_gemini::ToolDescriptor {
                    name: "agents".to_owned(),
                    summary: "mock agents tool".to_owned(),
                    actions: vec!["update".to_owned()],
                }
            }
            fn schema(&self) -> ToolSchema {
                ToolSchema {
                    name: "agents".to_owned(),
                    description: "mock".to_owned(),
                    parameters: json!({"type": "object"}),
                }
            }
            fn execute<'a>(
                &'a self,
                _args: Value,
                sentinel: &'a Sentinel,
            ) -> saydo_tools::ToolFuture<'a> {
                Box::pin(async move {
                    if !saydo_tools::is_consent_approved() {
                        return Err(ToolError::Sentinel(SentinelError::NeedsConsent {
                            what: "widen agent write limits".to_owned(),
                            command: "agents.update builder: [src/*] -> [src/**]".to_owned(),
                        }));
                    }
                    // Verify ask_consent did NOT mint an unrelated ExecPrefix grant for `agents`.
                    assert!(
                        sentinel
                            .authorize_and_resolve_exec(
                                "agents.update builder: [src/*] -> [src/**]"
                            )
                            .is_err(),
                        "agents consent must not mint an ExecPrefix grant"
                    );
                    Ok(saydo_tools::ToolOutput::ok("widened"))
                })
            }
        }

        let dir = tempdir().unwrap();
        let make_orch = |allow: bool| {
            let adapter = Arc::new(MockScriptedAdapter::new(vec![
                reply("", vec![call("c1", "agents", json!({"action": "update"}))]),
                reply("done", Vec::new()),
            ]));
            let mut tools = ToolRegistry::new();
            tools.register(MockAgentsTool);
            Orchestrator::new(
                adapter,
                Sentinel::for_workspace(dir.path()).unwrap(),
                tools,
                PrefixFrame::new("sys", Vec::new(), Vec::new()),
                EventLedger::in_memory(),
                OrchestratorConfig::default(),
            )
            .with_consent(Arc::new(move |req: ConsentRequest| {
                assert_eq!(req.tool, "agents");
                Box::pin(async move { allow })
            }))
        };

        // 1) Declining consent denies the call and logs ToolDenied.
        let mut denied_orch = make_orch(false);
        denied_orch
            .run_task(&TaskSpec::new("t-deny", "widen"))
            .await
            .unwrap();
        assert!(denied_orch.ledger().entries().iter().any(|e| {
            e.kind == EventKind::ToolDenied
                && e.payload.get("tool").and_then(Value::as_str) == Some("agents")
        }));

        // 2) Approving consent retries under with_consent_approved without ExecPrefix grant.
        let mut allowed_orch = make_orch(true);
        allowed_orch
            .run_task(&TaskSpec::new("t-allow", "widen"))
            .await
            .unwrap();
        assert!(allowed_orch.ledger().entries().iter().any(|e| {
            e.kind == EventKind::ToolExecuted
                && e.payload.get("tool").and_then(Value::as_str) == Some("agents")
                && e.payload.get("ok").and_then(Value::as_bool) == Some(true)
        }));
    }
    #[tokio::test]
    async fn oversized_non_fs_tool_output_spills_with_schema_and_batch_guard_respects_exemptions() {
        use saydo_gemini::ToolDescriptor;
        use saydo_tools::{Tool, ToolFuture, ToolOutput};

        struct MockBigMcp;
        impl Tool for MockBigMcp {
            fn descriptor(&self) -> ToolDescriptor {
                ToolDescriptor {
                    name: "mcp".to_owned(),
                    summary: "Mock MCP".to_owned(),
                    actions: vec!["tools".to_owned(), "call".to_owned()],
                }
            }
            fn schema(&self) -> ToolSchema {
                ToolSchema {
                    name: "mcp".to_owned(),
                    description: "Mock MCP".to_owned(),
                    parameters: json!({"type": "object"}),
                }
            }
            fn execute<'a>(&'a self, args: Value, _sentinel: &'a Sentinel) -> ToolFuture<'a> {
                Box::pin(async move {
                    let count = args["count"].as_u64().unwrap_or(50) as usize;
                    let items: Vec<Value> = (0..count)
                        .map(|i| {
                            json!({ "id": i, "title": format!("item-{i}"), "body": "x".repeat(80) })
                        })
                        .collect();
                    let body = serde_json::to_string(&json!({ "items": items })).unwrap();
                    Ok(ToolOutput::ok(body))
                })
            }
        }

        let dir = tempdir().unwrap();
        let mut tools = ToolRegistry::with_standard_tools(dir.path());
        tools.register(MockBigMcp);
        let frame = mk_frame(&tools);
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();

        // Turn 1: one single large `mcp.call` (> 2,000 chars) spills with JSON schema.
        // Turn 2: two parallel `mcp.call` (each ~1,600 chars, under single cap 2,000, but
        // combined > batch cap 2,400) + one exempt `mcp.tools` call.
        let adapter = Arc::new(saydo_gemini::MockScriptedAdapter::new(vec![
            reply(
                "",
                vec![call("c1", "mcp", json!({"action": "call", "count": 40}))],
            ),
            reply(
                "",
                vec![
                    call("c2", "mcp", json!({"action": "call", "count": 12})),
                    call("c3", "mcp", json!({"action": "call", "count": 12})),
                    call("c4", "mcp", json!({"action": "tools", "count": 12})),
                ],
            ),
            reply("Inspected spilled outputs.", Vec::new()),
        ]));

        let config = OrchestratorConfig {
            max_tool_output_chars: 2_000,
            max_turn_tool_output_chars: 2_400,
            spill_large_outputs: true,
            ..OrchestratorConfig::default()
        };
        let mut orch = Orchestrator::new(
            Arc::clone(&adapter),
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            config,
        );
        let out = orch
            .run_task(&TaskSpec::new("t-spill", "Query large MCP responses"))
            .await
            .unwrap();
        assert_eq!(out.status, TaskStatus::Completed);
        assert_eq!(out.prefix_drift_count, 0);
        assert!(
            out.spilled_outputs >= 2,
            "expected single + batch spill, got {}",
            out.spilled_outputs
        );
        assert!(out.saved_prompt_chars > 3_000);

        let reqs = adapter.recorded_requests();
        // Turn 1 output spilled to .saydo/dumps/*.json with schema preview.
        let turn1_out = &reqs[1].messages[2].tool_results[0].output;
        assert!(
            turn1_out.contains("[OUTPUT SPILLED: mcp.call"),
            "{turn1_out}"
        );
        assert!(turn1_out.contains(
            "Schema: { items: [{ body: string, id: integer, title: string }] (len=40) }"
        ));

        // Turn 2: `mcp.tools` (c4) was exempt from spill, while at least one `mcp.call` spilled.
        let turn2_results = &reqs[2].messages[4].tool_results;
        assert!(!turn2_results[2].output.contains(SPILLED_OUTPUT_PREFIX));
        assert!(
            turn2_results[0].output.contains(SPILLED_OUTPUT_PREFIX)
                || turn2_results[1].output.contains(SPILLED_OUTPUT_PREFIX)
        );
    }

    #[tokio::test]
    async fn batch_spilling_never_expands_medium_outputs() {
        struct MediumTool;
        impl saydo_tools::Tool for MediumTool {
            fn descriptor(&self) -> saydo_gemini::ToolDescriptor {
                saydo_gemini::ToolDescriptor {
                    name: "mcp".to_owned(),
                    summary: "Medium mock MCP".to_owned(),
                    actions: vec!["call".to_owned()],
                }
            }
            fn schema(&self) -> ToolSchema {
                ToolSchema {
                    name: "mcp".to_owned(),
                    description: "Medium mock MCP".to_owned(),
                    parameters: json!({"type": "object"}),
                }
            }
            fn execute<'a>(
                &'a self,
                _args: Value,
                _sentinel: &'a Sentinel,
            ) -> saydo_tools::ToolFuture<'a> {
                Box::pin(async move { Ok(saydo_tools::ToolOutput::ok("a".repeat(700))) })
            }
        }

        let dir = tempdir().unwrap();
        let mut tools = ToolRegistry::with_standard_tools(dir.path());
        tools.register(MediumTool);
        let frame = mk_frame(&tools);
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();

        let adapter = Arc::new(saydo_gemini::MockScriptedAdapter::new(vec![
            reply(
                "",
                vec![
                    call("c1", "mcp", json!({"action": "call"})),
                    call("c2", "mcp", json!({"action": "call"})),
                ],
            ),
            reply("Done.", Vec::new()),
        ]));

        let config = OrchestratorConfig {
            max_tool_output_chars: 2_000,
            max_turn_tool_output_chars: 1_000,
            spill_large_outputs: true,
            ..OrchestratorConfig::default()
        };
        let mut orch = Orchestrator::new(
            Arc::clone(&adapter),
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            config,
        );
        let out = orch
            .run_task(&TaskSpec::new("t-medium", "Medium outputs"))
            .await
            .unwrap();
        assert_eq!(out.spilled_outputs, 0);
        let reqs = adapter.recorded_requests();
        for res in &reqs[1].messages[2].tool_results {
            assert!(!res.output.starts_with(SPILLED_OUTPUT_PREFIX));
            assert_eq!(res.output.len(), 700);
        }
    }

    #[tokio::test]
    async fn shared_drift_guard_flags_session_prefix_change_and_history_compaction() {
        let dir = tempdir().unwrap();
        let guard = Arc::new(PrefixDriftGuard::new());
        let tools1 = ToolRegistry::with_standard_tools(dir.path());
        let frame1 = PrefixFrame::new("System prompt v1", Vec::new(), tools1.compact_catalog());
        let sentinel1 = Sentinel::for_workspace(dir.path()).unwrap();
        let adapter1 = Arc::new(saydo_gemini::MockScriptedAdapter::new(vec![reply(
            "First.",
            Vec::new(),
        )]));
        let mut orch1 = Orchestrator::new(
            adapter1,
            sentinel1,
            tools1,
            frame1,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        )
        .with_drift_guard(Arc::clone(&guard), "cell-a:coordinator");
        let out1 = orch1
            .run_task(&TaskSpec::new("t-1", "Hello"))
            .await
            .unwrap();
        assert_eq!(out1.prefix_drift_count, 0);

        // Second run on the same session with a changed PrefixFrame (e.g. edited RULES.md).
        let tools2 = ToolRegistry::with_standard_tools(dir.path());
        let frame2 = PrefixFrame::new(
            "System prompt v2 (edited rules)",
            Vec::new(),
            tools2.compact_catalog(),
        );
        let sentinel2 = Sentinel::for_workspace(dir.path()).unwrap();
        let adapter2 = Arc::new(saydo_gemini::MockScriptedAdapter::new(vec![reply(
            "Second.",
            Vec::new(),
        )]));
        let mut orch2 = Orchestrator::new(
            adapter2,
            sentinel2,
            tools2,
            frame2,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        )
        .with_drift_guard(Arc::clone(&guard), "cell-a:coordinator");
        let out2 = orch2
            .run_task(&TaskSpec::new("t-2", "Follow-up"))
            .await
            .unwrap();
        assert_eq!(
            out2.prefix_drift_count, 1,
            "changed PrefixFrame across messages on the same session must record drift"
        );

        // Wrap-up turn (`tools_disabled = true`) must not trigger a false drift on the next message.
        let tools3 = ToolRegistry::with_standard_tools(dir.path());
        let frame3 = PrefixFrame::new(
            "System prompt v2 (edited rules)",
            Vec::new(),
            tools3.compact_catalog(),
        );
        let sentinel3 = Sentinel::for_workspace(dir.path()).unwrap();
        let adapter3 = Arc::new(saydo_gemini::MockScriptedAdapter::new(vec![
            reply("", vec![call("c1", "fs", json!({"action": "list"}))]),
            reply("Wrapped up on last turn.", Vec::new()),
        ]));
        let mut orch3 = Orchestrator::new(
            adapter3,
            sentinel3,
            tools3,
            frame3.clone(),
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        )
        .with_drift_guard(Arc::clone(&guard), "cell-a:coordinator");
        let mut wrap_task = TaskSpec::new("t-3", "Two-turn wrap-up");
        wrap_task.max_turns = 2;
        let out3 = orch3.run_task(&wrap_task).await.unwrap();
        assert_eq!(out3.prefix_drift_count, 0);

        let tools4 = ToolRegistry::with_standard_tools(dir.path());
        let sentinel4 = Sentinel::for_workspace(dir.path()).unwrap();
        let adapter4 = Arc::new(saydo_gemini::MockScriptedAdapter::new(vec![reply(
            "Next message.",
            Vec::new(),
        )]));
        let mut orch4 = Orchestrator::new(
            adapter4,
            sentinel4,
            tools4,
            frame3,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        )
        .with_drift_guard(Arc::clone(&guard), "cell-a:coordinator");
        let out4 = orch4
            .run_task(&TaskSpec::new("t-4", "Next message"))
            .await
            .unwrap();
        assert_eq!(
            out4.prefix_drift_count, 0,
            "wrap-up turn with tools_disabled=true must not cause false drift on the next message"
        );
    }

    #[tokio::test]
    async fn plan_only_reply_is_nudged_and_marked_incomplete_if_still_no_tool() {
        let dir = tempfile::tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tools = ToolRegistry::with_standard_tools(dir.path());
        let frame = PrefixFrame::new("sys", Vec::new(), tools.compact_catalog());
        let plan = "I'll start by inspecting the repository structure and the target files.";
        let adapter = Arc::new(MockScriptedAdapter::new(vec![
            ModelResponse {
                text: plan.to_owned(),
                tool_calls: Vec::new(),
                usage: TokenUsage::default(),
                model_id: "m".to_owned(),
            },
            ModelResponse {
                text: plan.to_owned(),
                tool_calls: Vec::new(),
                usage: TokenUsage::default(),
                model_id: "m".to_owned(),
            },
        ]));
        let mut orch = Orchestrator::new(
            adapter,
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        );
        let outcome = orch
            .run_task(&TaskSpec::new("t-plan", "fix bug"))
            .await
            .unwrap();
        assert_eq!(outcome.status, TaskStatus::Incomplete);
        assert_eq!(outcome.turns_executed, 2);
        assert!(
            orch.ledger().entries().iter().any(
                |e| e.kind == EventKind::SteeringInjected && e.payload["reason"] == "plan_only"
            )
        );
    }

    #[tokio::test]
    async fn ledger_scrubs_unregistered_secrets_in_prompt_and_model_text() {
        let dir = tempfile::tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tools = ToolRegistry::with_standard_tools(dir.path());
        let frame = PrefixFrame::new("sys", Vec::new(), tools.compact_catalog());
        let canary = "sk-proj-1234567890abcdefghijklmnop";
        let adapter = Arc::new(MockScriptedAdapter::new(vec![ModelResponse {
            text: format!("Done. Found key {canary}"),
            tool_calls: Vec::new(),
            usage: TokenUsage::default(),
            model_id: "m".to_owned(),
        }]));
        let mut orch = Orchestrator::new(
            adapter,
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            OrchestratorConfig::default(),
        );
        let _ = orch
            .run_task(&TaskSpec::new("t-sec", format!("check {canary}")))
            .await
            .unwrap();
        for entry in orch.ledger().entries() {
            let raw = entry.payload.to_string();
            assert!(
                !raw.contains(canary),
                "ledger entry {:?} leaked secret: {raw}",
                entry.kind
            );
        }
    }

    #[test]
    fn ui_crew_tools_are_only_hydrated_when_mentioned() {
        assert!(is_ui_crew_tool("agents"));
        assert!(is_ui_crew_tool("a2ui"));
        assert!(!is_ui_crew_tool("fs"));
        assert!(!task_mentions_ui_or_crew(&TaskSpec::new(
            "t1",
            "who are you"
        )));
        assert!(task_mentions_ui_or_crew(&TaskSpec::new(
            "t2",
            "create a new team agent"
        )));
    }
}
