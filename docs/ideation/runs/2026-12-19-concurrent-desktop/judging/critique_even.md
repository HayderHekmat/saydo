# Critique, even half: P02, P04, P06, P08, P10, P12

Reviewer: fresh subagent, 2026-12-19. Code read from the working tree on that date; functions cited, not line numbers.

## Code facts used across proposals

- **Lease.** `INPUT_LEASE` is a plain `std::sync::Mutex<()>`. `with_input_lease` takes it around one `ControlCmd::execute`. The call runs inside `tokio::task::spawn_blocking` in `ComputerTool::handle_control`. It has no wait queue, no owner token, no priority and no deadline. A lone `wait` does not take the lease; a `wait` inside a `sequence` keeps it.
- **Sequence bounds.** In `parse_control_cmd`, a `sequence` has at most 16 steps and cannot be nested. Each `wait` is clamped to 50-5000 ms, so waits alone add up to about 80 s under the lease, plus typing time. The hold is not strictly bounded, though:
  - `FocusWindow` runs `activate_window_by_ids` under the lease.
  - That function runs `powershell.exe` with `.status()` (`AppActivate`, then an `Add-Type` P/Invoke script) and waits for the child with no timeout.
  - A hung PowerShell therefore holds the lease without limit. This is the one real hang source found.
  - `OpenUrl` and `OpenApp` use `.spawn()` and do not wait on the child.
- **Validation before input.** `parse_control_cmd` parses every step of a `sequence`, including key names through `parse_key`, before `execute` sends anything. `dry_run` is a constructor flag on `ComputerTool` (the whole tool), not a per-call option. In dry-run mode `handle_control` returns after the parse with a receipt.
- **Keys.** `ControlCmd::execute` creates a fresh `Enigo` for each command. enigo 0.6.1 `Settings::default()` sets `release_keys_when_dropped: true`, and `impl Drop for Enigo` (in `win/win_impl.rs`) releases every held key. In addition, the `Hotkey` arm releases its modifiers even when the main key fails. A key therefore cannot stay down across commands; it can stay down only while a command is still running. The `Key` arm uses `Direction::Click`. The only `Direction::Press` calls are the `Hotkey` modifiers and the `Drag` left button, so no command can hold Shift across steps. Mouse buttons are different. In the `Drag` arm, `smooth_move_mouse(to)` returns early with `?` after the left-button press, before the release. enigo's `Drop` releases only keys and keycodes, so a failed drag can leave the left button down for the next command.
- **Stop.** In `engine.rs`, `StopSignal` is polled before each tool call. It also cuts a model call through `tokio::select!` on `stopped()`. Its doc says "a tool call that has started always finishes and is logged". The `with_stop` comment adds that an advisor consult in flight is not cut. Tools never see `StopSignal`: no `StopSignal` or `is_stopped` appears in `valence-tools/src`. A started `sequence` therefore runs to its end: about 80 s of waits, or longer if a `FocusWindow` PowerShell child hangs.
- **User input wins.** No code that detects physical user input (last-input time, an Esc hook) was found in the sources examined.
- **Ledger.** `valence-core/src/ledger.rs` is SHA-256 hash-chained. `Orchestrator::dispatch_logged` already puts the tool receipt in the `ToolExecuted` payload, after execution. The `TypeText` summary records only the character count ("type N character(s)"), not the text.
- **Streaming.** `valence-gemini/src/stream.rs` (`DraftWriter`, `with_draft_sink`) is a display-only sink throttled to 120 ms. `visible_draft` hides text from the first `valence_tool` fence onward. Only `byoa.rs` calls `DraftWriter::current()`. `adapter.rs`, `anthropic.rs` and `openai.rs` contain no streaming code, and `adapter.rs` returns structured `functionCall`s.
- **Accessibility, jobs, desktops.** `valence-tools/Cargo.toml` depends only on enigo 0.6 and xcap 0.10 for the OS. No UI Automation, job-object or desktop code was found in the crates.
- **Permission levels.** The Sentinel has `CapabilityGrant`s and a `read_only()` derivation (`guard.rs`, `policy.rs`). For the desktop there is a ladder: `ComputerUseMode` in `valence-ui/src/state.rs` (off, observe, dry_run, control). It maps to grants, and Plan and Advisor turns are downgraded to observe. A workspace grep for `Guarded`, `Unrestricted` and `permission_mode` found no general guarded / unrestricted ladder. Atom A030 is therefore built for desktop control only.
- **Skills.** `SkillTool::propose_draft` writes capsules with `status: quarantined`. Promotion is a human step.
- **Repo-doc search, applies to every search log below.** A case-insensitive grep ran over `README.md`, `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/adr/*.md` and `GLOSSARY.md`. Terms: "permission mode/level", "guarded", "watchdog", "accessibility", "element id", "hidden desktop", "job object", "line-by-line", "streamed exec", "macro", "priority inherit", "admission".
  - Hits: ROADMAP (OS sandbox with Job Objects around `shell`) and ADR 0010 (the "Macro" isolation size). A follow-up read of ADR 0010 found the parts listed in the next bullet.
  - Not found in the sources examined: watchdog, element ids, priority inheritance, admission control, streamed line execution outside ADR 0010.
  - The rest of `docs/` (ideation runs, other notes) was not grepped.
