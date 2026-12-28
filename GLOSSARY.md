# Saydo Domain Glossary

Canonical domain language for Saydo. Terms defined here carry one strict meaning across all modules, documentation, and decisions.

---

### `ACP` (Agent Client Protocol)
A JSON-RPC 2.0 protocol over stdio used by local coding agents (`pi-acp`, `claude-agent-acp`, `cline --acp`, `bob acp`, `kilo acp`, `cursor-agent acp`, `opencode acp`). Saydo opens a one-shot session per turn, streams `agent_message_chunk` replies, and rejects or cancels permission requests from the agent.

### `Adapter Seam`
The boundary separating agent orchestration from external model providers. Any model backend that fulfills the seam's request-and-response contract is interchangeable without altering orchestration, security, or ledger logic.

### `Advisor`
Two related things with one purpose, a second opinion from a stronger model without moving the whole task to it. As a **consult**, a working agent asks one short question through the `advisor` pseudo-tool and gets one compact answer; consults are capped per task and charged to their own budget line. As an **agent kind**, an advisor is a team member that only reads and reviews, and never changes files.

### `Agent Template`
A reusable blueprint for an agent—its role, instructions, kind, tier, spending limit, skills, and optional paused Routine—without chat history, folder paths, or credentials.

### `Budget Breaker`
A hard expenditure circuit breaker enforcing maximum dollar and total-token ceilings both per individual worker and across an entire task tree. It trips before a model invocation can exceed its ceiling.

### `Capability Grant`
An explicit, least-privilege authorization allowing a specific action within bounded parameters—such as reading a jailed directory subtree, writing a jailed target, executing an allowlisted command prefix, reaching a named host, or substituting a named secret handle for an authorized tool and target.

### `Cell`
An isolated execution workspace governed by one policy boundary, one persistent memory store, one skill library, and one append-only event ledger.

### `Code Graph`
A structural index of the code in a Cell (symbols, callers, dependencies) served by an external MCP server. Agents query it instead of reading whole files. It is off until the operator switches it on.

### `Coding Mode`
One of four minimal prompt modes for the embedded `Coder` agent (`code`, `ask`, `debug`, `review`). `ask` and `review` run under a read-only Sentinel Policy; `code` and `debug` allow targeted `fs.edit` writes and nudge once for verification after editing.

### `VCS Tool`
The lightweight `vcs` tool (`status`, `diff`, `log`, `restore`) backed by the installed `git` executable with no bundled `gitoxide` crate. Read actions work in read-only turns; `restore` accepts one Sentinel-authorized relative file path and records a file receipt.

### `Context Compaction`
Dropping old tool output from the conversation once it grows past a threshold, while keeping the most recent messages and every decision the model made. No model call is spent on it.

### `Co-worker`
The default agent kind: it reads, writes and runs allowed commands to carry out a task.

### `Dream Cycle`
An offline consolidation pass over recorded episodic observations that deduplicates entries, promotes recurring patterns into durable long-term memory, and synthesizes candidate skill drafts into quarantine without burning model-turn tokens during active execution.

### `Element Tier`
One of the three ordered reasoning strata of Gemini 4:
- **Hydrogen**: Fast, high-throughput, 1M-context execution tier for routine turns and parallel worker fans.
- **Carbon**: Intermediate analytical tier for verification, complex schema hydration, and recovery from repeated errors.
- **Neon**: Deep frontier reasoning tier reserved for architectural planning, deadlock resolution, and high-stakes safety reviews.

### `Event Ledger`
An append-only, cryptographically hash-chained sequence of domain events recording every task start, model invocation, tier transition, capability decision, tool execution, steering update, subagent fork, budget halt, memory consolidation, and completion. It serves simultaneously as the durability log, tamper-evident audit trail, replay tape, and trajectory export source.

### `Goal Lineage`
The hierarchical chain connecting an individual task back through its parent task, parent goal, and overarching mission so every worker understands why its bounded action exists.

### `Goal Template`
A reusable outcome description with acceptance criteria and review settings, loaded in Plan Mode so nothing changes before operator approval.

### `Heartbeat`
A zero-idle waking schedule that evaluates due periodic tasks against current time and remaining budget, invoking the orchestrator only when work is genuinely due and burning zero tokens while idle. It is the clock that starts due Routines; people never see the word.

### `Routine`
A saved task of one folder, with its Schedule and the agent or team that does it. Each time it is due, the task arrives in that chat as a scheduled message.
_Avoid_: schedule (for the whole thing), job, automation, sidecar

### `Schedule`
The *when* of a Routine: the times it falls due, in this computer's local time.
_Avoid_: cron (that is one way to write a Schedule, not the thing itself)

### `Routine Run`
One time a Routine fell due: started, finished, failed, or missed because Saydo was not running or the previous Run still waited for the chat.

### `Library`
The operator's collection of ready-made and saved Templates—for agents, teams, goals, and workflows—usable across folders.

### `Live Turn`
A chat turn that is running now. `LiveTurns` knows which chats have one, holds the signal that stops each, keeps the numbered steps each has taken so far, and feeds all of it to the open pages as it happens. The interface calls a step a "step" and the list of them the working row.

