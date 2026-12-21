# Proposals, run 2026-12-19 concurrent desktop

Decoded from the full atom texts in `../../catalogue.json` and the frame in `frame.md`. No numbers are invented; "to be measured" marks every quantity. "Assumption" marks every premise not stated by an atom. Windows facts that could not be checked here are marked "to be verified".

Order: the top 8 pool sets at beta 0.4 (P01-P08), then the two LLM-arm samples (P09-P10), then the two random-arm samples (P11-P12).

---

## P01 Front-door admission for the desktop (pool rank 1, C0027: A006, A040, A079)

1. **Problem.** With several agents and a user typing or speaking, every new request competes for the one cursor and focus. Today a request that needs the screen simply waits on the input lease, and the user cannot tell how long that will take.
2. **Concept.** Every incoming request passes one front door. The cheap classifier labels its intent and whether it needs the screen, and that label also says whether it needs the desktop input channel. Requests that do not need the desktop are admitted to a worker at once. Requests that do are admitted only while the desktop queue is below a limit; otherwise the user gets an immediate answer ("queued behind X", or "answered as a side question") instead of a silent wait.
3. **Mechanism.**
	- A079: one structured call returns the intent and the needs-screenshot answer. The harness reads "needs screenshot or a direct desktop intent" as "needs the desktop".
	- A006: an admission check compares desktop-bound work with what the single input channel can serve (lease holder plus queue depth, limit to be measured). Over the limit, it defers or refuses at the entrance with a cheap reply.
	- A040: requests typed while agents are busy are queued and delivered at the next safe point. Questions that need no desktop are answered as side questions in a separate short exchange that never enters the running task's context.
4. **Why it works.** The classifier call already happens, so the routing costs nothing extra. Work that does not touch the desktop no longer waits behind work that does. Deferral is decided at the door, so accepted desktop work keeps a predictable wait.
5. **Needs.** The existing decision classifier and fast-command path; the lease's recorded wait times, to set the limit; a queue in the UI server; one UI line that shows the queue position.
6. **Risks and assumptions.** Assumption: the needs-screenshot answer is a good enough proxy for needing input. A wrong "no" sends a desktop task to a worker without the lease; that is harmless because the lease still serialises the input, but the task then waits uncounted. Misclassification rate: to be measured.
7. **One test.** Run two desktop tasks and one pure question at the same time. The question must be answered before either desktop task finishes. A third desktop request past the limit must get an immediate deferral reply rather than block.

---

## P02 Navigator on the element table (pool rank 2, C0034: A008, A047, A062)

1. **Problem.** A desktop agent that acts on a stale view clicks the wrong thing. With several agents changing the screen, views go stale faster.
2. **Concept.** The acting agent (driver) names targets by element number from an accessibility table. A second, cheap watcher (navigator) checks each named target against the table version the driver saw and thinks one step ahead. It escalates to the advisor only when the table is stale or the target is ambiguous.
3. **Mechanism.**
	- A062: targets are element numbers from a numbered table; the dispatcher rejects a number that is not in the same table version the model saw.
	- A047: the navigator watches every step as it is made, so a wrong target is caught at that step rather than at the end of the task.
	- A008: when the navigator finds a stale or ambiguous table, it sends a compact summary to the strongest model in one call, within the existing per-task cap and budget line, instead of moving the whole loop to the stronger tier.
4. **Why it works.** Element numbers turn "is this click right?" into a lookup that the dispatcher can make, and the navigator only adds a model call when the lookup fails.
5. **Needs.** An accessibility element table for the target window (Windows UI Automation tree, read through a safe crate or the helper process, to be verified); a table version number; the existing advisor tool.
6. **Risks and assumptions.** The navigator adds latency if it runs serially; it must run beside the driver, not in front of it. Applications with poor accessibility trees give no table, and the feature then falls back to coordinates.
7. **One test.** Change the target window between the moment the table is shown and the moment the click is dispatched. The click must be rejected with a stale-table reason and not sent.

---

## P03 Permission level sets the container (pool rank 3, C0039: A023, A030, A082)

1. **Problem.** Agents that launch programs (shells, browsers, scripts) can leave processes behind or eat CPU and memory that other agents and the user need. Self-written procedures are the riskiest.
2. **Concept.** Each permission level also fixes a container size: the processes an agent starts are put in a job object whose CPU, memory and process-count caps follow the level, and the whole job is killed when the task ends. Procedures the agent wrote itself run only at the most restricted level until a human promotes them.
3. **Mechanism.**
	- A030: the user picks one named level (read-only, guarded, unrestricted). The level now also sets the job limits.
	- A082: every process the agent starts goes into its task's job object, with total CPU rate, memory and process count capped and kill-on-close set. Creating a job without admin rights is to be verified.
	- A023: candidate procedures written by the agent sit in the drafts folder and, when run for testing, run under the strictest job limits. A human promotion lifts both the execution right and the limit.