- **Design record.** `docs/adr/0010-concurrent-desktop-control.md` already covers several of these ideas:
  - part 1: the lease (built);
  - part 4: macro isolation (Job Object around `shell` on the roadmap; a second desktop deferred; per-agent containers rejected);
  - part 5: background-window input through UI Automation (deferred, spike first);
  - part 6: streamed commands, "run each `valence_tool` block as soon as it is complete";
  - its Trade-off line: a long `sequence` makes others queue.

---

## P02 Navigator on the element table (A008, A047, A062)

**Tractability.** The first thing that breaks is the element table, which does not exist. The repo has no UI Automation reader.
- Safe routes: the `uiautomation` crate (a safe wrapper, to be verified for `forbid(unsafe_code)` compatibility; the unsafe code sits inside the dependency, which the lint allows), or a warm PowerShell/.NET UIA helper like `cursor_overlay.rs`.
- No admin rights are needed for UIA in the same session as the user (to be verified at medium-integrity level against elevated targets: UIPI blocks those).
- It respects the one-cursor rule because the click still goes through the lease.
- There is an internal contradiction: the navigator runs "beside, not in front" yet should catch the wrong target "at that step". A check that does not gate the click cannot stop it.
- The A062 check (is the number in the table version the model saw?) is deterministic. It needs no model, so the navigator model adds cost and latency for little gain.

**Safety screen.**
- (1) The check and the click must happen under one lease hold. Otherwise another agent can change the screen between the check and the input, which is the exact race the proposal targets.
- (2) Escalation to the advisor delays stopping. The `with_stop` comment says an advisor consult in flight is not cut off.
- (3) "Falls back to coordinates" silently removes the protection. A fallback must be visible in the receipt and must not count as a validated click.
- (4) A table version alone does not prove that the element still sits at the same place. The version must change whenever the tree changes (a structure-changed event, or a re-read just before the click), or the check acts on a stale reading.

**Prior work.** Components: numbered accessibility elements (set-of-marks), a stale-reference check at dispatch, a pre-action critic, escalation to a stronger model.
- The agent-desktop `STALE_REF` error rejects a ref that no longer matches the live UI.
- AutoControl `mark_screen`/`mark_click` numbers elements but does no re-check.
- GUI-Critic-R1, OS-Oracle and WorldGUI are pre-action critics or validators.
- freefall (frame) checks element ids against the table the model saw.
- Repo: ADR 0010 part 5 names UIA, but only for background input.

Novelty risk: general high, specific medium. Escalating from a cheap watcher to the advisor only on stale or ambiguous results was not found in the sources examined.

Search log:
- "GUI agent set-of-mark numbered accessibility element ids stale UI tree verification before click": agent-desktop refs/STALE_REF (mintlify.com/lahfir/agent-desktop), AutoControl v22 set-of-marks, arXiv 2410.05243.
- "GUI agent pre-action verifier critic model checks each step before execution escalate to stronger model": arXiv 2506.04614 (GUI-Critic-R1), 2512.16295 (OS-Oracle), 2601.18197 (GAIA), 2502.08047 (WorldGUI). No escalation pattern found.

**Evidence.**

| Premise | Status |
|---|---|
| Accessibility table exists or can be read through a safe crate or helper | Unsupported in repo; helper route plausible (`cursor_overlay.rs` pattern); to be verified |
| Advisor tool with per-task cap exists | Supported (`AdvisorConsulted` event kind in `ledger.rs`; earlier run) |
| A stale click can be rejected before it is sent | To be verified; needs the check inside `with_input_lease` |
| Driver and navigator can run in parallel without delay | Contradicted by the proposal's own gating need |

