# Saydo Roadmap

## v0.1: core harness and orchestrator (done)
- Pure-Rust 2024 workspace of 7 crates (`#![forbid(unsafe_code)]`)
- `saydo-core`: `ElementTier`, `GoalLineage`, `BudgetBreaker`, SHA-256 `EventLedger`, ShareGPT export
- `saydo-sentinel`: deny-by-default `SentinelPolicy`, path jail, `SecretVault` with surrogate handles and output scrubbing
- `saydo-gemini`: `PrefixFrame` and `PrefixCompiler`, `Gemini4Adapter` (Interactions and generateContent), `MockScriptedAdapter`
- `saydo-tools`: `fs`, `shell`, `memory` (with offline `dream`), `skill` (`SKILL.md`, drafts in quarantine)
- `saydo-orchestrator`: `TriElementRouter`, `Orchestrator`, shared-prefix `fork_workers`, `HeartbeatScheduler`, sidecar export
- `saydo-ui` and `saydo-cli`: embedded web UI and command line

## v0.2: co-workers, advisors and lower token cost (done on this branch)
- Agent kinds: co-worker (acts) and advisor (reads and reviews); role mascot avatars; create, edit and remove agents in the UI
- Advisor consults through the `advisor` pseudo-tool, with modes off, on demand and automatic
- Plan mode (read-only plan, then approve) and peer review with at most one revision
- Token savings: tool output clipping, prune-first context compaction, a final turn with tool calling switched off, a final answer reserved in USD and tokens, chat memory with a cache-stable window
- `mcp` tool (stdio and Streamable HTTP, sessions kept between calls, paged tool lists) with a built-in preset for `codebase-memory-mcp` as the code graph; the UI indexes the folder
- Team Room with shared memory, Plan first and one Second opinion per round; chats run side by side
- Remote UI access with a login token and a host list
- Six ready-made skill templates adapted from mattpocock/skills
- Hardening: loopback-only UI with origin checks, protected control files, path-jail and vault fixes, torn-ledger recovery
- Gemini adapter aligned with the documented stateless Interactions request shape; thought signatures replayed

## v0.3: a choice per agent and a screen agent (done on this branch)
- Provider, model id and effort per agent (`ModelChoice`), in the UI, the HTTP API, the `agents` tool (model and effort only) and `saydo run --model --effort`
- `BackendRouter`: agents in one run or one team room can use different backends
- Local CLIs other than `agy` now receive the pinned model and effort, and the ledger no longer names an `agy` model for them
- Embedded native desktop computer use and continuous voice mode; read-only agents can observe, never act

## v0.4: live turns (done on this branch)
- One event stream (`GET /api/events`, server-sent events) replaces the 450 ms progress poll and the 2 s state poll: turns starting and ending, every step, every stored message
- `LiveTurns` (`saydo-ui/src/live.rs`) holds the running turns, their stop signals, their steps so far and the feed; a page that opens or reloads mid-run gets the steps taken so far
- The working row shows one list of steps per agent; an answer is shown as soon as it exists, before a review or the other agents finish
- Fixes from a code review: a failed desktop shortcut is no longer tried again by the next matcher, shortcuts obey Stop, the emergency switch stops the turns of every folder, a failed reply is never stamped as a plan, a new agent or team cannot replace one with the same name, a team cannot lose its last member, one damaged line no longer makes a chat unreadable