### `Local CLI`
An agent program already installed and signed in on the machine (`agy`, `gemini`, `claude`, `codex`, `hermes`, `openclaw`, an `ACP` coding agent, or a custom binary) that Saydo runs as a model backend. It uses its own account and plan, so Saydo holds no key for it. Older code and command-line flags call it BYOA.

### `Main Model`
The model a folder uses for every request that names no provider of its own (`CellConfig.main_model`, a `ModelChoice`). It is picked from the model chip under the message box; the first model connected becomes the main model. It applies only when the engine is automatic: a request that names a provider, or an agent's own Model Choice, wins over it.

### `MCP Bridge`
The `mcp` tool. It reaches a configured Model Context Protocol server, a local program over stdio or an endpoint over Streamable HTTP, and lets an agent list and call that server's tools. A local server stays running between calls. Each server needs its own Capability Grant; an HTTP server also needs a grant for its host.

### `Model Choice`
An agent's own provider, model id and effort (`ModelChoice`). Each one is optional; what is not set follows the folder's Main Model and the Element Tier. The choice travels on every request and never enters the Prefix Frame, so agents with different choices still share one Prefix Fingerprint. A pinned model stays in place when the tier escalates.

### `Peer Review`
One review of a finished answer by a second agent, which replies APPROVE or REVISE with notes. A REVISE verdict gives the first agent exactly one revision.

### `Plan Mode`
A turn run under a read-only Sentinel Policy: the agent may inspect the Cell but cannot write files or run commands. Its reply is a plan that waits for the operator's approval.

### `Prefix Fingerprint`
A deterministic cryptographic digest uniquely identifying a compiled static prompt prefix. Two requests or workers sharing the same fingerprint are guaranteed to share an identical leading token prefix.

### `Prefix Frame`
The immutable, canonically ordered leading region of every prompt—composed of constitutional instructions, loaded skill summaries, and the compact tool index—explicitly separated from conversation turns, steering directives, and volatile runtime telemetry.

### `Provider Catalog`
The module that validates model provider credentials and endpoints, enforces endpoint safety, probes live model lists, and reports typed connection outcomes without exposing transport details to callers.

### `Reserved Final Answer`
A share of a task's budget held back, in USD and in tokens, for its last turn, where tool calling is switched off. When only the reserve is left the agent answers with what it has instead of being halted with nothing.

### `Desktop Computer Use`
Native embedded desktop vision (`xcap`) and Sentinel-gated GUI automation (`enigo`) built into Saydo with no external app required. Supports `Off`, `Observe`, `DryRun`, and `Control` modes, with automatic downgrade to `Observe` in read-only plan/advisor turns, automatic privacy redaction of sensitive windows, and an instant double-Esc disarm switch.

### `Desktop Safety Hold`
A deterministic Sentinel pause (`DesktopRiskClass`: `send`, `delete`, `pay`, `run`, `secret`) triggered before high-impact desktop actions such as sending mail or chat messages, deleting files, clicking payment buttons, interacting with password fields, or running commands in terminals. Requires explicit human **Allow once** confirmation via a one-shot `ComputerActionOnce` grant.

### `Tree-First UI Mapping`
Inspecting the foreground window's live interactive controls as a compact 2D spatial layout matrix and numbered element index (`e1..eN`) so agents can act via `click_element` and `type_element` without capturing a screenshot on every step, falling back to compressed screenshots only when controls are sparse.

### `MCP Server`
Saydo's standalone JSON-RPC 2.0 stdio server (`saydo mcp serve --dir <cell>`) exposing Sentinel-gated workspace and optional desktop tools to external coding agents (Claude Code, Codex, Cursor, Claude Desktop, VS Code), recording every call, output, and refusal in `.saydo/ledger.jsonl`.

### `Doctor & Privacy Audit`
The `saydo doctor [--privacy]` diagnostic command verifying Cell initialization, ledger hash-chain integrity, OS sandbox canary confinement, desktop readiness, and (with `--privacy`) listing local `.saydo/` file sizes alongside credential-scrubbed remote endpoints.

### `Input Lease`
The one right to send mouse and keyboard input to the desktop. A control command, or a whole `sequence`, holds it while it runs; agents working at the same time queue for it, and the receipt shows how long they waited (`input_wait_ms`). Stop or a 25 s hold limit cuts a command before its next step. Screenshots and non-desktop tools never wait for it. See ADR 0010.

### `Sentinel Policy`
The deny-by-default host authority governing a Cell. It mediates every filesystem, process, network, and credential boundary before execution and scrubs sensitive material from every returning observation.

### `Skill Capsule`
A self-contained, portable capability specification carrying metadata and procedural instructions. Newly auto-drafted capsules enter quarantine until explicitly reviewed and promoted.

### `Skill Template`
A ready-made Skill Capsule shipped inside the binary. The operator installs it by name, so it skips quarantine.

### `Surrogate Handle`
An opaque placeholder token exposed to the model in place of a real credential. The host resolves it solely at an authorized execution boundary and never permits the underlying secret value to enter prompt context or observations.