**Verdict.** Fix:
- Drop the navigator model and keep the deterministic A062 check, done under the lease right before input.
- Escalate to the advisor only when the check fails and the driver asks for help, never automatically mid-step.
- Make the coordinate fallback explicit in the receipt.

What remains overlaps freefall's checked ids. Its value here is the lease-held re-check.

---

## P04 Streamed lines with dry-run receipts on the ledger (A001, A069, A070)

**Tractability.** The first thing that breaks is that the direct adapters do not stream.
- `adapter.rs`, `anthropic.rs` and `openai.rs` have no streaming code and return structured function calls.
- Only `byoa.rs` streams, and only into the display `DraftWriter`, whose `visible_draft` hides the tool blocks.
- A new SSE path per provider is needed (reqwest is already a dependency, so no unsafe code and no admin rights). So is a line grammar mapped onto `ControlCmd`.
- Provider function-call streaming sends argument fragments, not lines. The grammar must therefore be free text, which gives up structured calls.

The ledger half is already built: `dispatch_logged` writes the receipt into `ToolExecuted` on the hash chain. The "dry-run first" half is the existing `parse_control_cmd`. The new part is execution mid-stream.

**Safety screen.**
- (1) Stop cuts the model call by dropping its future in the `select!` of the turn loop. A line executing inside that future would be dropped with it, or would run without its ledger entry. That breaks the rule "a started call finishes and is logged". Each line must be handed to the turn loop and run through `dispatch_logged`, with the Sentinel check, scrubbing and secret refusal. Calling `ComputerTool` from inside the stream reader would bypass `dispatch_with_receipt`, and with it the Sentinel authorisation.
- (2) Each line must take the lease separately. Between lines, another agent can move focus (the ADR 0010 Trade-off line). Streamed `focus` then `type` lines are therefore less safe than one `sequence`.
- (3) Acting while the model is still writing means the model has not seen the screen react. The "wait and change check of other ideas" is a dependency, not a detail.
- (4) "Exact replay tape" is not true: the `TypeText` receipt holds only a character count. That is correct for secrets and should stay so.

**Prior work.** Components: execution of lines as they stream, per-line validation, a hash-chained receipt log.
- freefall LineParser (frame).
- arXiv 2604.00491 runs complete code units while tokens still arrive (up to 35 % saved).
- TomasuLLM (arXiv 2609.38201) executes speculatively with a commit check.
- Repo: ADR 0010 part 6 proposes exactly "run each `valence_tool` block as soon as it is complete in the stream".

Novelty risk: general high, specific medium. Pairing it with a hash-chained ledger is the only new part, and the ledger already holds receipts.

Search log:
- "LLM agent execute actions while streaming tokens incremental parsing computer use latency": arXiv 2604.00491, 2609.38201, 2607.03333 (SPORK), 2605.13360. No computer-use-specific streamed executor found.

**Evidence.**

| Premise | Status |
|---|---|
| Streamed output from the provider adapter | Contradicted for `adapter.rs`, `anthropic.rs`, `openai.rs`; supported only for `byoa.rs` (display only) |
| Receipts can go to the hash-chained ledger | Supported (`dispatch_logged`, `ledger.rs`), already done after execution |
| Dry-run validation before input | Supported (`parse_control_cmd`, `handle_control`) |
| Stop checked before every line | To be verified; requires the turn loop, not the stream reader, to dispatch |
| Ledger as exact replay tape | Contradicted (`ControlCmd::summary` for `TypeText` is a count) |
| Line delay low enough to gain | To be verified (measure; ADR part 7 says baseline first) |

**Verdict.** Fix, and merge into ADR 0010 part 6 instead of a new feature:
- Dispatch each complete block from the turn loop through `dispatch_logged`, one block at a time.
- Make the stop arm wait for the line in flight and then log it.
- Drop the "replay tape" claim.
- Gate the change on the part 7 clocks.

---

## P06 Lease watchdog (A030, A035, A058)

**Tractability.** The first thing that breaks is that the lease cannot be taken back from a running holder.
- The holder is a `spawn_blocking` thread inside `ControlCmd::execute`. Tokio cannot abort a blocking task, and safe Rust cannot kill a thread.
- If the watchdog hands the lease to a waiter, the old thread keeps running when it wakes and sends input alongside the new holder. That is the interleaving the lease exists to prevent.
- A fix that works in safe Rust: an epoch or owner token in the lease, checked before every step in the `Sequence` loop of `execute_with_enigo` (a revoked holder stops sending), plus a guard that clears the flag on release. A single blocking call inside one step is still not preemptible. Two examples: the `.status()` wait on PowerShell in `activate_window_by_ids`, and a long `TypeText`. They need a child timeout (a `try_wait` loop with a kill, all in std) and chunking with a check per chunk.

