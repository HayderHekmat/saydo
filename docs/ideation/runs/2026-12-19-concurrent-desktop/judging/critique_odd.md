# Critique of the odd proposals (P01, P03, P05, P07, P09, P11)

Fresh reviewer, 2026-12-19. Code was read through Grep and short reads; files and functions are cited, not line numbers. Web results are cited from search-result summaries; the pages themselves were not read in full. Web searches used generic mechanism terms only.

## Facts that apply to every proposal

- **Stop does not interrupt input.** `StopSignal` in `valence-orchestrator/src/engine.rs` takes effect between steps and during a model call; "a tool call that has started always finishes". The turn loop checks `self.stop.is_stopped()` only before each call. `ComputerTool::execute` (`Tool` trait: args plus `&Sentinel`) receives no stop handle, and `ControlCmd::execute` runs on `spawn_blocking`.
- **The lease is a blocking std mutex.** `INPUT_LEASE` is a `std::sync::Mutex<()>`, and `with_input_lease` blocks a `spawn_blocking` thread until it gets the lock. A command already waiting there when Stop is pressed still gets the lease afterwards and still sends its input. A `sequence` holds the lease for all its steps, at most 16 (`parse_control_cmd`), with `wait` up to 5000 ms each, so one call can hold the lease for more than 80 s and Stop cannot cut it.
- **Stop paths in the UI.** `LiveTurns::stop_all` (`valence-ui/src/live.rs`) is the emergency switch. It stops every running turn, and `stop_count` keeps a message that was waiting on `chat_guard` from starting after an emergency stop. `execute_fast_desktop_action` checks `turn.stop` before it acts. ROADMAP "Also open" says that `/api/run`, `/api/fork` and the heartbeat tick are not yet reached by the emergency switch.
- **"User input always wins" is only partly built.**
	- The UI page has a double-Esc stop: `app.js` keydown calls `triggerComputerKill`, which posts `/api/computer/kill`. `post_computer_kill` in `server.rs` then runs `stop_all`, hides the overlay, switches the Cell from Control to Observe and pauses Routines.
	- It works only while the UI page has keyboard focus. OS-wide detection of physical input (for example `GetLastInputInfo`) was not found in the sources examined.
	- A command already authorized and waiting on the lease still sends its input after the kill.
- **Queueing already exists per chat.** `AppState::chat_guard` (`valence-ui/src/state.rs`) serializes the turns of one chat channel, and another chat in the same folder still answers (test in `server.rs`: "a busy chat must not block another chat").
- **The FFI route.** `cursor_overlay.rs` runs `powershell.exe` with a Windows Forms helper over stdin. The workspace sets `unsafe_code = "forbid"`. `Cargo.lock` lists `windows` and `windows-sys` (whose calls are `unsafe`), but no `Cargo.toml` in the workspace names them directly, and there is no safe job-object crate.
- **Earlier run.** None of the six proposals re-proposes a kept idea of the 2026-12-15 run. P01 reuses A006 from that run's P07 (tool-server admission gate) for a different resource.
- **ADR 0010** (`docs/adr/0010-concurrent-desktop-control.md`) already proposes a splitter into `fork_named_workers` (part 2). It defers a Job Object around `shell`, a second desktop and Windows Sandbox (part 4, Macro), and background-window input (part 5).

---

## P01 Front-door admission for the desktop

**Tractability.** The constraints hold: nothing touches the cursor in parallel, there is no FFI, no admin rights are needed and no new service is added. The decision classifier is an existing provider call. What breaks first is the routing signal, not the platform.
- The classifier does not always run. `try_fast_desktop_route` in `server.rs` skips it when the text is over 240 characters, when the backend is BYOA (`classify` is false), or when there is no API key. So "the classifier call already happens" holds only for short, non-BYOA prompts.
- The rule "needs screenshot or a direct desktop intent" covers the shortcut intents (scroll, tabs, media). The holes are elsewhere:
	- `decision.rs` lumps "conversation, coding question" and "specific target app/URL" into `complex_agent_task`, so the most common multi-step label says nothing about the desktop.
	- `needs_screenshot` is true for "answering what is visible", which needs a screenshot but no input lease.
	- So the label fails exactly on complex tasks, the case the door is meant for.
