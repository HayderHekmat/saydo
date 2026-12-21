# Frame: concurrent desktop control, 2026-12-19

Method: skills `idea-atoms` and `alien-ideation` (adapted from arXiv 2603.01092). Run folder: `docs/ideation/runs/2026-12-19-concurrent-desktop/`. Catalogue: `docs/ideation/catalogue.json` and `catalogue.md`, extended in this run.

## Domain

Features for Valence, a Rust 2024 agent harness on tokio, primary target Windows, that make desktop control concurrent and faster. Four goals:

- (a) One complex typed or spoken prompt is split into several activities that run at the same time.
- (b) Several agents act at the same time on one Windows desktop.
- (c) Each agent is isolated from the others (a sandbox or a small or large container).
- (d) Lower latency end to end, from prompt to visible effect.

## What an idea must be

One concrete harness feature or mechanism that serves at least one of goals (a) to (d).

Hard constraints (a reviewer rejects an idea that breaks any of them):

1. One physical cursor and one keyboard focus per desktop. An idea may not assume two agents can drive the same pointer or focus at once.
2. No unsafe Rust: the workspace has `#![forbid(unsafe_code)]`. An operating-system feature that needs foreign-function calls must be reached through an existing safe crate or a helper process, as the cursor overlay already does.
3. Runs on Windows 11 without administrator rights.
4. No hosted third-party service beyond the model providers the harness already calls.
5. Safety is non-negotiable: the user can always stop the agents, and user input always wins. No idea may delay, bypass or weaken stopping.

Windows facts that the run cannot check here (whether an API needs admin rights, whether injected input reaches a background window or a hidden desktop, whether a covered window can be captured) are marked "to be verified". Where a proposal depends on one, that fact becomes its one test.

## Already built or being built (own-team repertoire, not new ideas)

From the brief and the code under `crates/` as read on 2026-12-19. Files and functions are cited, not line numbers, because the code is being edited.

- `Orchestrator::fork_named_workers` runs named agents at the same time in a tokio `JoinSet`, all sharing one cached prompt prefix.
- The tool calls of one model turn run one after another, in the turn loop of `valence-orchestrator/src/engine.rs`. The stop flag is polled before each call, so a call not yet started is skipped after a stop.
- `ComputerTool` (`valence-tools/src/computer_tool.rs`) sends input with enigo and captures with xcap. It has a dry-run mode, a `sequence` command, `focus_window`, `open_app` and `open_url`, and a short-lived desktop metadata cache that is invalidated after control actions.
- Input lease, being added now: one process-wide mutex (`INPUT_LEASE`, `with_input_lease`) around each control command or sequence. A `wait` inside a sequence keeps the lease. The waited time is returned.
- Zero-token shortcuts (`fast_command.rs`, `match_fast_command`) and a decision classifier (`valence-gemini/src/decision.rs`) that returns the intent and whether a screenshot is needed.
- A speculative screenshot (`capture_speculative_screenshot`) is taken in parallel with that classification (`valence-ui/src/server.rs`).
- Cursor overlay (`cursor_overlay.rs`): a warm, hidden Windows Forms helper process controlled over stdin keeps the main binary free of unsafe code.
- Sentinel: capabilities, path jail, read-only mode, per-agent budgets.
- The earlier run's own-team atoms (ledger, budgets, model tiers, advisor, shared prefix, compaction, plan mode, peer review and others), unchanged in the catalogue.

## Do not re-propose (kept ideas of the 2026-12-15 run)

P10 reserved final answer; P09 advice memory keyed to code state; P04 workspace reconciliation on the heartbeat; P06 navigated batch; P01 blast-radius feed-forward; P08 audited rolling summary; P07 tool-server admission gate; P05 recipe regression bisect.

## Source facts for freefall (external actor)

github.com/walidboulanouar/freefall (MIT, Python brain plus Swift macOS app), as given in the brief. No web lookup was made.

- ChangeGate keeps a frame when the mean absolute difference of a 96x60 grayscale thumbnail is 1.5 or more, or when a 2 s heartbeat has passed. Frames are downscaled, JPEG quality 70, timestamped.
- LineParser executes one command per line as its newline arrives while the planner still streams. Element ids come from an accessibility table and are checked against the table the model saw.
- A fast decision model answers typed judgments: 736 ms for five judgments against 2,619 ms to first text from a generative model, in a single run.
- Safety gate: allow and deny rules, risk scores, a countdown confirmation for send, delete and pay. Pressing Esc twice stops; user input pauses.
- Six clocks are logged per step.
- No multi-agent support and no sandboxing.

## Decisions fixed before scoring

1. **Bounds.** 150 sets in total: 130 mechanical pool sets, a 10-set LLM-pick arm and a 10-set random arm (the skill default is 300 plus about 10 and 10). At most 8 scoring subagents. That gives 3 agents for coherence in order A and 3 for order B, each with about 50 sets and a different batch mix. The other 2 agents score availability with 75 sets each, above the skill's 25-50 per batch.
2. **Pool composition.** Candidates are generated with `ideation.py candidates --k 3` over the whole extended catalogue with a larger `--n`. Sets with no atom from this run (A056 and up) are dropped, and so are sets already in the earlier run's `candidates.json`. The first 130 left, in script order, form the pool. Reason: with about 87 atoms, uniform sampling gives many sets made only of the older generic harness atoms, which would repeat the earlier run's pool.
3. **Random arm.** Ten sets drawn uniformly at random (seed 7) from the extended catalogue under the same filter, with no distinct-group rule.
4. **Blind ids.** Pool and arm sets are relabelled with blind ids and mixed in every batch, so the judges cannot tell the arms apart. The key is in `judging/key.json`.
5. **Judges get the full atom texts** in their prompt; batches carry only ids in the required order.
6. **Ranking.** The pool alone is ranked with `ideation.py rank`, beta 0.7, top 12, cap 2. Arm sets are scored against the pool's mean and standard deviation.
7. **Beta guard.** Beta 0.7 stands only if the mean coherence of the top 8 ranked sets is at least 1.0 above the random arm's mean coherence. Otherwise the run ranks again at beta 0.4 and records why.
8. **Decode.** The top 8 ranked sets plus 2 LLM-arm and 2 random-arm sets (the arm's best and median by F). Ranks 9-12 are listed as ranked, not decoded.
9. **Critique and tournament.** Run by fresh subagents outside the scoring cap: two reviewers, each with half of the proposals, and one blind tournament judge. Web searches for prior work use generic mechanism terms only, never project details.