A cut sequence must still return its receipt with the steps that ran and be logged through `dispatch_logged`, so the rule "a started call finishes and is logged" becomes "a started call ends at the next step boundary and is logged".

No admin rights are needed, and the one-cursor rule is respected.

**Safety screen.**
- Positive: it shortens the time a stuck holder blocks the user's own requests.
- Risk: as written, revocation without fencing creates double input.
- A030's "permission level" exists only as `ComputerUseMode`. Only `control` sends input, so a per-level hold limit has a single level to apply to: in practice, one fixed limit.
- The real stop gap is wider than the proposal says: tools never see `StopSignal`, so even a stop does not cut a started sequence. The same per-step check should also read the stop signal. That is the bigger safety win.

**Prior work.** Components: a lease with a deadline plus a fencing token (standard in distributed locks), a watchdog timer, a stuck-input release sweep.
- etcd lessor, DDIA fencing tokens, worklease checkpointed hand-off.
- US patent 5796396, "Multiple user/agent window control": a controller can force the active agent to give up input permission on a shared window.

Novelty risk: general high, specific low to medium. A fenced input lease for desktop agents was not found in the sources examined.

Search log:
- "lease with deadline fencing token revoke hung holder watchdog release stuck modifier keys input automation": hackernoon distributed leases, stevesuave DDIA fencing tokens, etcd contrib/lock, worklease. Nothing on stuck modifiers.
- "multi-agent shared desktop GUI mutex batching admission control priority inheritance agents": patents.justia.com/patent/5796396.

**Evidence.**

| Premise | Status |
|---|---|
| A plain mutex cannot be taken back from a hung holder | Supported (`INPUT_LEASE` is `std::sync::Mutex`) |
| A key left pressed corrupts the next agent's input | Contradicted across commands: enigo `Drop` releases held keys (default `release_keys_when_dropped: true`), a fresh `Enigo` is made per command, `Hotkey` releases its modifiers on error, and `Key` uses `Direction::Click` |
| A button left pressed corrupts the next agent's input | Supported for a failed `Drag`: an early `?` in `smooth_move_mouse` comes after the press and before the release, and enigo `Drop` does not release mouse buttons |
| A sequence can hang | Supported: `FocusWindow` waits on `powershell.exe` with `.status()` and no timeout in `activate_window_by_ids`; waits alone are bounded at about 80 s |
| Permission level sets the limit | Partly supported (`ComputerUseMode` in `valence-ui/src/state.rs`; only `control` sends input) |
| Stop still overrides everything | Contradicted for a started tool call (`StopSignal` doc in `engine.rs`; no stop access in `valence-tools`) |
| Lease wait times are recorded | Supported (`input_wait_ms` in the receipt) |

**Verdict.** Fix:
- Replace the take-back idea with an owner-epoch lease checked before every `sequence` step, and chunk `TypeText` the same way.
- Have the same check read the stop signal, and log the cut call with a partial receipt.
- Put a timeout and kill on the PowerShell child in `activate_window_by_ids`.
- Add a left-button release on the `Drag` error path.
- Use a fixed hold limit, not a per-level one.
- Rewrite the one test. The proposed scenario (a sequence hangs holding Shift) cannot be built with the current commands, because Shift is only pressed inside one `Hotkey` step. The new test: hang a `FocusWindow` child, or stop during a `wait`. The old holder must send no further step, the waiter must get the lease within the limit, and the cut call must appear in the ledger.

---

## P08 Desktop macros as checked skill capsules (A018, A022, A069)

**Tractability.** Everything it needs exists: `sequence`, `SkillTool` capsules, dry-run receipts. No unsafe code, no admin rights, one cursor.

The first thing that breaks is the premise that a dry run adds checking value. `handle_control` parses every step through `parse_control_cmd`, `parse_key` included, before any input is sent. An invalid key name in step 3 is therefore rejected today with no input sent, so the proposal's one test passes without the feature.

The latency claim is also weak:
- `sequence` already runs a routine in one model turn.
- Loading a capsule is itself a tool call, so capsule plus run takes two turns, against one turn for a sequence the model writes directly.

