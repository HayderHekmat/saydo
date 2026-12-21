# Report: alien ideation for concurrent desktop control

Run of 2026-12-19. Frame and the decisions fixed before scoring: `frame.md`. Full proposals: `proposals.md`. Reviews with evidence and search logs: `judging/critique_odd.md` and `judging/critique_even.md`. Tournament: `judging/tournament.json`.

All scores are structured judgments by LLM judges, not measurements. Where no earlier version of an idea turned up, this report says "not found in the sources examined", which does not establish novelty. The reviewers were told to use only generic web search terms with no project details; their queries were not checked.

## Result in short

- **Catalogue.** It grew from 55 to 87 atoms (A056-A087), from 15 to 23 groups (G16-G23) and from 18 to 27 actors. The new actors are freefall, window managers, air-traffic control, databases, netcode, CPU design, OS schedulers, robotics and the Windows platform. 29 of the 87 atoms (33 %) come from adjacent fields.
- **Scoring.** 150 sets were scored: 130 mechanical pool sets, 10 LLM picks and 10 random sets. Eight scoring subagents did the work: three for each coherence order and two for availability.
- **Beta.** The guard failed at beta 0.7, so the pool was ranked at beta 0.4.
- **Proposals.** 12 proposals were decoded and reviewed: none kept unchanged, 9 kept in a fixed form and 3 dropped.
- **Tournament order.** P06, P02, P09, P10, P04, P01, P11, P03, P07.
- **Overlap with the team's plan.** The critique found `docs/adr/0010-concurrent-desktop-control.md`, which was untracked and written while this run was going on. It already proposes:
	- a prompt splitter (part 2);
	- streamed commands and typed judgments (part 6);
	- per-step clocks (part 7);
	- Job Objects and a second desktop (part 4);
	- background-window input (part 5).

	P04 and P09 are therefore close to the team's own plan, and P03 and P10 overlap parts 4 and 5. Availability was not rescored for this (deviation 6).

## Beta and the guard

Rule fixed before scoring: beta 0.7 stands only if the mean coherence of the top 8 is at least 1.0 above the random arm's mean coherence.

| | Mean C | Mean A |
| :- | :- | :- |
| Pool (130 mechanical sets) | 2.24 | 3.23 |
| Random arm (10) | 2.45 | 3.00 |
| LLM arm (10) | 4.50 | 3.60 |
| Top 8 at beta 0.7 | 2.69 | 2.19 |
| Top 8 at beta 0.4 | 4.06 | 3.31 |

At beta 0.7 the gap is 0.24, so the rule fails. Six of the top 8 sets at 0.7 had a coherence of 2.5 or less, and their low availability came from atoms that have nothing to do with each other. The pool was ranked again at beta 0.4, where the gap is 1.61 (`ranked.json`). The failed ranking is kept in `ranked_beta0.7_guard_failed.json`.

## Ideas in tournament order

- **C** is coherence, from 1 to 7: the mean of two passes by different judges.
- **U** is unavailability, the negative of A, where A is the mean of the two highest actor scores.
- **F** is the fused score at beta 0.4 on pool z-scores. Arm sets are scored against the pool's mean and standard deviation.
- **Wins** are out of 16: 9 kept proposals, every pair judged in both orders.

### 1. P06 Fenced input lease (pool, rank 6, C0006)

- **Summary.** The process-wide input mutex becomes a lease with an owner number (epoch). The epoch is checked, together with the stop signal, before every step of a `sequence` and every chunk of typed text. Stop or a hold limit then cuts a running sequence between steps instead of letting it run to its end, and the cut call is logged with a partial receipt.
- **Atoms.** A030 permission mode ladder, A035 watchdog timer, A058 process-wide input lease.
- **Scores.** C 4.0, U -3.5, F 1.189.
- **Verdict.** Fix:
	- Use a fixed hold limit, not one per permission level: no general ladder exists, and `ComputerUseMode` covers only the desktop.
	- Add a timeout and kill on the PowerShell child in `activate_window_by_ids`. Re-checked: it waits with `.status()` and no timeout.
	- Add a left-button release on the `Drag` error path. Re-checked: a `?` after the press returns before the release.