4. **Why it works.** One setting the user already understands now limits resources as well as actions, and task cleanup becomes one kill.
5. **Needs.** A safe Rust wrapper crate for job objects, or the warm helper process (A084) creating the job, to be verified; a hook in the shell tool and in `open_app`.
6. **Risks and assumptions.** Assumption: programs opened through the shell (for example a browser that hands off to an already-running instance) actually start inside the job. A hand-off to an existing process escapes the job. Job objects do not limit network or file access; the Sentinel still does that.
7. **One test.** Start a task at the guarded level that spawns a CPU-bound child, then stop the task. The child must be capped while it runs and gone afterwards.

---

## P04 Streamed lines with dry-run receipts on the ledger (pool rank 4, C0036: A001, A069, A070)

1. **Problem.** Waiting for the whole model response before acting wastes time. Acting on each line as it arrives is faster but harder to audit and to replay.
2. **Concept.** The model streams one control command per line. Each line is validated in dry-run form the instant its newline arrives, its receipt is appended to the hash-chained ledger, and only then is it executed. The ledger becomes an exact replay tape of what ran, and a run can be replayed in dry-run to check it.
3. **Mechanism.**
	- A070: commands in a fixed grammar are executed as their newline arrives, while the model is still generating.
	- A069: each line first passes the dry-run path (parse, validate, receipt) without sending input; a line that fails validation is never executed, and the stream is cut there.
	- A001: each receipt is appended to the ledger with the hash of the previous entry, so the executed sequence cannot be edited afterwards, and the same file serves for crash recovery and replay.
4. **Why it works.** Validation per line costs microseconds next to model streaming, so acting overlaps with thinking. A bad line is stopped before it runs, and the ledger records exactly which prefix of the plan ran.
5. **Needs.** A line grammar mapped onto the existing `ControlCmd` variants; streamed output from the provider adapter; ledger event kinds for receipts.
6. **Risks and assumptions.** A later line may depend on the screen reacting to an earlier one, so the grammar needs `wait` and the change check of other ideas. Assumption: the providers stream text with low enough delay between lines (to be measured). The stop flag must be checked before every line.
7. **One test.** Stream a five-line plan with an invalid fourth line. Lines one to three must run, line four must be rejected with a receipt, line five must not run, and the ledger must verify.

---

## P05 Read-only scouts on a hidden desktop (pool rank 5, C0126: A021, A048, A083)

1. **Problem.** Many sub-tasks only need to look something up in a desktop app (read a document, check a setting). Doing that on the user's desktop takes the cursor and the focus from everyone.
2. **Concept.** Look-up sub-tasks run as read-only scouts whose apps are started on a hidden desktop in the same session. The scouts return short summaries. The parent checks a sample of the scouts' claims, weighted toward risky ones, instead of trusting or rechecking all of them.
3. **Mechanism.**
	- A083: the scout's programs are started on a separate, hidden desktop with its own windows, focus and input queue, so they never appear in front of the user. Whether capture and accessibility reads work there is to be verified.
	- A021: the scout may read but not change anything; it works in its own context, and only its short summary returns to the parent.
	- A048: the parent re-verifies a random sample of scout claims, weighted toward claims a later action depends on, and infers how far the rest can be trusted.
4. **Why it works.** Reading does not need the shared pointer, so taking it off the visible desktop removes contention entirely for that class of work.
5. **Needs.** Desktop creation and process launch on a named desktop, through the helper process (no unsafe), to be verified; a read path that does not use injected input (accessibility tree or window capture).
6. **Risks and assumptions.** Injected input is not expected to reach a non-visible desktop (to be verified), so a scout that has to click to navigate cannot work there. Some apps allow one instance per session and would open on the visible desktop instead.
7. **One test.** Open a known text file in Notepad on a hidden desktop and read its contents through the accessibility tree, with the visible desktop's foreground window and cursor position unchanged.

---

## P06 Lease watchdog (pool rank 6, C0006: A030, A035, A058)

1. **Problem.** The input lease serialises all agents. A sequence that hangs, or one that holds the lease through a long `wait`, freezes every other agent, and a key or button left pressed corrupts the next agent's input.
2. **Concept.** The lease becomes a lease with a deadline. The holder must stay alive within a time limit that the permission level sets. If it does not, a watchdog takes the lease back, releases any pressed keys and buttons, and marks the holder's command as failed.
3. **Mechanism.**
	- A058: one process-wide lease around each command or sequence, with the wait time recorded.
	- A035: an independent timer must be reset by the lease holder between steps; if the reset is late, the watchdog forces a defined safe state (all modifiers and buttons released, lease handed to the next waiter). The holder cannot block the timer by hanging.
	- A030: the permission level fixes the longest lease hold and whether long sequences are allowed at all.
