# Valence Architecture & Alien-Space Discovery

## 1. Alien-Space Ideation Protocol (`/alien-space-ideation`)

### Step 1: Lock Constraints & Target
- **Target outcome:** Deliver a production-structured, memory-safe Rust 2024 agent harness and orchestrator (`Valence`) tailored to Gemini 4 (`gemini-4-hydrogen`, `gemini-4-carbon`, `gemini-4-neon`), achieving zero unsafe code, verified hash-chained durability, zero raw secret exposure, deterministic prefix-cache stability, and passing `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`.
- **Hard platform/physics limits:**
  - Gemini 4 implicit KV prefix caching gives up to 95% input cost reduction only when the leading prefix is byte-for-byte deterministic (`>= 4,096` tokens baseline, `>= 2,050` tokens incremental delta behavior). Any timestamp or mid-run system-prompt edit in the prefix invalidates the cache.
  - Windows + cross-platform single-binary portability (pure-Rust TLS and crypto, canonical path jailing handling Windows `\\?\` UNC prefixes and `..` escapes).
  - Strict `#![forbid(unsafe_code)]`, no `.unwrap()`/`.expect()` in production paths.
- **Unfair technical primitives:**
  - Rust 2024 type system + `tokio` lightweight concurrency (hundreds of subagents in one OS process with negligible RAM overhead vs Python/Node + Docker-per-bot).
  - Native Gemini 4 Tri-Element tier spread (`Hydrogen` / `Carbon` / `Neon`), Interactions API append-only `system_input` semantics, and Two-Stage Tool Retrieval.
- **Distribution realities:**
  - Solo builders and engineering teams drop one `valence` binary into a repo, run `valence init`, test offline via `--simulate`, plug in `GEMINI_API_KEY` for live Gemini 4 runs, or export least-privilege Antigravity `sidecar.json` automations.

---

### Step 2: Atomize Across Disjoint Silos (28 Deduplicated Atoms across 4 Silos)

**Silos:**
1. **LLM Agent Harnesses** (Agent Zero, Hermes, Goose, Rakazo, OpenMausBot)
2. **Distributed Governance & Security** (Meta Muse Sentinel, Paperclip, Block Buzz)
3. **LLM Inference Physics** (Gemini 4 KV prefix caching, Interactions API, Tool Retrieval, multi-tier routing)
4. **Systems Programming & Local Automation** (Rust 2024 safe kernel, SHA-256 hash chains, cron heartbeats, Antigravity sidecars)

| Axis | ID | Atom | Silo |
| :--- | :--- | :--- | :--- |
| **P (Primitive)** | P1 | Gemini 4 Tri-Element Tiers (`Hydrogen` / `Carbon` / `Neon`) | Inference Physics |
| | P2 | Gemini 4 Implicit Prefix Cache (95% discount) | Inference Physics |
| | P3 | Interactions API Append-Only `system_input` | Inference Physics |
| | P4 | Two-Stage Tool Catalog + Lazy Schema Hydration | Inference Physics |
| | P5 | Safe Rust 2024 (`#![forbid(unsafe_code)]`) + `tokio` | Systems |
| | P6 | SHA-256 Hash-Chained JSONL Event Log | Governance & Security |
| | P7 | Canonical Path-Traversal Jail + Allowlist Policy | Governance & Security |
| **S (Signal/Data)** | S1 | Prompt Prefix Fingerprint (`prefix_fingerprint`) | Inference Physics |
| | S2 | Cache-Hit Telemetry (`cachedContentTokenCount`) | Inference Physics |
| | S3 | Consecutive Error & Repeated Tool-Call Cycle Counters | Harnesses |
| | S4 | Episodic Observation Stream (`episodes.jsonl`) | Harnesses |
| | S5 | `SKILL.md` Frontmatter & Instruction Capsules | Harnesses |
| | S6 | Token & USD Cost Ledger per Actor | Governance & Security |
| | S7 | 5-Field Cron Schedule & Queue State | Systems |
| **M (Mechanism)** | M1 | Deterministic `PrefixCompiler` (Static Frame + Volatile Suffix) | Inference Physics |
| | M2 | Shared-Prefix Subagent Forking (Parallel KV Cache Reuse) | Inference Physics + Harnesses |
| | M3 | Escalating/De-escalating Tri-Element State Machine | Inference Physics + Governance |
| | M4 | Host-Side Surrogate Secret Substitution + Output Scrubbing | Governance & Security |
| | M5 | Unified Action-Dispatch Tool Consolidation (`fs`, `shell`, `memory`, `skill`) | Harnesses |
| | M6 | Offline Deterministic Dream Consolidation -> Quarantined Skill Drafts | Harnesses |
| | M7 | Zero-Idle Heartbeat + Least-Privilege Sidecar Blueprint Export | Systems |
| **D (Demand/Pain)** | D1 | Multi-turn agent loops burning 10x input tokens from cache busts | Inference Physics |
| | D2 | Prompt injection exfiltrating `.env` / API tokens through shell/HTTP tools | Governance & Security |
| | D3 | Runaway agent loops exhausting API spend overnight | Governance & Security |
| | D4 | Python/Node + per-agent Docker overhead slowing local orchestration | Systems |
| | D5 | Deadlocked cheap models vs overpaying frontier models for routine edits | Inference Physics |
| | D6 | Silent background cron failures and permission mismatches | Systems |
| | D7 | Lack of verifiable audit trails and fine-tuning trajectories | Harnesses |

---

### Step 3: Map High-Availability Gravity (Baseline Exclusion)
Mainstream clichés rejected as the crowded center:
1. Single-model Python ReAct loop wrapping OpenAI/Gemini SDK with `eval`/shell.
2. Static LLM router classifying prompt once up front (`small` vs `large`) with no mid-run escalation.
3. Dumping raw `OPENAI_API_KEY`/`GEMINI_API_KEY` into subprocess `.env` inside Docker.
4. Full JSON schemas of 40 tools stuffed into every system prompt turn with a live `DateTime::now()` header.
5. Separate database + audit logger + telemetry DB + JSONL trajectory exporter.
6. Always-on polling daemon waking an LLM every 5 minutes even with an empty queue.

---

### Step 4: Sample the Alien Frontier ($\beta$-Sweep)

Scoring: $\text{AlienScore}(\beta) = (1 - \beta)\,C + \beta\,(11 - A)$. Threshold: $C \ge 7$.

| # | Tuple (`P + S + M + D`) | Silos Crossed | $C$ | $A$ | Silo Barrier ($A \le 5$) | $\beta=0.4$ (Near) | $\beta=0.7$ (Deep) |
| :- | :--- | :--- | :-: | :-: | :--- | :-: | :-: |
| **1** | `P2+P3 + S1+S2 + M1+M2 + D1` (Cache-Physics Prefix Compiler + Shared-Prefix Forking) | Inference + Harnesses | **10** | **2** | Harness builders rarely inspect KV-cache prefix hashing or share prefixes across concurrent subagents | **9.6** | **9.3** |
| **2** | `P1+P5 + S3+S6 + M3 + D3+D5` (Tri-Element Escalating Router + Budget Breaker) | Inference + Governance + Systems | **9** | **3** | Static model routers don't track per-turn error cycles or automatically de-escalate back to cheap tiers | **8.6** | **8.3** |
| **3** | `P5+P7 + S6 + M4 + D2` (Safe-Rust Sentinel Surrogate Secret Kernel) | Governance + Systems | **10** | **3** | Most OSS agent repos rely on Docker isolation instead of host-side surrogate token swapping + output scrubbing | **9.2** | **8.7** |
| **4** | `P6+P5 + S4+S6 + M6 + D7` (Single Hash-Chained Ledger for Crash, Audit, Replay, ShareGPT) | Governance + Harnesses | **9** | **3** | Telemetry, audit, and RL trajectory export are almost always built as 3 disconnected pipelines | **8.6** | **8.3** |
| **5** | `P4 + S5 + M5+M6 + D1` (Two-Stage Tool Retrieval + Dream-Synthesized Quarantined `SKILL.md`) | Inference + Harnesses | **9** | **4** | Few connect lazy schema hydration with offline pattern mining into quarantined skills | **8.2** | **7.7** |
| **6** | `P5+P7 + S7 + M7 + D3+D6` (Zero-Idle Rust Heartbeat + Least-Privilege Sidecar Exporter) | Systems + Governance | **8** | **4** | Cron daemons usually burn LLM tokens polling or ask for wildcard `command(*)` permissions | **7.6** | **7.3** |
| **7** | `P1 + S1 + M2 + D4` (In-Process `tokio` Swarm Forking with Zero Container Startup) | Systems + Inference | **8** | **4** | Multi-agent frameworks equate isolation with spawning heavy containers | **7.6** | **7.3** |
| **8** | `P6 + S2 + M1 + D1` (Cache-Advisory Telemetry Logged Per Turn in Hash Chain) | Inference + Governance | **8** | **3** | Cache miss diagnostics are treated as ephemeral stdout logs rather than replayable ledger events | **8.0** | **8.0** |
| **9** | `P3 + S3 + M3 + D5` (Append-Only `SystemSteering` on Tier Escalation Without Cache Bust) | Inference + Harnesses | **9** | **2** | Almost every harness mutates `system_instruction` on escalation, destroying 95% prefix savings | **9.0** | **9.0** |
| **10** | `P7 + S5 + M4+M6 + D2` (Quarantined Draft Skills Blocked From `ExecPrefix` Until Human Promotion) | Governance + Harnesses | **8** | **3** | Self-improving agents let auto-written skills execute immediately without capability gating | **8.0** | **8.0** |
| **11** | `P1+P6 + S6 + M3 + D3` (Goal-Lineage-Aware Cost Attribution Inside Hash Ledger) | Governance + Inference | **8** | **4** | Cost trackers sum API bills globally without causal task/goal attribution | **7.6** | **7.3** |
| **12** | `P4+P5 + S1 + M5 + D4` (Unified 4-Tool Action Dispatch Surface in Pure Rust) | Harnesses + Systems | **8** | **5** | Rust agent kits still expose 25+ individual tool schemas bloating prompt prefixes | **7.2** | **6.7** |

*(Top 5 candidates — #1, #9, #3, #2, #4 — dominate both Near-Alien and Deep-Alien regimes and are all unified inside Valence.)*

---

### Step 5: Grounding Audit & Graveyard Gate
- **Exact-job check & substitutes:** Existing alternatives (Agent Zero, Hermes, Goose, Paperclip, OpenMausBot) are predominantly Python/TypeScript, single-tier or static-router, lack Gemini 4 prefix-pinning compilers, and leave raw credentials inside container env vars. Goose (`aaif-goose/goose`) is Rust-based and MCP-native, proving Rust viability for local agents, but does not implement Tri-Element escalation, prefix-fingerprint subagent cache sharing, surrogate secret firewalls, or hash-chained ShareGPT ledgers.
- **Legal/technical gate:** All Gemini 4 calls target documented Google `generativelanguage.googleapis.com/v1beta` endpoints via user-supplied `GEMINI_API_KEY`; no undocumented APIs or credential bypassing. Sidecar blueprints are exported purely as files/stdout and never auto-enabled.
- **Kill criterion & 48-hour validation test:**
  - *Kill criterion:* If adding `SystemSteering` or incrementing turns alters `prefix_fingerprint`, if `Sentinel` ever leaks a registered secret string in tool outputs or logs, or if single-byte ledger edits pass `verify_chain()`, the core premise fails.
  - *48-hour test:* Automated Rust unit & integration test suite proving invariant preservation offline (`cargo test`) + `--simulate` end-to-end CLI verification + optional live `GEMINI_API_KEY` `interactions` smoke call.

---

## 2. System Dataflow & Module Architecture

```mermaid
flowchart TD
    User["User / Heartbeat / CLI"] --> Orch["valence-orchestrator<br/>(TriElementRouter + BudgetBreaker)"]
    Orch -->|"1. Check USD/token ceiling"| Budget["BudgetBreaker"]
    Orch -->|"2. Compile static prefix + steering + suffix"| Prefix["valence-gemini::PrefixCompiler"]
    Prefix -->|"3. Invoke Hydrogen / Carbon / Neon"| Adapter["ModelAdapter Seam<br/>(Gemini4Adapter / MockScriptedAdapter)"]
    Adapter -->|"4. ToolCall"| Registry["valence-tools::ToolRegistry<br/>(fs, shell, memory, skill)"]
    Registry <-->|"5. Authorize path/cmd + swap {{SECRET:x}} + scrub output"| Sentinel["valence-sentinel::Sentinel<br/>(SentinelPolicy + SecretVault)"]
    Orch -->|"6. Append SHA-256 chained event"| Ledger["valence-core::EventLedger<br/>(.valence/ledger.jsonl)"]
    Orch -->|"fork_workers (shared PrefixFrame)"| Workers["Parallel Hydrogen Subagents"]
    Workers --> Prefix
    Ledger -->|"dream / export-sharegpt"| Artifacts["MEMORY.md / skills/drafts/ / ShareGPT JSONL"]
```

---

## 3. Tri-Element Escalation State Machine

```mermaid
stateDiagram-v2
    [*] --> Hydrogen: Default routine task
    Hydrogen --> Carbon: requires_verification OR<br/>consecutive_errors == 2 OR<br/>schema_complexity_high
    Carbon --> Neon: consecutive_errors >= 3 OR<br/>repeated_tool_cycle_detected
    Hydrogen --> Neon: explicit Neon request / high-stakes architectural review
    Carbon --> Hydrogen: 2 consecutive clean tool successes
    Neon --> Hydrogen: 2 consecutive clean tool successes
```

Crucially, every escalation emits a `TierEscalated` event to the `EventLedger` and appends a `SystemSteering` entry **after** the conversation history—leaving the `PrefixFrame` and its `prefix_fingerprint` untouched so Gemini 4 retains cached KV states across tier transitions.

---

## 4. Gemini 4 Cache-Physics Layout

```text
+------------------------------------------------------------------+
| 1. PrefixFrame (IMMUTABLE, sorted canonical JSON -> SHA-256)     |
|    - Constitution & safety rules                                 |
|    - Loaded Skill Capsule summaries                              |
|    - Stage-1 compact ToolDescriptor catalog (no bloated schemas) |
+------------------------------------------------------------------+
| 2. Append-Only Conversation Turns + Hydrated Schemas             |
|    - User task + GoalLineage                                     |
|    - Model responses + ToolCalls + scrubbed ToolResults          |
+------------------------------------------------------------------+
| 3. Append-Only SystemSteering (escalation / policy updates)      |
|    - Never edits PrefixFrame -> preserves prefix cache!          |
+------------------------------------------------------------------+
| 4. VolatileSuffix (strictly at the trailing edge)                |
|    - Current timestamp, remaining budget USD, active ElementTier |
+------------------------------------------------------------------+
```

---

## 5. Sentinel Threat Model

1. **Prompt Injection Trying to Read Outside Workspace:** `fs` tool calls `Sentinel::authorize_path_read` / `authorize_path_write`, which canonicalizes existing ancestors, normalizes `..` segments, strips/matches Windows UNC prefixes cleanly, and rejects anything outside `workspace_root` (or outside explicit `ReadPath`/`WritePath` grants).
2. **Credential Exfiltration via Shell or Logs:** Raw secrets live only in `SecretVault` (whose `Debug` impl redacts values). Prompts only ever see `{{SECRET:handle}}`. Even if a tool echoes a resolved secret into stdout/stderr, `Sentinel::scrub_observation` replaces every raw secret value with `[REDACTED:<handle>]` before it ever reaches the LLM context or the `EventLedger`.
3. **Self-Modified Skill Privilege Escalation:** `memory dream` and `skill propose_draft` write new `SKILL.md` files strictly into `skills/drafts/` (quarantined), never granting `ExecPrefix` or `SecretAccess` capabilities automatically.

---

## 6. Antigravity `/automation` Integration

`valence heartbeat --export-sidecar` outputs a least-privilege Antigravity `sidecar.json` blueprint using:
- `"builtin": "schedule"`
- Positional `args`: `["CRON_TZ=<IANA> <5-field>", "agentapi", "new-conversation", "--", "<prompt>"]`
- `"restart_policy": "always"`
- Explicit `agent_permissions.access_grants` (never `command(*)` or `read_file(/)`)

Valence never modifies `~/.gemini/config/` or auto-enables sidecars; operators inspect and enable the automation explicitly in the Antigravity Automations dashboard.

## 7. The agent loop since v0.2

One turn of `Orchestrator::run_task`, in order:

1. **Budget check.** `BudgetBreaker::check_can_proceed` refuses the turn when the limit is already reached.
2. **Compaction.** If the conversation is longer than `compact_after_chars`, old tool output is replaced by stubs (`ContextCompacted`). No model call.
3. **Tools on or off.** Tools are withheld on the last allowed turn, and as soon as only the reserved share of the budget is left (`final_answer_reserve`). The agent is then told to answer with what it has.
4. **Compile.** `PrefixCompiler` puts the pinned prefix first, then the conversation, then steering, then the volatile suffix. All tool schemas are declared on every turn so the prefix stays cacheable; the answer turn (last turn, or budget down to the reserve) keeps them and switches tool calling off.
5. **Model call.** Cost is recorded even when the call trips the breaker: a paid answer is kept.
6. **Tool calls.** Each call passes the Sentinel, runs, and has its output scrubbed and clipped (`max_tool_output_chars`). The pseudo-tool `advisor` is answered by one compact request to the advisor tier instead of a tool.
7. **Routing.** `TriElementRouter` observes errors, repeated calls and tool variety. In advisor mode `auto`, a pending move to Neon becomes one advisor consult and the loop is held at Carbon.

While it runs, the loop reports each step to a `ProgressSink`: `thinking`, `thought` (text the model wrote next to a tool call), `action`, `action_done` and `answer` (the whole answer, as soon as the task has one). Every step is scrubbed by the Sentinel first. In the UI server the sink belongs to `LiveTurns` (`valence-ui/src/live.rs`), the module that holds the running chat turns: it numbers the steps of a turn, keeps the last 200 for a page that opens late, and publishes them with turn starts, turn ends and stored messages on one feed. `GET /api/events` sends that feed to the browser as server-sent events; nothing is polled. A change is published while the turn table is locked, and a new watcher takes its snapshot under the same lock, so it sees each step exactly once.

Around the loop, the UI server adds chat memory (earlier turns replayed in a block-stable window; in the team room with each reply marked by its author), plan mode (the same loop under `SentinelPolicy::read_only()`, which also narrows MCP servers to their read-only tools), and peer review (one extra call, at most one revision). Decisions: ADR 0005 to 0008.

### Provider, model and effort per agent

`AgentProfile` carries a `ModelChoice` (provider, model id, effort), copied into `TaskSpec::choice` and from there onto every `ModelRequest`. The choice is set after `PrefixCompiler::compile`, so it changes where a request goes and never the prefix.

- **Effort.** A pinned effort replaces the one `TriElementRouter` derives from the tier.
- **Model.** `ModelRequest::model_id()` returns the pinned id, else the tier's. The router keeps moving the tier (steering, advisor consults, price), but a pinned model is not swapped.
- **Provider.** The UI server builds one `BackendRouter` per run. It sends a request to the backend its agent pinned, else to the folder's main model (`CellConfig.main_model`, used only when the run's backend is automatic), else to the run's backend (Gemini API with a key, else the Cell's CLI). One orchestrator can therefore serve a team room whose agents use different backends.
- **Adapters.** `BackendRouter::adapter_for` maps a provider to one of four adapters: `Gemini4Adapter`; `AnthropicAdapter` (Messages API, prompt caching on the system block, adaptive effort on 4.6+ models, server-side fallbacks on the 5.x models); `OpenAiCompatAdapter` (OpenAI, OpenRouter, Ollama and any compatible endpoint); and the local CLI adapter. Gemini and Anthropic have a tier ladder; the others need an exact model id and fail with `ProviderError::NoModel` otherwise.
- **Catalog.** `valence-gemini::catalog` lists each provider's models for the model menu, normalises a pasted base URL (drops `/chat/completions` and the like, adds `/v1`), refuses link-local and metadata hosts and a key sent over plain HTTP to a public host, and treats 401/403 (Gemini: 400 `API_KEY_INVALID`) as a rejected key. A key is stored, in memory only, after the provider has accepted it.
- **Drafts.** `Orchestrator::generate_live` wraps each model call in `valence_gemini::with_draft_sink` (a Tokio task-local). An adapter that streams pushes text into a `DraftWriter`, which passes the visible part (text before any `valence_tool` block) on at most every 120 ms; the engine turns it into a `draft` progress step and `LiveTurns` keeps only the latest draft per agent. Only the Claude Code CLI streams today.
- **Cost.** A local CLI reports its model as `<cli>:<model>` (for example `claude-code:claude-haiku-5-5`); `rates_for_model` treats it as free because it runs on the user's plan. `rates_for_model` prices Claude models from a fixed table and Ollama as free; any other model is estimated at its tier's Gemini rates.
- **Effort per model.** `Provider::effort_levels(model)` lists the levels a provider and model take (Claude through `claude_takes_effort`). `ModelChoice::validated` refuses any other level, and `/api/models` sends the list with each provider and each listed model so the menu and the agent dialog offer only those. `POST /api/agents/{id}/model` saves one agent's choice from the model menu in its chat; `POST /api/models/main` saves the folder's.
- **One-shots.** An advisor consult keeps the agent's provider and drops its model and effort; a peer review uses the reviewer's whole choice.
- **Trust.** The provider decides which local program runs, so only the operator sets it (UI and HTTP API). The `agents` tool sets model and effort and refuses a provider. A model id is validated where it enters, because it becomes a process argument and a URL path segment.

### Desktop computer use

`ComputerTool` in `valence-tools` provides embedded desktop vision and Sentinel-gated mouse/keyboard control directly inside Valence (no external service needed). `Sentinel` enforces `ComputerUseObserve` (screenshots, windows, cursor position) vs `ComputerUseControl` (window focus, smooth cursor glide, clicks, drags, typing, hotkeys, batched sequences), downgrading read-only turns to Observe.

The earlier sections describe the v0.1 design and its first ideation pass. The second ideation run, with its catalogue, scores and critique, is in `docs/ideation/`.