## v0.5: any model (done on this branch)
- New providers next to Gemini and the local CLIs: Anthropic (Messages API), OpenAI, OpenRouter, Ollama and any OpenAI-compatible endpoint
- A folder main model, picked from a model menu on the chip under the message box (search, keyboard, grouped by provider); Settings, Models connects a provider after checking its key or address
- Keys stay in memory; base URLs of local servers are saved with the folder
- Turns are priced by model (Claude table, Ollama free, others estimated at Gemini tier rates)
- Settings rebuilt as a side-tab layout that saves each change at once; "BYOA" replaced by "local CLI" in the interface
- Claude Code runs lean: prompt on stdin, none of the user's settings, hooks, plugins, MCP servers or CLAUDE.md, only its `Read` tool (for screenshots), and Saydo's tier ladder picks haiku, sonnet or opus. A call fell from about 56 000 input tokens and 10 s to about 700 tokens and 2 s
- The model menu works per chat: in an agent's chat it sets that agent's provider, model and effort (Ctrl+Shift+E steps through them), with "Folder's main model" to clear it; only the levels the model takes are offered and accepted
- Its text is shown as it is written (`draft` steps); the receipt names the model that answered and shows "your plan" instead of a price for a local CLI

## Next
Candidates from the ideation run in `docs/ideation/runs/2026-12-15-harness-features/report.md`, in its tournament order. The first one is built; the others are not.
1. Reserved final answer (built)
2. Advice memory: reuse an advisor answer while the question and the files it cites are unchanged
3. Workspace reconciliation: a scheduled job without a model call that reports disk changes the ledger does not explain
4. Navigated batch: one declarative list of tool calls, only the last result returns to the prompt
5. Blast-radius feed-forward: raise the model tier early when the code graph says a write has many dependents

Concurrent desktop control (ADR 0010):
1. Input lease: concurrent agents never interleave mouse and keys; receipts show `input_wait_ms` (built)
2. Fenced lease: Stop and a 25 s hold limit checked before every `sequence` step and during waits; a queued command leaves on Stop or after 40 s (built). Not built: a fair or user-first queue (ideation 2026-12-19, P06 + P11)
3. Stale-target check: element ids re-checked under the lease against the table the model saw (P02)
4. Split one message into independent subtasks and run them through `fork_named_workers`
5. Read-only tool calls of one turn run concurrently; ledger order unchanged
6. A workspace subfolder per worker as its write jail
7. Typed fast judgments (done, risky, stale, for me) on the decision model; run each tool block as soon as it has streamed
8. Per-step clocks in receipts, and a latency baseline before any speed claim

Consent and memory, not built:
- Consent for more than shell commands: a file write that replaces a file, a desktop `sequence` that closes a window. The hold exists (`Orchestrator::ask_consent`, `LiveTurns::answer_consent`); only the Sentinel's `authorize_exec` raises it today.
- "Always allow" from the card itself, which would add the exact command to the allow list; today that is a trip to Settings, Safety.
- Typed actions for Windows applications through UI Automation (Invoke and Value patterns), so an agent can work in a window that is not in front without the input lease (ADR 0010 part 5). Needs a spike per application and a real desktop.
- Acoustic echo cancellation and an echo gate for voice mode; today an echo is detected by text similarity in the browser.
- `memory`: a bound on the number of facts, where each fact came from, and a hold on facts proposed right after reading a file or a command's output.

Also open:
- Run and verify the live Gemini path end to end; persist thought signatures across restarts
- Run a pinned model and effort against the real `codex` and `gemini` CLIs
- Run the Anthropic and OpenAI-compatible adapters against the real APIs; keep thinking blocks between tool calls for Claude; price cache writes at their real rate
- Pass multimodal screenshots to vision-capable models and tighten low-latency batched desktop control
- Answers shown word by word for the API adapters too (Gemini `streamGenerateContent`, Anthropic and OpenAI server-sent events) and for `agy`, `gemini` and `codex`; Claude Code already streams through `saydo_gemini::stream`
- In the team room, store each agent's reply when it finishes instead of after the whole round
- A stop signal for `/api/run`, `/api/fork` and the heartbeat tick, which the emergency switch cannot reach today
- MCP: idle timeout for kept sessions, streamed HTTP replies, a check against a third-party HTTP server
- A ledger lock across processes, so the UI and the command line can share a Cell
- OS-level sandbox around `shell` (Windows Job Objects, Linux namespaces and seccomp)
- Ed25519-signed ledger entries for multi-host use