4. **Why it works.** A plain mutex cannot be taken back from a hung holder; a lease with an owner token and a deadline can. Releasing pressed inputs at the hand-over keeps one agent's failure from leaking into the next agent's typing.
5. **Needs.** Replacing the `INPUT_LEASE` mutex with an owner-token lease and deadline; a key-up and button-up sweep in enigo; the stop flag still overrides everything.
6. **Risks and assumptions.** A sequence that is cut halfway leaves the target app in a partial state; that is reported, not hidden. The limit must allow genuine slow steps (to be measured from the recorded lease times).
7. **One test.** Make one agent's sequence hang while holding Shift down. Within the limit, a second agent's queued `type` command must run and produce lowercase text.

---

## P07 Secret only inside the job (pool rank 7, C0122: A029, A031, A082)

1. **Problem.** A desktop or shell task sometimes needs a real credential. Today the surrogate is swapped in when an authorised tool runs, but a process started with the secret can outlive the task.
2. **Concept.** A real secret is only ever placed into processes inside the task's job object, only after the person confirms that use, and the job is killed when the task ends, so no process holding the secret survives it.
3. **Mechanism.**
	- A029: the model sees only a placeholder; the host substitutes the real value at launch and scrubs it from output.
	- A031: before the first launch that needs the real value, the agent states what will receive it and waits for the person's confirmation.
	- A082: the receiving process runs in the task's job with kill-on-close, so it and its children end with the task (no admin rights needed, to be verified).
4. **Why it works.** The secret's lifetime is bound to a kernel object that the harness controls, and the confirmation names exactly which process gets it.
5. **Needs.** The vault and surrogate code that exists; job creation (crate or helper, to be verified); a confirmation prompt in the UI.
6. **Risks and assumptions.** A process can still send the secret out over the network or write it to disk during its life; the job limits lifetime, not data flow. Programs that hand work to an already running instance leave the job.
7. **One test.** Launch a child that prints a surrogate-backed variable and then sleeps; end the task. The output must show the placeholder, and no process holding the value may remain.

---

## P08 Desktop macros as checked skill capsules (pool rank 8, C0069: A018, A022, A069)

1. **Problem.** Repeated desktop routines (open app, go to menu, fill fields) cost one model turn per step.
2. **Concept.** The model writes a routine once as a short script of control commands. The script is stored as a skill capsule, loaded only when a task matches, and checked by a dry run every time before it runs live, so one model turn runs the whole routine.
3. **Mechanism.**
	- A018: several control commands run as one script on the host; only the final result returns to the model, so several round trips become one.
	- A022: the script is kept as a Markdown capsule whose header alone sits in the prompt; the body loads when the task matches.
	- A069: before each live run, the script runs in dry-run mode, which parses, validates and receipts every command without sending input, and the live run starts only if the dry run passes.
4. **Why it works.** Routines skip per-step model latency, and the dry run catches syntax and argument errors before the screen is touched.
5. **Needs.** The `sequence` command already exists; a capsule format for it; skill loading exists.
6. **Risks and assumptions.** Dry run checks form, not screen state: a moved button still fails at run time. Close to the earlier run's "navigated batch" idea (P06 of 2026-12-15), which batched tool calls under a watching agent; this version replaces the watcher with a dry run and a stored capsule.
7. **One test.** Store a three-step routine with an invalid key name in step 3. The dry run must reject it and no input must be sent; the corrected routine must run in one model turn.

---

## P09 Prompt to activity graph with zone claims (LLM arm, best, L002: A012, A074, A076)

1. **Problem.** One complex prompt ("summarise these three PDFs, put the totals in Excel, email the result") runs as one long serial loop, although most of its parts do not need the screen or each other.
2. **Concept.** The prompt is planned once into a dependency graph of activities. Each activity declares the zones it needs: the input channel, a given window, a file, or none. A scheduler starts every activity whose inputs are ready on a shared-prefix worker, critical path first. Activities with disjoint zones run at once; only those that claim the same zone, chiefly the input channel, are serialised.
3. **Mechanism.**
	- A074: activities form a graph in which an edge means one needs another's result; ready activities are issued as far as limited units allow, preferring the longest remaining chain.
	- A076: each activity must hold the interlock for each zone it claims before it starts and release it when done; disjoint claims run in parallel.
	- A012: each activity runs on a lightweight worker in the same process with a byte-identical prompt prefix, so the prefix cache is paid once.