The remaining gain is reuse: the model does not rediscover the steps.

**Safety screen.**
- A capsule written by the model must stay `status: quarantined` until a human promotes it (`propose_draft`). Otherwise model-written input scripts run without review.
- A stored routine replays coordinates or keys against a screen that may have changed. A dry run checks form only, so the proposal must not present it as a safety check.
- The 16-step and 5 s caps bound the lease hold. Those bounds must be kept.

**Prior work.** Components: script-batched control commands, lazily loaded skill capsules, a dry-run pre-check.
- CUA-Skill (arXiv 2601.21123): a parameterised Windows desktop skill library.
- Codex Record and Replay: workflows drafted into skills.
- IntentCUA: trace-to-skill.
- Earlier run's kept P06 "navigated batch", which is on the do-not-re-propose list. The proposal admits it is close.

Novelty risk: general high, specific medium.

Search log:
- "computer use agent record reusable desktop macro skill library validated replay one model call": arXiv 2601.21123 (CUA-Skill), developers.openai.com/codex/record-and-replay, arXiv 2606.18448 (VisualSkill), arXiv 2602.17049 (IntentCUA).

**Evidence.**

| Premise | Status |
|---|---|
| `sequence` exists | Supported (`ControlCmd::Sequence`) |
| Skill loading exists | Supported (`SkillTool::discover`, `load_by_name`) |
| Dry run catches errors the live path would not catch before input | Contradicted (`parse_control_cmd` validates every step before `execute`) |
| Dry run can be run per call before a live run | Unsupported (`dry_run` is a `ComputerTool::new` flag) |
| One model turn for the whole routine | Partly contradicted (load plus run is two turns) |

**Verdict.** Drop:
- The checking half is already done by the parser.
- The batching half is built (`sequence`) and was the earlier run's P06.
- The capsule half is the existing skill system plus a fenced JSON block.

If kept at all, the fix is "a capsule body may hold one `sequence` JSON, quarantined until promoted": a documentation change, not a feature.

---

## P10 Per-agent desktop container (A081, A082, A083)

**Tractability.** The first thing that breaks is reach. Win32 desktop rules (Microsoft "Window Station and Desktop Functions") put window messages, enumeration, capture and input on the calling thread's desktop. enigo and xcap in the main process therefore cannot see or drive windows on another desktop. A secondary source (the CuaFleet blog) states this directly for PrintWindow, UIA and EnumWindows. That moves the whole observe-and-act loop into a helper process started on the hidden desktop.

`std::process::Command` cannot set `STARTUPINFO.lpDesktop`, so the safe route is a PowerShell/.NET helper using P/Invoke (`cursor_overlay.rs` pattern) or a safe wrapper crate (to be verified).

Unresolved Windows facts, all to be verified:
- Whether `SendInput` from a process on a non-input desktop reaches anything. It is expected not to; the proposal already doubts it.
- Whether capture of a desktop that is not composed returns blank images.
- Desktop heap limits.

Job objects:
- Cargo has a job-object module (`cargo/src/util/job.rs`) and cargo normally runs unelevated. That suggests no admin rights are needed, but the file was not opened and no source settled the admin question, so this is to be verified.
- Nested jobs are supported since Windows 8 (Microsoft docs).
- The `win32job` crate as a safe wrapper is to be verified.
- That `std::process::Command` cannot set `lpDesktop` is also to be verified. No std API for it was found in the sources examined.

**Safety screen.**
- The user cannot see a hidden desktop. That weakens "the user can see and stop what agents do": an agent acting there is invisible, and the cursor overlay does not show its actions.
- Stop must close the job (kill-on-close) and tear down the desktop. That fits the stop model only if it is wired to `StopSignal`.
- There is no "user input wins" signal on a hidden desktop. The proposal needs a visible indicator per hidden agent and a one-click switch-to-view (`SwitchDesktop`, which may be refused; to be verified).
- If injection fails and the agent falls back to window messages or UIA patterns, it bypasses the lease. That is acceptable only because it is a different desktop.

**Prior work.** Components: a hidden desktop per agent, per-window capture, job-object teardown.
- `lowlevel-computer-use-mcp` exposes a `create_headless_desktop` tool (glama.ai).
- The CuaFleet blog on Windows computer use covers PrintWindow and PostMessage limits.
- AutoIt users run programs on a non-visible desktop.
- Repo: ADR 0010 part 4 defers a second desktop and rejects per-agent containers, part 5 defers background input, and ROADMAP lists Job Objects around `shell`.

