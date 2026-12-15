# Valence Roadmap

## v0.1 — Core Harness & Orchestrator (Implemented)
- Pure-Rust 2024 6-crate workspace (`#![forbid(unsafe_code)]`)
- `valence-core`: `ElementTier`, `GoalLineage`, `BudgetBreaker`, SHA-256 `EventLedger`, ShareGPT exporter
- `valence-sentinel`: deny-by-default `SentinelPolicy`, canonical path-traversal jail, `SecretVault` surrogate resolution & output scrubbing
- `valence-gemini`: `PrefixFrame` / `PrefixCompiler`, `Gemini4Adapter` (`Interactions` + `GenerateContent`), `MockScriptedAdapter`
- `valence-tools`: Two-stage `ToolRegistry` + `fs`, `shell`, `memory` (with offline `dream` consolidation), `skill` (`SKILL.md` + quarantined `skills/drafts/`)
- `valence-orchestrator`: `TriElementRouter`, `Orchestrator`, parallel shared-prefix `fork_workers`, zero-idle `HeartbeatScheduler`, Antigravity `sidecar.json` blueprint exporter
- `valence-ui`: Built-in `axum` Web UI control plane (`Agent Chats` with `#crew` `@Name` dispatch, interactive SVG Orchestration Topology & Cache-Physics charts, Causal Actor Swimlanes, Sentinel/Secret config, Memory/Dream/Skill promotion, Ledger export)
- `valence-cli`: UI-first default entrypoint (`valence-cli` / `valence-cli ui`) plus `init`, `run`, `fork`, `ledger`, `dream`, `heartbeat`, `status`

## v0.2 — Live Transport & Indexed Memory
- MCP stdio & Streamable HTTP client/server adapter inside `valence-tools`
- ACP (Agent Client Protocol) JSON-RPC bridge for embedding Valence inside Buzz/Zed/IDE panes
- Optional pure-Rust full-text index over `episodes.jsonl` and `SKILL.md` catalogs

## v0.3 — Hardened OS Cells & Live Monitor
- OS-level process sandboxing (Windows Job Objects / Linux namespaces + seccomp) wrapping `shell` execution
- Interactive TUI / local SSE dashboard streaming `EventLedger` frames, cache-hit percentages, and tier transitions live

## v1.0 — Distributed Relay & Trajectory Evolution
- Ed25519 actor keypairs signing `LedgerEntry` payloads across multi-host relays
- Automated offline evaluation + GEPA-style `SKILL.md` refinement loop driven by verified `EventLedger` trajectories