- **Novelty risk.** General idea high, specific version low to medium. A fenced lease for desktop agents was not found in the sources examined.
- **The one test.** Hang the focus helper, or press Stop during a `wait` inside a `sequence`. The old holder must send no further step, and a waiting agent must get the lease within the limit.
- **Tournament.** 16 of 16.

### 2. P02 Stale-target check under the lease (pool, rank 2, C0034)

- **Summary.** The model names click targets by number from an accessibility element table. Just before input is sent, while the lease is held, the dispatcher checks that the number still exists in the table version the model saw, so an agent never clicks on a screen another agent has changed since.
- **Atoms.** A008 advisor pseudo-tool, A047 driver and navigator, A062 element ids checked against the table the model saw.
- **Scores.** C 4.0, U -3.0, F 1.464.
- **Verdict.** Fix:
	- Drop the separate navigator model and keep the deterministic check under the lease.
	- Consult the advisor only when the agent asks after a rejection.
	- Record any fallback to raw coordinates in the receipt.
- **Novelty risk.** General idea high (freefall checks ids), specific version medium. A re-check under a shared input lease was not found in the sources examined.
- **The one test.** Change the target window between the table snapshot and the click. The click must be rejected with a stale-table reason and no input sent.
- **Tournament.** 14 of 16.

### 3. P09 Prompt splitter with dependency edges (LLM arm, best, L002)

- **Summary.** One prompt is split into activities that run as parallel shared-prefix workers. An activity may declare that it needs another's result, and ready activities start first along the longest dependency chain. Wall time falls toward the critical path, while desktop input stays serialised by the lease.
- **Atoms.** A012 shared-prefix parallel workers, A074 list scheduling over a dependency graph, A076 workcell zone interlocks.
- **Scores.** C 6.0, U -3.0, F 2.983.
- **Verdict.** Fix:
	- Build ADR 0010 part 2's splitter plus optional dependency edges.
	- Drop window zones and keep the input claim per command (the existing lease).
	- Turn file claims into a per-worker write subfolder (ADR part 4, Small).
	- Wire `/api/fork` and `/api/run` to the emergency stop first.
- **Novelty risk.** General idea high, specific version medium. It is close to the team's own ADR 0010 part 2; only the dependency edges and the critical-path order are new.
- **The one test.** A prompt with two file-only activities and one desktop activity must finish in less wall time than the same prompt run serially, with no interleaved input in the lease log.
- **Tournament.** 12 of 16.

### 4. P10 Hidden-desktop spike (LLM arm, median, L004)

- **Summary.** A helper process launched on a separate, hidden desktop starts an app, sets its text through UI Automation and captures the window, without touching the user's cursor or focus. If this works, background agents get their own desktop; if it does not, ADR 0010 parts 4 and 5 can close the question.
- **Atoms.** A081 capture of a covered window, A082 job objects, A083 separate desktop objects.
- **Scores.** C 5.5, U -5.0, F 1.506.
- **Verdict.** Fix, as a spike only, not a feature:
	- Add a visible per-agent indicator and stop-to-teardown before any real use.
	- Leave the job-object half to the roadmap's `shell` item.
	- Expect possible flags: the reviewer noted that hidden desktops are also a known malware pattern, so enterprise endpoint protection may flag them (to be verified).
- **Novelty risk.** General idea high, specific version medium.
- **The one test.** From the helper, start Notepad on a hidden desktop, set its text through the UIA ValuePattern and capture it with PrintWindow. The image must show the text, and the visible foreground window and cursor must be unchanged.
- **Tournament.** 10 of 16.

### 5. P04 Streamed tool blocks (pool, rank 4, C0036)