- It needs no unsafe code. Everything is Rust and HTTP.

**Safety screen.**
- The queue it adds sits in front of a lease that Stop cannot drain. Deferred desktop requests must check `stop_count` or `turn.stop` when they are released, as `chat_guard` waiters already do. Otherwise a deferred request runs after a stop.
- A wrong "no desktop" label is harmless for input, because the lease still serializes it. It does make the "queued behind X" answer untrue.
- A refusal at the door does not weaken stopping.

**Prior work.** The combination is (1) a cheap intent classifier at the entrance, (2) admission control with a queue limit for the input channel and (3) a side-question channel.
- A desk-lease hub for agents on one Windows desktop, with an exclusive lease on mouse and keyboard, a wait queue, a card showing the holder and force-release controls (glama.ai listing "dibs"). Developer posts frame the desktop as a queueable resource: non-conflicting tasks run, desktop tasks queue (dev.to "two AI tasks kept fighting for the same mouse"; AWS Builder "one-mouse problem").
- Router agents that classify, then dispatch, are standard (AWS prescriptive guidance "workflow for routing" and others).
- The earlier run's kept P07 "tool-server admission gate" already used A006 in this repo.
- No queue-position replies and no side questions while an agent is busy were found in the sources examined.
- Novelty risk: general idea **high**, specific version (classifier label decides desktop admission, with a queue-position reply) **medium**.
- Search log: "multiple agents share one desktop mouse lock queue"; "router classifies request needs desktop vs answer directly, queue position, side question"; repo grep over `docs/`, `README.md` and `crates/` for admission and side question (no hits outside the ideation runs).

**Evidence.**
- Classifier returns intent and needs-screenshot in one call: supported (`decision.rs`, `DesktopRouteDecision`).
- "The classifier call already happens": partly contradicted (`try_fast_desktop_route`: length, BYOA and key gates).
- "Needs screenshot or a direct desktop intent" is a good proxy for needing input: contradicted for `complex_agent_task`, which covers both desktop and non-desktop work, and for screen-reading questions, which need no input (`decision.rs` criteria).
- "A request that needs the screen simply waits on the input lease, and the user cannot tell how long": partly supported. The wait is silent while it happens, but `input_wait_ms` is reported in the receipt afterwards (`handle_control`).
- A queue exists for typed requests: partly supported (`chat_guard`, per chat; `stop_count` guard).
- Lease wait times are recorded: supported (`with_input_lease`).

**Verdict: fix.**
- Decide on desktop need at the lease, not at the door. The lease should expose its holder and queue depth, and a waiter gets an immediate "queued behind X, position N" reply.
- Gate on whether a request uses the `computer` tool in Control mode. If a label is used at all, add an explicit `needs_input` question to the decision request; do not reuse needs-screenshot.
- Drain the queue on Stop.
- Keep the side question out of scope: separate chats already answer in parallel.

---

## P03 Permission level sets the container

**Tractability.**
- The first thing that breaks is the missing ladder. There is no named three-level ladder (read-only, guarded, unrestricted) in the code. The Sentinel has `read_only()` (plan mode, advisors) and `CapabilityGrant`s. `ComputerUseMode` (Off, Observe, DryRun, Control, in `valence-ui/src/state.rs`) covers only the desktop. The catalogue lists A030 for zerostack and goose, not the team. So the proposal first needs a ladder it assumes already exists.
- Second, `open_app` mostly launches programs that hand off or are brokered. `spawn_open_app` launches `explorer.exe`, Edge or Chrome (which hand off to a running instance), `notepad.exe` and `calc.exe` (packaged apps on Windows 11, activated through a broker: to be verified), `wt.exe` (an execution alias, falling back to `cmd /c start`) and `code.cmd`. Most of these would leave the job.
- Killing the job at task end would also close apps the user asked the agent to open.
- To avoid unsafe code, job objects need either a new crate with a safe API or a P/Invoke helper in the PowerShell style of `cursor_overlay.rs`. Crates found: win32job-rs and processkit, both wrapping job objects. A new dependency is to be decided.
- Creating a job without admin rights is to be verified. A job nested inside a parent job (Windows 8 and later per Microsoft Learn, "Job Objects") is relevant if the harness itself already runs inside one, for example in a terminal or editor.

