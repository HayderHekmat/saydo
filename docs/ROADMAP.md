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
- Token savings: tool output clipping, prune-first context compaction, a tool-less final turn, a reserved final answer, chat memory with a cache-stable window
- `mcp` tool (stdio) with a built-in preset for `codebase-memory-mcp` as the code graph
- Six ready-made skill templates adapted from mattpocock/skills
- Hardening: loopback-only UI with origin checks, protected control files, path-jail and vault fixes, torn-ledger recovery
- Gemini adapter aligned with the documented stateless Interactions request shape; thought signatures replayed

## Next
Candidates from the ideation run in `docs/ideation/runs/2026-12-15-harness-features/report.md`, in its tournament order. The first one is built; the others are not.
1. Reserved final answer (built)
2. Advice memory: reuse an advisor answer while the question and the files it cites are unchanged
3. Workspace reconciliation: a scheduled job without a model call that reports disk changes the ledger does not explain
4. Navigated batch: one declarative list of tool calls, only the last result returns to the prompt
5. Blast-radius feed-forward: raise the model tier early when the code graph says a write has many dependents

Also open:
- Run and verify the live Gemini path end to end; persist thought signatures across restarts
- Streaming replies in the UI (server-sent events) and a stop button
- MCP: keep servers running between calls, result paging, Streamable HTTP transport
- Keep tool schemas on the answer turn and switch tool calling off through the provider's tool configuration, so that prompt stays cached
- OS-level sandbox around `shell` (Windows Job Objects, Linux namespaces and seccomp)
- Ed25519-signed ledger entries for multi-host use