- **Summary.** The turn loop runs each tool block as soon as it is complete in the model's streamed output, one at a time and logged, so acting overlaps with generation. Stop waits for the block in flight, logs it and runs nothing further.
- **Atoms.** A001 hash-chained event ledger, A069 dry-run control, A070 line-by-line streamed execution.
- **Scores.** C 4.5, U -4.0, F 1.295.
- **Verdict.** Fix, and merge into ADR 0010 part 6:
	- Drop the "replay tape" claim; receipts are already on the ledger.
	- Gate the change on the part 7 per-step clocks and a baseline.
	- One premise is contradicted and was re-checked: only the bring-your-own-agent adapter streams (`stream.rs`, `byoa.rs`), and only to the display. The Gemini, Anthropic and OpenAI adapters do not stream.
- **Novelty risk.** General idea high, specific version medium. It is largely the team's own plan.
- **The one test.** A five-block plan with an invalid fourth block must run blocks one to three, reject four and never run five, and block one must start before the response ends.
- **Tournament.** 8 of 16.

### 6. P01 Desktop-busy reply at the lease (pool, rank 1, C0027)

- **Summary.** The lease exposes its holder and queue depth, and a request that needs desktop control gets an immediate "queued behind X, position N" reply instead of a silent wait. Requests that do not need the desktop run in parallel, and waiting requests are drained on Stop.
- **Atoms.** A006 admission control, A040 input queue and side question, A079 intent and screenshot-need classifier.
- **Scores.** C 4.5, U -3.0, F 1.844.
- **Verdict.** Fix:
	- Decide at the lease, not at the door.
	- Define desktop need as "uses the computer tool in Control mode" or an explicit `needs_input` question, not the needs-screenshot answer.
	- Drop side questions: separate chats already answer in parallel.
- **Novelty risk.** General idea high, specific version medium.
- **The one test.** Run two desktop tasks and one pure question at once. The question must answer first, and a third desktop request must get the queue reply at once.
- **Tournament.** 6 of 16.

### 7. P11 User-first lease queue (random arm, best, R006)

- **Summary.** The input mutex becomes an ordered wait queue that serves the user's own requests first and other agents in arrival order. Stop is checked between steps and while waiting.
- **Atoms.** A040 input queue and side question, A072 priority inheritance, A074 list scheduling over a dependency graph.
- **Scores.** C 4.5, U -2.5, F 2.118.
- **Verdict.** Fix:
	- Drop the priority inheritance and the critical-path tie-break, which have no defined effect on this lease.
	- Build it together with P06 as one lease change.
- **Novelty risk.** General idea high (a priority queue on a lock), specific version low to medium.
- **The one test.** A background sequence with a long wait holds the lease. A user request submitted meanwhile must be served next, ahead of earlier background waiters.
- **Tournament.** 4 of 16.

### 8. P03 Job object for shell (pool, rank 3, C0039)

- **Summary.** Every process a task starts through the shell tool goes into one job object per task, with kill-on-close and caps on CPU, memory and process count, so Stop ends grandchildren too. The caps are stricter for read-only agents and for self-written draft procedures under test.
- **Atoms.** A023 offline consolidation into quarantined drafts, A030 permission mode ladder, A082 job objects.
- **Scores.** C 4.0, U -3.0, F 1.464.
- **Verdict.** Fix:
	- Narrow it to `shell` and leave `open_app` out.
	- Tie the caps to the read-only Sentinel and to drafts, not to a ladder that does not exist.
	- Create the job through a safe wrapper crate or a launcher helper. `Cargo.lock` has only `windows` and `windows-sys`, as transitive dependencies, so a safe job-object crate is still to be verified.
	- This is an existing roadmap item, so implement it rather than claim it as new.
- **Novelty risk.** General idea high, specific version medium.
- **The one test.** Stop must kill a grandchild of a `shell` call.
- **Tournament.** 2 of 16.

### 9. P07 Secret-scoped shell job (pool, rank 7, C0122)