**Safety screen.**
- Kill-on-close strengthens stopping. Today `ShellTool` sets `kill_on_drop(true)` with a 30 s timeout on the direct child only, so grandchildren survive.
- Risk: CPU and memory caps can make a legitimate tool fail in ways that look like model errors. That is not a safety issue.
- It does not weaken any existing protection. The Sentinel still gates network and file access, as the proposal says.

**Prior work.** The combination is (1) named permission modes, (2) an OS-level process container with caps and kill-on-close and (3) quarantined self-written procedures.
- Coding-agent CLIs pair permission modes with OS sandbox profiles: Codex maps read-only, workspace-write and full access to sandbox settings (developers.openai.com, sandboxing). The Tabnine and Devin CLIs tie the approval mode to the OS sandbox.
- Job objects with kill-on-close and caps: Microsoft Learn "Job Objects", Raymond Chen's "Destroying all child processes when the parent exits", the processkit and win32job crates.
- In this repo: ROADMAP "OS-level sandbox around `shell` (Windows Job Objects ...)" and ADR 0010 part 4 Macro (deferred). Quarantined drafts (A023) are built (`skills/drafts/`, `policy.rs`; CLI "quarantined drafts").
- Running drafts under the strictest job was not found in the sources examined.
- Novelty risk: general idea **high** (mode-to-sandbox mapping is shipped elsewhere; job objects are on the roadmap), specific version (drafts tested under the strictest job) **medium**.
- Search log: "agent sandbox Windows job object kill on close resource limits"; "coding agent CLI approval mode maps to OS sandbox policy"; repo grep for job object and guarded.

**Evidence.**
- "The user picks one named level (read-only, guarded, unrestricted)": contradicted. "guarded" is not found in `crates/`; what exists is `read_only()`, `ComputerUseMode` and a plan waiting for approval (`server.rs`).
- Drafts folder for agent-written procedures without execution rights: supported (`policy.rs`, `skills/drafts`).
- Job creation without admin rights: to be verified.
- Processes from `open_app` start inside the job: to be verified; likely false for Edge, Chrome, packaged Notepad and Calculator, and `wt.exe`.
- A hook point in the shell tool exists: supported (`ShellTool::execute`, `Command::new` with `kill_on_drop`).

**Verdict: fix.**
- Narrow it to `shell` only: one job per task with kill-on-close and caps, through a safe crate or a launcher helper. That is the roadmap item, so implement it rather than claim it as new.
- Leave `open_app` out of the job.
- Tie the caps to the existing read-only Sentinel and to drafts, not to a ladder that does not exist.
- One test: kill a grandchild of a `shell` call on Stop.

---

## P05 Read-only scouts on a hidden desktop

**Tractability.**
- What breaks first is what is left once input is excluded. Screenshots already skip the lease (`INPUT_LEASE` doc comment: "Screenshots and other tools do not wait"). A scout that cannot click (input is not expected to reach a hidden desktop) still gains one real thing: its app launches no longer steal the user's focus (`open_app` on the visible desktop does). But it can read only what an app shows without navigation.
- No accessibility reader exists in the repo (`accessib`, `UIAutomation` and `AutomationElement`: no hits in `crates/`).
- Win11 Notepad is a packaged, tabbed app that may reuse an existing window (to be verified), so the proposal's own test may fail for reasons unrelated to the idea.
- Whether a UI Automation client must run on the same desktop (SetThreadDesktop restrictions, per Microsoft Learn) and whether xcap can capture an uncomposed desktop: both to be verified.
- To avoid unsafe code it needs a PowerShell helper doing `CreateDesktop` and launching on it through P/Invoke, as the cursor overlay does. Whether PowerShell `Add-Type` is allowed under enterprise language-mode policy: to be verified (this also affects the overlay).
- **Endpoint-protection risk.** Hidden desktops are the hVNC malware technique. Microsoft Defender for Endpoint publishes detections for "suspicious processes running on hidden desktops" (techcommunity.microsoft.com), and MITRE T1564.003 covers hidden windows. A PowerShell helper starting processes on a hidden desktop on a Windows 11 Enterprise machine matches that pattern closely.