### `Team Template`
A reusable blueprint for a named team room carrying the blueprints of its member agents, skills, and optional paused Routine, without folder or worktree paths.

### `Workflow Template`
A reusable multi-step sequence of instructions—optionally addressing specific agents, bundling skills, or carrying a paused Routine—run step by step in a chat or on a schedule.

### `System Steering`
An append-only mid-run policy or escalation directive inserted after the conversation history rather than mutating the leading instructions, preserving prefix cache alignment while shifting subsequent model behavior.

### `Execution Gate`
The single pre-tool enforcement seam (`saydo_sentinel::ExecutionGate`) shared across the Orchestrator, MCP Server, and loopback proxy (`saydo proxy`). It combines `Sentinel Policy` checks (path jail, command allowlist, opt-in destructive-shell hard block) with `GateGuard` first-touch verification and parallel `batch-deny`.

### `GateGuard`
An opt-in pre-edit check inside `Execution Gate` that requires completed search or `Code Graph` caller-impact inspection before modifying a file (or public symbol) for the first time, and blocks same-file siblings—plus direct 1-hop `trace_path` neighbors when `Code Graph` is active—in the same parallel batch (`batch-deny`) after a first-touch denial.

### `Learning Pipeline`
The deep module (`saydo_tools::LearningPipeline`) bridging offline `Dream Cycle` consolidation, failure-to-candidate extraction from `.saydo/ledger.jsonl` into quarantined `SKILL.md` and `RULES.md` drafts, HMAC-signed `Candidate Spec` provenance (`.saydo/dream_candidates.json`), deterministic `Replay Evaluation`, `skill_scan` security gating, and atomic skill draft promotion.

### `Candidate Spec`
A SHA-256 content-addressed provenance record binding a Dream-drafted `Skill Capsule` to its canonical body, recent `Event Ledger` trace hashes, episodic or failure evidence, and `skill_scan` verdict. Stored in `.saydo/dream_candidates.json` with an HMAC-SHA256 signature keyed outside `.saydo/` so tampered, forged, or stripped drafts are refused before promotion.

### `Replay Evaluation`
A deterministic pre-promotion check (`ReplayEvaluation`) that scores a quarantined skill draft against recorded `.saydo/ledger.jsonl` traces—measuring addressed failures (`tool_denied`, `receipt.revert`, loop-detector trips), `skill_scan` risk, and regressions against previously successful tool calls—refusing promotion if the draft unconditionally bans a safe recorded tool.

### `Output Spilling`
Saving a large non-`fs` tool output to `.saydo/dumps/<hash>.<ext>` (capped at 1 MiB per file so `fs.read` and `fs.search` can inspect it) and returning a compact preview with an inferred JSON/JSONL schema to the model instead of flooding the context window.

### `Prefix Drift`
A mid-session change to a request's `Prefix Fingerprint` detected by the prefix-drift guard, signaling that the leading prompt bytes changed and the provider's KV cache will miss.

### `Workspace Memory Anchor`
A Turn-1 snapshot of `MEMORY.md`, `USER.md` (and SaydoClaw's `IDENTITY.md` / `HEARTBEAT.md`) pinned once at session start so mid-session file edits never mutate the `Prefix Frame` or earlier turns. Agents read live updates through the `memory` tool.

### `Harness Companion`
Drop-in safety and auditing modes for external coding-agent harnesses (such as Claude Code, Codex, Cursor, and OpenCode): `saydo doctor --harness-audit` scans `.claude/`, `.cursor/`, `.mcp.json`, skills, and hook scripts, while `saydo proxy --shield` runs a zero-config loopback DLP and destructive-shell firewall.

### `UI Canvas`
A built-in `Roam` panel plugin (`ui-canvas`) for inspecting sanitized HTML mockups across desktop and mobile (`393×852`) viewports, editing copy or styles inline, and exporting a structured `.edits.json` log for `Coder` to apply with SHA-256 receipts and one-click revert.

### `Context Profile` (`lean@1`)
A `saydo.json` setting (`context_profile`: `"full"` default or `"lean@1"`) controlling how many active `Skill Capsule` digests enter the immutable `Prefix Frame`. Under `lean@1`, at most 3 skills stay eager (pinning `gemini-4-cache` first) under a blocking 8,000-token prefix budget, and the remaining skills are deferred.

### `Deferred Skill Routing`
On-demand suggestion of `lean@1`-deferred skills via BOM-tolerant `.saydo/skill-triggers.json` keyword rules. Matched skill names are appended as a trailing `[ROUTED_SKILLS]` hint so the leading `Prefix Frame` and its KV cache stay unchanged.

### `Project Stack Detection`
Read-only inspection of top-level workspace manifests (`Cargo.toml`, `package.json`, `tsconfig.json`, `pyproject.toml`, `requirements.txt`, `setup.py`, `go.mod`, `composer.json`) returned as `detected_stack` (`ProjectStackReport`) on `GET /api/state` with suggested skill slugs and starter `RULES.md` defaults.
