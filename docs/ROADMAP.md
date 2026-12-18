# Valence Roadmap

## v0.1: core harness and orchestrator (done)
- Pure-Rust 2024 workspace of 7 crates (`#![forbid(unsafe_code)]`)
- `valence-core`: `ElementTier`, `GoalLineage`, `BudgetBreaker`, SHA-256 `EventLedger`, ShareGPT export
- `valence-sentinel`: deny-by-default `SentinelPolicy`, path jail, `SecretVault` with surrogate handles and output scrubbing
- `valence-gemini`: `PrefixFrame` and `PrefixCompiler`, `Gemini4Adapter` (Interactions and generateContent), `MockScriptedAdapter`
- `valence-tools`: `fs`, `shell`, `memory` (with offline `dream`), `skill` (`SKILL.md`, drafts in quarantine)
- `valence-orchestrator`: `TriElementRouter`, `Orchestrator`, shared-prefix `fork_workers`, `HeartbeatScheduler`, sidecar export
- `valence-ui` and `valence-cli`: embedded web UI and command line

## v0.2: co-workers, advisors and lower token cost (done on this branch)
- Agent kinds: co-worker (acts) and advisor (reads and reviews); agent icons; create, edit and remove agents in the UI
- Advisor consults through the `advisor` pseudo-tool, with modes off, on demand and automatic
- Plan mode (read-only plan, then approve) and peer review with at most one revision
- Token savings: tool output clipping, prune-first context compaction, a final turn with tool calling switched off, a final answer reserved in USD and tokens, chat memory with a cache-stable window
- `mcp` tool (stdio and Streamable HTTP, sessions kept between calls, paged tool lists) with a built-in preset for `codebase-memory-mcp` as the code graph; the UI indexes the folder
- Team room with shared memory, Plan first and one Second opinion per round; chats run side by side
- Remote UI access with a login token and a host list
- Six ready-made skill templates adapted from mattpocock/skills
- Hardening: loopback-only UI with origin checks, protected control files, path-jail and vault fixes, torn-ledger recovery
- Gemini adapter aligned with the documented stateless Interactions request shape; thought signatures replayed

## v0.3: a choice per agent and a screen agent (done on this branch)
- Provider, model id and effort per agent (`ModelChoice`), in the UI, the HTTP API, the `agents` tool (model and effort only) and `valence run --model --effort`
- `BackendRouter`: agents in one run or one team room can use different backends
- Local CLIs other than `agy` now receive the pinned model and effort, and the ledger no longer names an `agy` model for them
- Freefall as a built-in MCP preset behind the **Screen agent** switch; read-only agents can look, never act

## Next
Candidates from the ideation run in `docs/ideation/runs/2026-12-15-harness-features/report.md`, in its tournament order. The first one is built; the others are not.
1. Reserved final answer (built)
2. Advice memory: reuse an advisor answer while the question and the files it cites are unchanged
3. Workspace reconciliation: a scheduled job without a model call that reports disk changes the ledger does not explain
4. Navigated batch: one declarative list of tool calls, only the last result returns to the prompt
5. Blast-radius feed-forward: raise the model tier early when the code graph says a write has many dependents

Also open:
- Run and verify the live Gemini path end to end; persist thought signatures across restarts
- Run a pinned model and effort against the real `codex` and `gemini` CLIs; price turns by provider instead of by tier
- Run the Freefall preset against an installed Freefall; pass its screenshot to models that take images
- Streaming replies in the UI (server-sent events) and a stop button
- MCP: idle timeout for kept sessions, streamed HTTP replies, a check against a third-party HTTP server
- A ledger lock across processes, so the UI and the command line can share a Cell
- OS-level sandbox around `shell` (Windows Job Objects, Linux namespaces and seccomp)
- Ed25519-signed ledger entries for multi-host use
