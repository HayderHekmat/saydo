# Tournament input (blind)

Each entry is a kept proposal in its fixed form after review. Goal of all ideas: concurrent multi-task desktop control and lower latency in a Rust agent harness on Windows 11 (one cursor and one focus per desktop, no unsafe Rust, no admin rights, no new hosted service, the user can always stop).

## T1
Fenced input lease. The process-wide input mutex becomes a lease with an owner number (epoch) that is checked before every step of a multi-step input sequence and before each chunk of typed text. The same check reads the stop signal, so Stop or a hold-time limit cuts a running sequence between steps; the cut call is logged with a partial receipt. Also: a timeout and kill on the helper child used to focus windows (today it can hold the lease without limit), and a mouse-button release on the drag error path. Test: hang the focus helper or stop during a wait; the old holder sends no further step and a waiter gets the lease within the limit.

## T2
Prompt splitter with dependency edges. One prompt is split into activities (a zero-token matcher first, else one short model call) that run as parallel workers sharing one cached prompt prefix. Activities may declare that one needs another's result; ready activities start first along the longest dependency chain. Desktop input stays serialised per command by the existing lease; each worker writes only in its own workspace subfolder. The parallel entry points are wired to the emergency stop first. Test: a prompt with two file-only activities and one desktop activity finishes faster than serially, with no interleaved input in the lease log.

## T3
Desktop-busy reply at the lease. The lease exposes its holder and queue depth. A request that needs desktop control (the computer tool in control mode, or an explicit needs-input question added to the existing intent classifier) gets an immediate "queued behind X, position N" reply instead of a silent wait; requests that do not need the desktop run in parallel. Waiting requests are drained on Stop. Test: two desktop tasks and one pure question at once; the question answers first and a third desktop request gets the queue reply at once.

## T4
Hidden-desktop spike. A helper process launched on a separate, hidden desktop in the user's session starts Notepad, sets its text through the accessibility value interface and captures the window by rendering it to an image, all without touching the visible cursor or focus. Only if that works: a visible per-agent indicator and stop-to-teardown before any real use. Test: the captured image shows the text, and the visible desktop's foreground window and cursor are unchanged.

## T5
Job object for shell. Every process a task starts through the shell tool goes into one kernel job object per task with kill-on-close and CPU, memory and process-count caps, created through a safe wrapper crate or a launcher helper (no unsafe code). Caps are stricter for read-only agents and for self-written draft procedures under test. Test: Stop kills a grandchild of a shell call.

## T6
User-first lease queue. The input mutex is replaced by an ordered wait queue that serves the user's own requests first and other agents in arrival order. The current holder keeps the lease until its sequence ends, but Stop is checked between steps and while waiting, so Stop ends both waiting and running sequences. Test: a background sequence with a long wait holds the lease; a user request submitted meanwhile is served next, ahead of earlier background waiters.

## T7
Stale-target check under the lease. The model names targets by number from an accessibility element table. Right before input is sent, while holding the lease, the dispatcher re-checks that the number exists in the same table version the model saw and rejects stale targets with a reason. The stronger advisor model is consulted only when the agent asks after a rejection; a fallback to raw coordinates is recorded in the receipt. Test: change the window between table and click; the click is rejected and not sent.

## T8
Secret-scoped shell job. An option on the per-task shell job: a real credential is placed only into a shell process inside the task's job, after a per-use confirmation that Stop can cancel; the model sees only a placeholder and output is scrubbed; the job is killed at task end, so no process holding the secret outlives the task. Test: inject the secret as an argument to a child that starts a detached grandchild; after the task ends, no process holding the value remains.

## T9
Streamed tool blocks. The turn loop runs each tool block as soon as it is complete in the model's streamed output, one block at a time and logged, instead of waiting for the full response. Stop waits for the block in flight, logs it and runs nothing further. Gated on first adding per-step clocks (observe, model, dispatch, input) and a baseline. Test: a streamed five-block plan with an invalid fourth block runs blocks one to three, rejects four, never runs five, and starts block one before the response ends.