- **Summary.** A real credential is placed only into a shell process inside the task's job, after a per-use confirmation that Stop can cancel. The job is killed at task end, so no process holding the secret outlives the task.
- **Atoms.** A029 secret surrogates with output scrubbing, A031 ask before acting, A082 job objects.
- **Scores.** C 4.0, U -3.5, F 1.189.
- **Verdict.** Fix, as an option on P03, not as a feature of its own. The test is corrected to argument injection plus a detached grandchild.
- **Novelty risk.** General idea high, specific version medium.
- **The one test.** Inject the secret as an argument to a child that starts a detached grandchild. After the task ends, no process holding the value may remain.
- **Tournament.** 0 of 16.

## Dropped

| Proposal | Set, arm | Atoms | C | U | F | Reason |
| :- | :- | :- | :- | :- | :- | :- |
| P05 Read-only scouts on a hidden desktop | C0126, pool rank 5 | A021, A048, A083 | 3.0 | -2.0 | 1.253 | Adds little to screenshots, which take no lease. No UIA reader exists to build on. Processes stay invisible to the user. Hidden desktops are a flagged malware pattern on an enterprise machine. Sampling claims that feed actions is unsafe. |
| P08 Desktop macros as checked skill capsules | C0069, pool rank 8 | A018, A022, A069 | 4.5 | -4.5 | 1.021 | The parser already checks every `sequence` step before any input, so the dry run adds nothing. Batching is the existing `sequence` and the earlier run's P06. |
| P12 Batched lease admissions | R005, random arm, third of ten by F | A006, A018, A072 | 3.0 | -3.0 | 0.704 | Batching exists. Inheritance has no defined effect on this lease. Longer mandatory holds work against stopping. The surviving part, an acquire timeout that returns "desktop busy", folds into P06. |

## Ranked, not decoded (bound)

| Rank | Set | Atoms | C | U | F |
| :- | :- | :- | :- | :- | :- |
| 9 | C0046 | A035 watchdog, A083 separate desktops, A085 countdown confirmation | 3.0 | -2.5 | 0.979 |
| 10 | C0061 | A056 input grab, A074 list scheduling, A087 speed and separation monitoring | 3.0 | -2.5 | 0.979 |
| 11 | C0003 | A058 input lease, A061 optimistic concurrency, A084 warm helper process | 4.0 | -4.0 | 0.915 |
| 12 | C0091 | A028 path jail and allow-list, A070 streamed execution, A080 accessibility control patterns | 4.0 | -4.0 | 0.915 |

## Comparison of arms

- **LLM arm.** It was by far the most coherent arm: mean C 4.50, against 2.24 for the pool. Its two decoded sets took tournament places 3 and 4. It also had the highest availability (3.60), and the critique found both of its ideas close to the team's ADR 0010. That matches the skill's warning that LLM picks drift toward familiar ground.
- **Pool.** Coherence was low (2.24), because uniform triples over 87 atoms mostly mix unrelated mechanisms. After the beta-0.4 re-rank, six of its eight decoded sets survived in fixed form. The pool supplied the two tournament leaders, P06 and P02, which no LLM pick contained.
- **Random arm.** Coherence was 2.45, close to the pool's, as expected. Its best set (P11) survived only by merging into P06, and its third set (P12) was dropped.

## Code findings from the review

These matter regardless of which idea is built.

- **Stop cannot cut a started tool call.** A `sequence` holds the lease for up to 16 steps, with waits of up to 5000 ms each, and runs to its end after Stop. Re-checked in `parse_control_cmd`.
- **The focus helper can hold the lease without limit.** `activate_window_by_ids` waits on `powershell.exe` with `.status()` and no timeout. Re-checked.
- **A failed drag can leave the left button pressed.** The `Drag` arm returns early through `?` after the press and before the release. Re-checked.
- **"User input always wins" has no mechanism.** Reported by the reviewers, not re-checked: no detection of the user's physical input was found in `crates/`. The UI's double-Esc kill works only while that page has focus.
- **Some entry points bypass the emergency stop.** `/api/run`, `/api/fork` and the heartbeat tick are not yet reached by it (ROADMAP "Also open"). Reported by the reviewers, not re-checked.