4. **Why it works.** Total time falls toward the length of the critical path instead of the sum of all steps, and the single cursor is treated as one more zone instead of a global block.
5. **Needs.** A planner step that emits the graph with zone claims; the existing `fork_named_workers`; the lease extended to named zones (input channel, window id, file path).
6. **Risks and assumptions.** A planner that under-declares zones lets two activities collide; the input-channel zone must therefore be claimed automatically by any computer-tool call, not by the plan. Planning adds one model call (cost to be measured).
7. **One test.** A prompt with two file-only activities and one desktop activity must finish in less wall time than the same prompt run serially, with no interleaved input in the lease log.

---

## P10 Per-agent desktop container (LLM arm, median, L004: A081, A082, A083)

1. **Problem.** Background agents share the user's desktop, so their windows pop up, steal attention and compete for the cursor.
2. **Concept.** Each background agent gets its own container: a hidden desktop for its windows and a job object for its processes. It observes its windows by per-window capture and is shut down by closing the job.
3. **Mechanism.**
	- A083: the agent's apps start on a separate hidden desktop in the same session, with their own windows and focus.
	- A081: the agent observes its windows by rendering each window to an image, without bringing anything to the front.
	- A082: all the agent's processes sit in one job object with resource caps and kill-on-close.
4. **Why it works.** Windows, focus and processes are all separated per agent with operating-system objects an ordinary user may create (to be verified), and teardown is one call.
5. **Needs.** Helper process for desktop creation and launch on a named desktop; per-window capture (xcap or helper) on a non-visible desktop, to be verified; job objects.
6. **Risks and assumptions.** Injected mouse and keyboard input is not expected to reach a non-visible desktop (to be verified); without it, the agent can act only through interfaces that do not need the input channel. Window capture on a desktop that is not being composed may return blank images (to be verified).
7. **One test.** Start Notepad on a hidden desktop, type into it by any non-unsafe means, and capture the window. The capture must show the typed text, with the user's visible desktop and cursor unchanged.

---

## P11 Priority-inheriting lease queue (random arm, best, R006: A040, A072, A074)

1. **Problem.** A background agent holding the input lease can keep the user's own urgent request waiting, and the order in which waiting agents get the lease is arbitrary.
2. **Concept.** Waiters for the input lease are ordered by priority and by how much of their task graph they unblock. When a high-priority waiter (the user's foreground request) is blocked by a low-priority holder, the holder inherits the high priority: it skips its voluntary waits, finishes its current command and hands over at the next safe point.
3. **Mechanism.**
	- A072: the holder of a lock that a higher-priority task waits for runs at the waiter's priority until it releases.
	- A074: among equal-priority waiters, the one on the longest remaining chain of its task graph goes first.
	- A040: messages that arrive meanwhile are queued and delivered at the next safe point; side questions are answered without entering the busy task.
4. **Why it works.** Medium-priority background work can no longer delay the user's request by delaying the lease holder, and lease order follows what shortens total time.
5. **Needs.** A lease with an ordered wait queue instead of a plain mutex; a priority field on each task; safe points in `sequence`.
6. **Risks and assumptions.** Assumption: a sequence can be ended early at a safe point without leaving the target app inconsistent. Overlaps P06 (both replace the plain mutex).
7. **One test.** Hold the lease with a background sequence containing a long wait, then submit a user request. The user request must get the lease at the next safe point instead of after the wait.

---

## P12 Batched lease admissions (random arm, third of ten by F, R005: A006, A018, A072)

1. **Problem.** Agents that take the input lease once per click re-queue many times per task, and under load every agent slows.
2. **Concept.** Desktop work must be submitted as a batch script, which takes the lease once. An admission gate refuses or defers new batches when the queue is full, and a batch holder inherits the priority of the most urgent waiter.
3. **Mechanism.**
	- A018: several control commands run as one script with one result, so one lease acquisition covers many steps.
	- A006: near capacity, new batches are deferred at the entrance with an immediate reply.
	- A072: a batch holder blocking a higher-priority waiter runs at that priority until it releases.
4. **Why it works.** Fewer lease hand-overs, and a predictable wait for admitted batches.
5. **Needs.** The `sequence` command; a queue limit; priority on tasks.
6. **Risks and assumptions.** Long batches hold the lease longer, which raises the wait of others; the pieces are only loosely linked (the judges called batching bolted on).
7. **One test.** Under three agents, the number of lease acquisitions per task must fall and the median lease wait for admitted batches must stay within a set bound (to be measured).