**Safety screen.**
- Windows the user cannot see weaken oversight. The user cannot watch what a scout's apps do, and "user input always wins" cannot apply on a desktop the user has no input to. Stop still ends the scout's agent loop, but not the scout's processes (next bullet).
- Stop: closing the scout's desktop does not end its processes. They need a job (P03) or an explicit kill, otherwise they outlive Stop, invisibly.
- Audit sampling (A048) means unsampled claims are trusted. The proposal weights sampling toward "claims a later action depends on". Any claim an action depends on should be checked every time, or the action runs on a wrong reading.
- Read-only is enforceable: `Sentinel::read_only` downgrades computer control to observe (`policy.rs` test "computer_use_defaults_deny_and_read_only_downgrades_control_to_observe"), and `fork_named_workers` applies it per worker.

**Prior work.** The combination is (1) a hidden desktop as a workspace, (2) read-only delegated sub-agents returning summaries and (3) risk-weighted sampling of their claims.
- Hidden desktops for automation are mainly known from malware (hVNC: MalwareTech, Cybereason, MedusaHVNC coverage) and from sandboxing writing (LeBlanc, "Practical Windows sandboxing"). The UI Automation results found concern locked sessions (Microsoft's winapp CLI docs call UIA-pattern reads "headless/locked-session friendly"), not a hidden desktop. UIA on a hidden desktop was not found in the sources examined.
- Read-only delegated sub-agents: catalogue actors agentzero, hermes, goose. Random or risk-weighted claim checks appear in recent preprints (agentic commerce, audit layers).
- Hidden-desktop scouts for an LLM agent were not found in the sources examined.
- Novelty risk: general idea **medium**, specific version **low**, but its closest relative is a malware technique.
- Search log: "LLM agent CreateDesktop hidden desktop UI Automation SetThreadDesktop"; "UI Automation non-interactive desktop locked session"; "hidden desktop hVNC detection endpoint protection"; "verify random sample of subagent claims risk-weighted"; repo grep over `docs/` and `crates/` for hidden desktop and CreateDesktop (only ADR 0010 part 4, "a second desktop ... deferred").

**Evidence.**
- Several desktops per window station: supported (Microsoft Learn, window station and desktop functions; `CreateDesktop`). Each with its own focus and input queue: to be verified (not stated in the results examined).
- Injected input does not reach a hidden desktop: to be verified (the proposal says the same).
- Capture and UIA reads work on a hidden desktop: to be verified; not found in the sources examined.
- Read-only sub-tasks exist: supported (`fork_named_workers`, `Sentinel::read_only`).
- "Doing that on the user's desktop takes the cursor and the focus from everyone": partly contradicted. Pure reads by screenshot take no lease; only navigation does.

**Verdict: drop**, as stated.
- Its real gain, launches that do not steal focus, is small next to the cost: reads only, no UIA reader to build on, and processes invisible to the user.
- Its main mechanism is a flagged malware pattern on an Enterprise machine.
- If revived, as a spike behind ADR 0010 part 5: UIA reads of background windows on the visible desktop, with every claim that feeds an action checked, not sampled.

---

## P07 Secret only inside the job

**Tractability.**
- The first thing that breaks is the premise. The desktop path never receives secrets: `handle_control` refuses any command containing a `{{SECRET:...}}` surrogate ("refused to type unresolved surrogate into UI"). MCP resolves secrets only into HTTP request headers (`mcp_tool.rs`); its stdio servers start without them, with `kill_on_drop`. That leaves `shell`. `ShellTool::execute` waits for `cmd.output()` with a 30 s timeout and `kill_on_drop(true)`, so the direct child cannot outlive the call. Only detached grandchildren (`cmd /c start`, daemons) can.
- Secrets are resolved per argument into argv (`build_argv`; test "secrets_resolve_per_argument_after_authorizing_the_surrogate_form"). The proposal's test assumes an environment variable.
- Argv on Windows is readable by other processes of the same user (to be verified for this setup), and a job does not hide it.
- To avoid unsafe code, it inherits P03's need for a safe crate or a helper. It depends on P03.

**Safety screen.**
- A confirmation that waits on the person must stay cancellable by Stop. The engine's stop takes effect during a model call and between steps, not inside a tool call. A prompt that blocks inside the tool would hold up Stop until it is answered. Put the wait outside the tool call, or make it watch the stop signal.
- Kill-on-close at task end ends grandchildren that hold the secret, which is an improvement.
- It does not weaken scrubbing (`Vault::scrub`, `Sentinel::scrub_observation`) or the scoped `SecretAccess` grants (`allowed_tools`, `allowed_targets`).

**Prior work.** The combination is (1) placeholder secrets with substitution at the boundary, (2) human confirmation before first use and (3) process-lifetime binding by kill-on-close.
- Credential brokers swap the placeholder for the real secret on the way out (Infisical "credential brokering for AI agents", TRM Labs, DataRobot "Credentials should never reach the model"; IETF draft "credential broker for agents").
- Vault Agent and OpenBao process supervisors inject secrets into a child process's environment and manage its lifetime.
- In this repo, surrogates and scrubbing (A029) are team-built (`valence-sentinel/src/vault.rs`).
- Confirmation plus job-bound lifetime together were not found in the sources examined.
- Novelty risk: general idea **high**, specific version **medium**.
- Search log: "agent secret injection process lifetime confirmation credential broker child process killed"; repo grep for surrogate, vault and scrub.

**Evidence.**
- Surrogate substituted at launch and scrubbed from output: supported (`vault.rs` `resolve_placeholders` and `scrub`; `shell_tool.rs` `build_argv`; `registry.rs` `scrub_strings`).
- "A desktop ... task sometimes needs a real credential" and gets one: contradicted for the desktop (`handle_control` refuses surrogates).
- "A process started with the secret can outlive the task": partly supported. Grandchildren only; the direct child is reaped by `output()` and `kill_on_drop`.
- Confirmation prompt exists: unsupported for secrets. The only approval flows found are a plan waiting for approval (`server.rs`) and the model's own `ASK_HUMAN` prefix (`engine.rs`). ADR 0010 part 6 mentions a Sentinel confirmation that is proposed, not built. A031 is not in the team repertoire.
- Job creation without admin rights: to be verified.

**Verdict: fix.**
- Scope it to `shell` grandchildren.
- Add the per-use confirmation as a Sentinel ask that Stop can cancel.
- Correct the test to argv injection plus a detached grandchild.
- Ship it as an option on the P03 shell job, not as its own feature.

---

## P09 Prompt to activity graph with zone claims

**Tractability.**
- What breaks first is the zone model under constraint 1. With one cursor and one focus, a "window" zone adds nothing: any input needs the single input-channel zone anyway. And an activity that claims the input channel for its whole life would hold it through its model calls, blocking all other desktop work, including the user's own fast-path shortcuts, which go through the same lease (`execute_fast_desktop_action` calls `ComputerTool::execute`).
- Claims must be per command (as the lease already is), not per activity.
- `fork_named_workers` runs a flat `JoinSet`: no edges, and no results passed from one worker into another's prompt. A graph executor is new code.
- It needs no unsafe code.

**Safety screen.**
- Stop: forked workers inherit the parent's `StopSignal` (`fork_named_workers` clones `self.stop` into each worker), which is good. But ROADMAP says `/api/fork` and `/api/run` are not reached by the emergency switch. A graph launched through those routes could not be stopped by the emergency switch.
- A planner that under-declares file zones lets two activities write the same file. The proposal handles input automatically, but not files. ADR 0010 part 4 Small (a subfolder write jail per worker) is the safer guard.
- Activities waiting on the lease after Stop still send input (see the facts above).

**Prior work.** The combination is (1) a DAG planner with ready-frontier dispatch, (2) declared resource claims serialized on overlap and (3) shared-prefix in-process workers.
- LLMCompiler (arXiv 2312.04511): planner DAG, task-fetching unit, parallel executor.
- "Multi-Agent Computer Use" (arXiv 2606.01533): a manager keeps a DAG and dispatches parallel computer-use subagents on the ready frontier, but one VM per subagent, so no shared cursor.
- "Spine-Branch Coordination for Multi-agent Computer Use" (arXiv 2608.22077); Agentic Lybic (arXiv 2509.11067).
- Per-subtask declared resources with shared and exclusive locks in a fixed order (zagens-tools `resource_locks.rs`, task-graph-mcp locks).
- In this repo: ADR 0010 part 2 already proposes the flat splitter into `fork_named_workers`.
- Critical-path priority was not found in the sources examined for LLM agents.
- Novelty risk: general idea **high**, specific version (DAG over one shared physical desktop with an input zone, in-process shared prefix) **medium**.
- Search log: "LLM compiler task DAG parallel function calling critical path"; "Multi-Agent Computer Use manager dependency graph"; "agent zone locks resource claims parallel subtasks"; "multiple agents share one desktop mouse lock"; repo grep over `docs/` for dependency graph, DAG and zone (only ADR 0010 part 2, the flat splitter).

**Evidence.**
- `fork_named_workers` runs named agents in a `JoinSet` with a shared prefix: supported (`engine.rs`).
- It can express dependencies: contradicted (all subtasks are spawned at once).
- The lease is ready to be "extended to named zones": unsupported (`with_input_lease` wraps one static mutex, so zones are new code).
- "Input-channel zone claimed automatically by any computer-tool call": already true (`ControlCmd::execute` takes the lease).
- Wall-time gain: to be measured. ADR 0010 itself says desktop-only subtasks gain nothing from forking.

**Verdict: fix.**
- Build ADR part 2's splitter with one addition: optional dependency edges (a result passed to a dependent activity).
- Drop window zones; keep the input claim per command (the existing lease).
- Add file claims only as a per-worker write subfolder (ADR part 4 Small).
- Wire `/api/fork` and `/api/run` to the emergency stop first.
- The test as written is fine.

---

## P11 Priority-inheriting lease queue

**Tractability.**
- What breaks first is the early handover. Skipping a holder's "voluntary waits" and handing over mid-`sequence` contradicts the reason a wait keeps the lease ("the next step must find the screen as this one left it", `execute_with_enigo`, `Wait` arm; ADR 0010 part 1). The cut holder then acts on an unloaded or refocused screen when it resumes.
- Classic priority inheritance needs preemption, so there is no analogue here: the holder is a blocking thread running one `sequence`, and nothing medium-priority competes for its CPU. Inheritance cannot speed it up. Only cutting it short can.
- The A074 tie-break (longest remaining chain) needs P09's graph, which does not exist.
- A safe-point check inside `sequence` needs a stop or yield handle passed into `ControlCmd::execute`. The `Tool::execute(args, sentinel)` signature has none.
- It needs no unsafe code: an ordered queue over a `Mutex` plus `Condvar`, or a tokio semaphore, is safe Rust.

**Safety screen.**
- The early handover is a wrong-reading risk for the background agent, which next acts on a screen it did not leave.
- The same safe points could serve Stop. A stop check between sequence steps would strengthen stopping, because today a 16-step sequence runs to the end after Stop. That part is worth keeping.
- "User's foreground request" means a request from the chat, not physical input. Physical user input still wins only through the UI page's double-Esc kill. Do not present this proposal as covering it.

**Prior work.** The combination is (1) priority inheritance on a lock, (2) list scheduling by longest remaining chain and (3) an input queue with side questions.
- Priority inheritance is textbook real-time OS practice.
- Agent harnesses serialize foreground prompts and background work with a turn lock, without preemption (yolop `background.md`). Request priority by role exists at the inference queue (a vLLM priority fix in a public fork).
- Desk-lease hub: "take the desk back" and force-release controls, under human control (glama.ai "dibs").
- Priority inheritance on a desktop input lease was not found in the sources examined.
- Novelty risk: general idea **high** (priority queue on a lock), specific version **low to medium**.
- Search log: "agent harness priority inheritance lock user request preempt background agent input"; "multiple agents share one desktop mouse lock queue"; repo grep over `docs/` and `crates/` for priority inheritance (no hits outside the ideation runs).

**Evidence.**
- Lease order is arbitrary today: supported (`std::sync::Mutex` is not FIFO).
- "A background agent holding the input lease can keep the user's own urgent request waiting": supported (the fast path takes the same lease through `ComputerTool::execute`).
- A sequence "can be ended early at a safe point without leaving the target app inconsistent": contradicted by the design intent (the `Wait` arm comment; ADR 0010 part 1).
- Safe points exist in `sequence`: unsupported (the `Sequence` arm loops over `execute_with_enigo` with no check).
- Task graph for the tie-break: unsupported (`fork_named_workers` has no graph).

**Verdict: fix.**
- Replace the mutex with an ordered wait queue that serves the user's own requests first and other waiters in FIFO order. Keep the current holder until its sequence ends.
- Add a stop check between sequence steps and in the waiting queue, so Stop ends both waiting and running sequences.
- Drop the inheritance and the chain tie-break.
- Overlaps P06 (owner-token lease). Build the two as one lease change.

---

## Sources (web, from search summaries)

- [dibs (glama.ai MCP listing)](https://glama.ai/mcp/servers/JoshTerAvest/dibs); [two AI tasks fighting for the same mouse (dev.to)](https://dev.to/codekingai/my-two-ai-tasks-kept-fighting-for-the-same-mouse-1hij); [The one-mouse problem (AWS Builder)](https://builder.aws.com/content/3JaFAu4OTPrKqNYwzFBeopRJ8OY/the-one-mouse-problem-why-multi-agent-systems-cant-actually-multitask)
- [Multi-Agent Computer Use, arXiv 2606.01533](https://arxiv.org/pdf/2606.01533); [Spine-Branch Coordination, arXiv 2608.22077](https://arxiv.org/pdf/2608.22077); [Agentic Lybic, arXiv 2509.11067](https://arxiv.org/html/2509.11067v2); [LLMCompiler, arXiv 2312.04511](https://arxiv.org/abs/2312.04511)
- [zagens-tools resource_locks.rs](https://docs.rs/crate/zagens-tools/0.8.2/source/src/resource_locks.rs); [task-graph-mcp locks](https://docs.rs/task-graph-mcp/0.5.0/task_graph_mcp/db/locks/)
- [Job Objects (Microsoft Learn)](https://learn.microsoft.com/nl-nl/windows/win32/procthread/job-objects); [Old New Thing, kill child processes](https://devblogs.microsoft.com/oldnewthing/20131209-00?p=2433); [win32job-rs](https://github.com/ohadravid/win32job-rs); [processkit](https://docs.rs/crate/processkit/2.0.0/source/src/sys/windows.rs)
- [Codex sandboxing](https://developers.openai.com/codex/concepts/sandboxing); [Tabnine CLI sandboxing](https://docs.tabnine.com/main/getting-started/tabnine-cli/features/sandboxing); [Devin CLI permissions](https://docs.devin.ai/cli/reference/permissions)
- [SetThreadDesktop (Microsoft Learn)](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setthreaddesktop); [Window station and desktop functions](https://learn.microsoft.com/en-us/windows/win32/winstation/window-station-and-desktop-functions); [Practical Windows sandboxing part 3](https://learn.microsoft.com/en-us/archive/blogs/david_leblanc/practical-windows-sandboxing-part-3); [winapp CLI UI automation](https://learn.microsoft.com/en-us/WINDOWS/APPS/dev-tools/winapp-cli/ui-automation)
- [Detect suspicious processes running on hidden desktops (Microsoft Defender blog)](https://techcommunity.microsoft.com/blog/microsoftdefenderatpblog/detect-suspicious-processes-running-on-hidden-desktops/4072322); [Hidden VNC for beginners](https://www.malwaretech.com/2015/09/hidden-vnc-for-beginners.html); [Cybereason, hidden remote access](https://www.cybereason.com/blog/behind-closed-doors-the-rise-of-hidden-malicious-remote-access)
- [Credential brokering for AI agents (Infisical)](https://infisical.com/blog/credential-brokering-for-ai-agents); [Vault Agent process supervisor](https://developer.hashicorp.com/vault/docs/agent-and-proxy/agent/process-supervisor); [IETF draft, credential broker for agents](https://www.ietf.org/archive/id/draft-hartman-credential-broker-4-agents-00.html)
- [yolop background spec](https://docs.rs/crate/yolop/0.14.0/source/knowledge/specs/background.md); [AWS routing workflow](https://docs.aws.amazon.com/prescriptive-guidance/latest/agentic-ai-patterns/workflow-for-routing.html); [risk-weighted verification preprint (RAILS)](https://arxiv.org/pdf/2606.08790)
