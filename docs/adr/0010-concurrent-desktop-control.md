# ADR 0010: Concurrent desktop control

## Status
Proposed. Part 1 is built, with the fence of part 1b; parts 2 to 7 are not.

## Context
People want one message to start several activities at once ("open the report, mail Jev the summary and start the build"), and several agents to work on the computer at the same time.

What exists:
- `Orchestrator::fork_named_workers` already runs agents concurrently on Tokio (one `JoinSet`, shared cached prefix, a budget share per worker). The team room uses it.
- Inside one agent turn, tool calls run one after the other (`engine.rs`, the `for call in &response.tool_calls` loop).
- `ComputerTool` sends input through `enigo`. Before this ADR nothing serialised it: two team-room agents in Control mode could interleave their mouse glides and keystrokes.
- `fast_command` matches shortcuts with zero tokens, and `decision.rs` asks `gemini-decision-2` for the intent and whether a screenshot is needed.

A desktop has one cursor and one keyboard focus. That is the constraint every part below starts from.

Freefall (github.com/walidboulanouar/freefall, MIT) was read for comparison. It has no concurrency or sandboxing. Ideas taken from it: a line parser that runs each command as soon as its newline arrives, a change gate on screen frames (a 96x60 grey thumbnail diff plus a 2 s heartbeat), typed fast judgments (for me, done, risky, stale) on a decision model, and six clocks logged per step.

## Decision
1. **Parallel work, serial input (built).** Model calls, screenshots, shell, files, MCP and whole agents run in parallel. Mouse and keyboard input goes through one input lease (`with_input_lease` in `computer_tool.rs`): each control command holds it while it sends input, and a `sequence` counts as one command, waits included. A lone `wait` does not take it. The receipt records `input_wait_ms`, the time spent queued behind another agent. The lease is per process and per command. An agent that needs focus and typing together sends them as one `sequence` with `focus_window` first.
   - **1b. Fence (built).** The run's `StopSignal` reaches the computer tool through a task-local (`valence_tools::with_input_stop`, set by `dispatch_logged` and by the shortcut path). Before every step of a `sequence`, and every 10 ms of a `wait`, the command checks Stop and its hold limit (25 s: 10 s of waits plus a slow `focus_window`); either one cuts it with "desktop input cut: …, steps 1 to N of M ran". A command queued for the lease leaves on Stop, or after 40 s with "desktop busy". The waits of one `sequence` are capped at 10 s in total. Not built: an owner number that lets a waiter take the lease from a stuck holder (every step is bounded now, so the holder's own check suffices), and a queue that serves the user first (no background agent controls the desktop today; Routines refuse live control).
2. **One prompt, several activities (proposed).** A splitter turns a message into independent subtasks: the zero-token compound matcher first, else one short model call that returns a list. The subtasks go into the existing `fork_named_workers`, not into a second fork path. Subtasks that only need the desktop gain nothing from forking, because they queue on the lease; they stay in one agent as one `sequence`.
3. **Parallel calls within a turn (proposed).** Calls that a read-only Sentinel would also allow (file reads, searches, read-only MCP tools, screenshots) run concurrently; writes, shell and desktop control keep their order. Ledger entries are still appended in call order, so the hash chain stays deterministic.
4. **Isolation per agent, in three sizes.**
   - Micro (exists): each worker has its own Sentinel (read-only for advisors and plans), budget share, ledger actor and stop signal.
   - Small (proposed): a workspace subfolder per worker as its write jail, so parallel agents cannot overwrite each other's files.
   - Macro (deferred): a Windows Job Object around `shell` (already on the roadmap); Windows Sandbox or a second desktop only if a real task needs it. Containers per agent stay rejected (section 1 of `ARCHITECTURE.md`). No `Sandbox` trait until a second adapter exists.
5. **Background windows (deferred, needs research).** True parallel GUI work needs input that does not use the physical cursor: UI Automation patterns (Invoke, Value) or window messages sent to a window that is not in front. With that, agents working in different windows would not need the lease. Behaviour differs per app, so this needs a spike before a decision.
6. **Streamed commands and typed judgments (proposed).** Run each `valence_tool` block as soon as it is complete in the stream (the `DraftWriter` already sees the text). Add `done`, `risky`, `stale` and `for_me` questions to the decision request in `decision.rs`; `risky` feeds the Sentinel's confirmation, it never grants anything.
7. **Measure before claiming speed (partly built).** `input_wait_ms` is the first clock. Before any latency claim, add per-step clocks (observe, model, dispatch, input) to receipts and record a baseline.

## Modules and seams
- **Input lease: a deep module.** Its interface is one fact for callers: control input is atomic per command. The seam is inside `ComputerTool` (`ControlCmd::execute`), so the orchestrator, the fast path and the team room get it without knowing it exists. A fenced lease (Stop and owner checked per step) changes only this module.
- **Turn dispatch: the seam to split for part 3.** `dispatch_logged(&mut self)` runs a tool and appends to the ledger in one step, so calls cannot overlap. Split it into "run" (takes `&self`, can run concurrently) and "log" (takes `&mut self`, runs in call order). The ledger interface does not change.
- **Splitter: in front of the fork, not beside it.** It returns a list of `TaskSpec`; `fork_named_workers` stays the only place that runs agents concurrently, with its budget shares, read-only workers and ledger merge.

## Consequences
- **Positive:** Concurrent agents can no longer corrupt each other's input, and the cost of sharing the desktop shows in every receipt. The proposed parts reuse the fork, the Sentinel and the decision client instead of adding parallel machinery.
- **Trade-off:** Desktop-heavy activities still run one at a time; forking only helps where model time or non-GUI tools dominate. A long `sequence` (up to 5 s per `wait`) holds the lease and makes others queue. Another agent can still move the focus between two commands of one agent. The UI server and the command line, as separate processes, do not share the lease.
- **Fixed on the way:** a `wait` step inside a `sequence` used to do nothing; it now waits. The PowerShell focus helper, which runs under the lease, is killed after 5 s instead of waiting forever. A drag whose move fails still releases the left button.
- **Stop now cuts started desktop input** between steps and during waits (part 1b), the one exception to "a started tool call finishes". The ideation run (`docs/ideation/runs/2026-12-19-concurrent-desktop/report.md`) ranked this first. A single step still finishes: a glide, a key press, typed text, or a `focus_window` (two helper attempts of at most 5 s each). The lease is polled, not a fair queue, so a busy agent can keep another waiting until "desktop busy". That result counts as a failed tool call, so repeated contention can raise the waiting agent's model tier. Correction to that report: user input is partly detected already. A mouse glide that sees the user move the mouse yields ("User moved the mouse; yielded cursor control"); waits and typing do not check.