## Catalogue changes

- **New atoms (A056-A087).**
	- freefall: 7 atoms.
	- Valence code: 7 atoms (input lease, desktop metadata cache, speculative screenshot, dry run, zero-token shortcuts, intent classifier, warm helper process).
	- Window managers, ATC, databases, netcode, CPU, OS schedulers, compilers and robotics: 14 atoms.
	- The Windows platform: 5 atoms, all marked "to be verified".
- **Repertoire fix.** A009 moved into the team repertoire, as the 2026-12-15 report asked.
- **Unchanged.** A001-A055 and G01-G15.
- **Intruder check.** It took three rounds and ended in these merges:
	- ownership and resource claims became G16;
	- validation and speculation became G17;
	- background-window control was merged into containment as G22, which was not checked again.

	Details: `judging/intruder_check.md`.
- **Single-source group.** G19 has only freefall atoms (streamed execution and the six-clock breakdown). This is noted, not resolved.

## Deviations from the skill defaults

1. **Smaller run.** 150 sets instead of 300 plus arms, and at most 8 scoring subagents (the requester's bound). Availability batches held 75 sets, above the skill's 25-50.
2. **Filtered pool.** The pool kept only sets with at least one new atom and none from the earlier run (`frame.md`, decision 2).
3. **Availability judges.** There were two, one per half. The batch 1 judge reported that it generated its scores with a repertoire-overlap script instead of judging each cell; batch 2's method was not reported. The two halves have similar distributions (mean A 3.31 and 3.17).
4. **Coherence passes.** Passes A and B were run by different judges on different batch mixes. Only 2 of 150 sets differ by 2 or more between them.
5. **Integer scores and the intruder check.** All scores are integers. The intruder check used small fresh judges over three rounds, and the last merge was not re-checked.
6. **ADR 0010 found during the critique.** It was written while this run was going on and covers A070, A077, A071, A080, A082 and A083 in part. These atoms should be in the team repertoire, which would lower U for P04, P09, P10 and P03. Not rescored.
7. **Tournament and review judges.** One tournament judge did both orders. It reported ranking by one fixed order, so the two orders agree on every pair and are not independent. The two reviewers and the tournament judge were outside the scoring cap.
8. **Same author for picks and proposals.** The decoder wrote both the LLM-arm picks and all proposals. Judges and reviewers were fresh, and saw blind ids in scoring and blind labels in the tournament.
9. **Random-arm decode.** Frame decision 8 called for the random arm's best and median sets. The second decoded random set, R005 (P12), is third of ten by F, not the median (R001 or R008). It was not re-decoded.
10. **This report.** The ideation agent could not write `report.md` itself (blocked for subagents). It returned this text, and the coordinator saved it unchanged.

## Files

- **Run folder**
	- `frame.md`
	- `candidates.json` (150 sets with arm and blind id), `pool.json`
	- `scores.json`, `pool_scores.json`, `arm_scores.json`
	- `ranked.json` (beta 0.4), `ranked_beta0.7_guard_failed.json`
	- `proposals.md`, `report.md`
- **`judging/`**
	- Scripts: `extend_catalogue.py`, `build_sets.py`, `build_batches.py`, `merge_scores.py`
	- Judge inputs and outputs: `atoms.txt`, `actors.txt`, batch files, `out_batch_*.json`, blind key `key.json`
	- Checks and critiques: intruder puzzles, `intruder_check.md`, `critique_odd.md`, `critique_even.md`
	- Tournament: `tournament_input.md`, `tournament_schedule.txt`, `tournament.json`
- **Catalogue**: `../../catalogue.json`, `../../catalogue.md`