Novelty risk: general high, specific medium.

Search log:
- "Windows CreateDesktop hidden desktop SendInput PrintWindow capture automation background desktop": learn.microsoft.com window-station-and-desktop-functions, CreateDesktopW, SwitchDesktop, OpenInputDesktop; cua.ai/blog/inside-windows-computer-use; glama.ai lowlevel-computer-use-mcp create_headless_desktop; autoitscript.com forum 156131.
- "Windows job object create without administrator rights kill on job close nested jobs": learn.microsoft.com Job Objects, Nested Jobs, TerminateJobObject; Old New Thing 20131209; cargo `util/job.rs`; Mozilla bug 1438830.

**Evidence.**

| Premise | Status |
|---|---|
| An ordinary user may create desktops and job objects | To be verified for both. Jobs are likely (cargo ships a job module and runs unelevated; the file was not read). Desktops need the window-station access right to be checked |
| xcap captures windows on a non-visible desktop | Contradicted for an in-process call (secondary source plus Win32 desktop scoping); to be verified from a helper on that desktop |
| Injected input reaches a hidden desktop | To be verified; expected not to (proposal and secondary source) |
| Teardown is one call | Supported for jobs (kill-on-close); desktop close needs all windows gone, to be verified |
| Fits the project's isolation stance | Contradicted at present (ADR 0010 part 4 defers it; ARCHITECTURE rejects per-agent containers) |

**Verdict.** Fix as a spike only, not a feature.
- Step 1: a helper launched on a named desktop starts Notepad, sets text through the UIA ValuePattern, and captures with PrintWindow. Run this from that helper, never from the main process.
- Step 2: add a visible per-agent indicator plus stop-to-teardown before any real use.
- The job-object half belongs to the existing roadmap item (`shell`), not to this proposal.

---

## P12 Batched lease admissions (A006, A018, A072)

**Tractability.** The first thing that breaks is priority inheritance.
- `INPUT_LEASE` is a std `Mutex` with no wait queue, and tasks have no priority field.
- The holder is a blocking thread that only sleeps and sends input, so "running at the waiter's priority" has no effect unless it means skipping waits. Skipping waits is unsafe, because the waits exist so the next step finds the screen ready (comment on `Wait` in `execute_with_enigo`).

Batching is already built and already the recommended practice: a `sequence` takes the lease once, and ADR 0010 part 1 tells agents to combine focus and typing in one sequence.

An admission gate is buildable in safe Rust (a counted queue in front of the mutex).

**Safety screen.**
- Making batches mandatory lengthens each lease hold. A started tool call cannot be stopped, so a longer hold means a longer stretch the user's stop cannot cut. Today that is about 80 s of waits per sequence, and it has no limit when a `FocusWindow` PowerShell child hangs.
- Deferring at the gate must never defer the user's own foreground request or a stop.
- Forcing every action into a batch also removes the observe step between actions, so more actions run on a stale reading.

**Prior work.** Components: batching, admission control, priority inheritance on a mutex.
- Classic operating-system priority inheritance (patents 6874144, 7788668).
- Priority-queued resource mutex with acquire timeouts (patent 8832705, ordered mutual exclusion).
- Window input-permission controller (patent 5796396).
- Earlier run's P06 navigated batch, and ADR 0010 part 1.

Novelty risk: general high, specific low to medium. The parts are known and loosely linked, as the judges noted.

Search log:
- "multi-agent shared desktop GUI mutex batching admission control priority inheritance agents": patents 5796396, 8832705, 6874144, 7788668, 7752621. No GUI-agent batching found.

**Evidence.**

| Premise | Status |
|---|---|
| `sequence` takes the lease once | Supported (`ControlCmd::execute`, `with_input_lease`) |
| Agents take the lease once per click today | Partly contradicted (true only when the model does not use `sequence`; the ADR recommends it) |
| Priority on tasks | Unsupported (no field found) |
| Inheritance has an effect on the holder | Contradicted (blocking thread; nothing to speed up but waits) |
| Fewer acquisitions lower the median wait | To be verified (`input_wait_ms` gives the measurement) |

**Verdict.** Drop:
- Batching exists.
- Inheritance has no defined effect on this lease.
- Mandatory longer holds work against stopping.

If anything survives, it is a bounded FIFO wait (an acquire timeout that returns an immediate "desktop busy" to the agent). That belongs inside the P06 fix, not in a separate feature.
