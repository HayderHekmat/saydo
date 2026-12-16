# Critique and tournament

Reviewer: the same agent that decoded the proposals (deviation from "fresh reviewer", see `frame.md`). Each proposal is checked against the frame constraints, the four jail elements, prior work and the project's own code and documents.

## Search log (prior work and evidence)

No web search. Sources examined: `README.md`, `GLOSSARY.md`, `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/adr/`, the source under `crates/` (read-only, `*.rs`, `*.js`, `*.html`), and the actor descriptions in the brief.

| Searched for | Where | Result |
| :- | :- | :- |
| `reconcil`, `stale`, `drift`, `out-of-band` | code, docs | no hit for reconciliation; "tamper" only for the ledger chain |
| `bisect`, `regress`, `recipe` | code, docs | no hit |
| `batch` | code, docs | no hit |
| `reserve`, `reserv` | code, docs | only the ordinary word "reserved"; no budget reservation |
| `admission`, `semaphore`, `circuit` | code, docs | "circuit" only for the budget breaker |
| `summar`, `rolling`, `fn compact`, `prune` | code, docs | `compact_history` prunes; one trigger `compact_after_chars`; no model-written rolling summary found |
| `cache` with `advi`, `memo` | code | no advice store; advisor input is `render_recent(turns, 8, 600)` |
| `detect_changes`, `dependents`, `blast`, `impact`, `feed-forward` | code, docs | no hit |
| `profile`, `preset` | code | `AgentProfile` in `valence-ui/src/state.rs` (name, role, optional fixed tier, focus text, budget, co-worker or advisor); `codebase_memory_preset` in `mcp_tool.rs` |
| `checklist`, `hysteresis`, `watchdog`, `sample`, `triage` | code | no hit |
| budget check | `valence-core/src/budget.rs` | `check_can_proceed` refuses when spent is already at or over the limit; no commitment is counted |
| worker budgets | `engine.rs`, `fork_named_workers` | remaining budget divided equally among workers at fork |
| ledger tool events | `engine.rs`, `dispatch_logged` | payload has tool name, call id, ok, output; call arguments are not in that payload |
| `mcp` tool | `mcp_tool.rs`, `policy.rs` | child process per exchange, 30 s limit per exchange, `authorize_mcp` per server |
| router | `router.rs` | escalates on consecutive errors or a repeated cycle, steps down after two clean turns, has a tier floor |

Finding that affects the catalogue: `AgentProfile` exists in Valence, so atom A009 (agent profiles) belongs partly to the own-team repertoire. The catalogue was scored without it. By the prefill rule this would raise the team's availability for set C0001 from 3 to 4 (A from 3 to 3.5, F from 1.25 to about 0.8), which leaves it inside the top 8. Not rescored, as fixed in `frame.md`.

---

## P01. Blast-radius feed-forward (C0001)

- **Tractability.** The router already has a tier floor and `AgentProfile` already has a fixed-tier field, so the switch is small. First thing that breaks: latency. Every write would start a server process and may re-index; time per write is to be measured. Fits two days if change detection is fast.
- **Safety screen.**
	- Path jail: no new file access by the agent.
	- Exec allow-list: the server is started by the harness under the existing per-server grant; no new command.
	- Secret surrogates: unaffected, provided the steering line is built by the harness from the count only. Text returned by the server comes from repository content and must not be copied into steering.
	- Control files: a profile can carry tool permissions (atom A009). A profile chosen by a signal that repository content can influence must not widen them.
- **Prior work.** Components: change detection, profile switch, anticipatory trigger. Closest: the router's `high_schema_complexity` input, an up-front signal, and static up-front routers, which the architecture document lists as a cliché. General idea (risk-based routing): novelty risk medium. Specific version (dependents count after a write raises the tier floor): not found in the sources examined, risk low to medium.
- **Evidence.** "Edits to widely used functions cause more follow-up errors": unsupported, no data. "The router reacts only after errors": supported by `router.rs`.
- **Verdict: fix.** The switch may only raise the tier floor and turn review on. It never changes permissions or tools, and steering text is harness-built.

## P02. Caller checklist with a sticky switch (C0021)

- **Tractability.** Buildable in a day.
- **Safety screen.** No jail element touched.
- **Prior work.** Checklist plus call paths is close to ranked set C0050 (checklist, plan mode, symbol search), which was not decoded. Novelty risk medium.
- **Evidence.** "The requirement would flip during a run": contradicted by the design itself; it is evaluated once.
- **Verdict: drop.** The two-mark switch has no job, so the set does not form one mechanism (C 3.5). The useful remainder, a caller item on a finish checklist, is a two-atom idea covered by C0050.

## P03. Read ledger balanced against the call closure (C0057)

- **Tractability.** First thing that breaks: every read needs extra graph calls to map file regions to functions, each a process start. The bookkeeping costs more than the reading it would save.
- **Safety screen.** Report-only would be harmless. Blocking reads outside the closure acts on a wrong reading whenever the call graph is incomplete.
- **Prior work.** The ledger already records every tool call once. Novelty risk low, but for lack of use.
- **Evidence.** "The call graph is complete": unsupported; dynamic dispatch, macros and configuration are outside it.
- **Verdict: drop.** The second entry adds nothing the single hash-chained ledger does not give, and the cost exceeds the saving.

## P04. Workspace reconciliation on the heartbeat (C0029)

- **Tractability.** Hash walk and comparison are plain Rust with the hashing already in the workspace; no model call. Needs path and content hash added to the write event. Fits two days. First thing that breaks: noise from build output; needs ignore rules from the start.
- **Safety screen.**
	- Path jail: the walk runs in the harness and must use the same path resolution as the jail, so that links out of the workspace are not followed.
	- Exec allow-list: nothing is executed.
	- Secret surrogates: the report holds paths and hashes only, never file content.
	- Control files: the last reconciled state must live in the ledger, not in a file the agent can write. Policy files are included in the walk, which adds a check on them.
	- New hazard: file names reach the model in the "changed since" list; treat them as data and clip them.
- **Prior work.** Components: ledger write events, on-disk change list, scheduled comparison. Closest: `ledger verify` (checks the chain, not the disk); file-integrity monitors in general. General idea: novelty risk high. Specific version (ledger against disk in an agent harness, reported by function): not found in the sources examined, risk low to medium.
- **Evidence.** "The ledger holds one side": partly supported; the event exists, the path and hash do not yet. "Changes happen outside the file tool": supported in principle (shell commands write files), frequency unknown.
- **Verdict: keep.**

## P05. Recipe regression bisect (C0045)

- **Tractability.** Over two days as written: it needs a recipe format, stored versions of skill and memory files, and a runner for older versions. None exists. First thing that breaks: a model run is not a repeatable test, so one chance failure misleads the search.
- **Safety screen.**
	- Path jail and exec allow-list: re-runs go through Sentinel like any run, but they repeat side effects.
	- Secret surrogates: unaffected.
	- Control files: restoring older skill or memory versions writes into the skills and memory folders. It must never treat a quarantined draft as promoted.
- **Prior work.** Components: recipes (goose), ledger, bisection (version control). General idea (regression testing of prompts): novelty risk medium. Specific version: not found in the sources examined. The ledger is described as a replay tape; a re-run command was not found.
- **Evidence.** "A recipe run is repeatable": unsupported.
- **Verdict: fix.** Narrow it: recipes plus fingerprints in the ledger; on failure show which fingerprints differ between the last good and first bad run; halving only on request, in read-only plan mode, with the cost shown first, on a temporary copy of the files.

## P06. Navigated batch (C0010)

- **Tractability.** A declarative list of tool calls with references to earlier results needs no interpreter. About two days with tests, the edge of the bound. First thing that breaks: error handling in the middle of a batch.
- **Safety screen.**
	- Path jail and exec allow-list: every step must be authorised at the moment it runs, with its final arguments, exactly as a single call is today. Checking only the submitted text would miss arguments built from earlier outputs.
	- Secret surrogates: a step output can contain a resolved secret. Today it is scrubbed before it reaches the model or the ledger. In a batch it would flow to the next step unscrubbed and could be written to a file. Every step output must be scrubbed before it is passed on.
	- Control files: unchanged, the file tool's protection applies per step.
	- New hazard: several side effects without the model reading in between. Stop at the first denial or error; limit the number of steps.
- **Prior work.** Components: batched calls, navigator, surrogate handling. Closest: Hermes script-batched tool calls (in the brief). General idea: novelty risk high. Specific version (declarative, each step jailed and scrubbed, watched): risk medium. `batch` not found in the Valence sources examined.
- **Evidence.** "Intermediate outputs are paid as context": supported; outputs enter the history, clipped. Size of the saving: to be measured.
- **Verdict: fix.** No script language; per-step authorisation and scrubbing; stop at first failure; step limit. The navigator is Sentinel plus at most one cheap model look.

## P07. Tool-server admission gate (C0056)

- **Tractability.** Counters and a limit on concurrent processes; under a day.
- **Safety screen.** Fails closed; no jail element touched. Hazard: a permanently refused server could go unnoticed; show the gate state in the UI.
- **Prior work.** This is the well-known circuit-breaker pattern. General idea: novelty risk high. In Valence: not found in the sources examined (the only breaker is the budget breaker).
- **Evidence.** "A slow server causes waiting and false escalation": supported by reading the code (30 s limit per exchange, a process per exchange, errors feed the router). "It happens often": unsupported.
- **Verdict: keep,** low priority.

## P08. Audited rolling summary (C0030)

- **Tractability.** Valence prunes but does not summarise, so the summary itself has to be built first. Summary, audit and UI prompt together are tight for two days. First thing that breaks: checking a "decision" against the ledger without another model call.
- **Safety screen.**
	- Path jail, exec allow-list, control files: untouched; the summary lives in the conversation, never in the prefix or a file.
	- Secret surrogates: the summary is written from already scrubbed context.
	- Hazard: a summary carries injected text across compaction. The audit and the hand-off reduce this; they do not remove it.
- **Prior work.** Components: fixed-section summary (Hermes), sampled check, hand-off (zerostack). General idea: novelty risk high. Specific version (sampled audit against a ledger, person asked on failure): not found in the sources examined, risk low to medium.
- **Evidence.** "The files-touched section can be checked against the ledger": supported once call arguments are logged. "Sampling is needed": contradicted for that section, a full check is as cheap.
- **Verdict: fix.** Check the files-touched section completely and mechanically; sample only the decisions, and show those to the person.

## P09. Advice memory keyed to code state (L001)

- **Tractability.** A bounded store plus file hashes; about a day and a half. First thing that breaks: the hit rate. The advisor's input is a rendering of recent turns, which will almost never repeat.
- **Safety screen.**
	- Path jail and exec allow-list: untouched.
	- Secret surrogates: advice is stored after scrubbing.
	- Control files: the store is model-written text reused in later tasks, a way for injected text to persist. It must be written by the harness only, added to the protected files, bounded, and shown to the model as data.
	- Hazard: advice that depends on a file it does not cite is not invalidated when that file changes.
- **Prior work.** Components: advisor tool, result store keyed by input hash, change-based invalidation. General idea (answer caches for model calls): novelty risk high. Specific version (advisor answers attached to code state and dropped when that code changes): not found in the sources examined, risk medium.
- **Evidence.** "The advisor is the most expensive call": supported (strongest tier, own budget line). "Questions repeat": unsupported.
- **Verdict: fix.** Key on the question text plus the hashes of the files the question cites, not on the conversation. Bound the store and protect it.

## P10. Reserved final answer (L002)

- **Tractability.** A reserve and release pair in the budget breaker and one estimate in the loop; about a day with tests.
- **Safety screen.** No jail element touched. The budget limit becomes stricter, not weaker.
- **Prior work.** Components: commitment accounting, per-worker shares, tool-less final turn. Closest: the equal split of the remaining budget at fork, and the final turn at the turn limit, both existing. General idea (budget reservation): novelty risk medium. Specific version (the final answer's cost reserved so that a budget stop still yields an answer): not found in the sources examined, risk low to medium.
- **Evidence.** "A worker stopped by the budget returns no answer": supported; `check_can_proceed` refuses once the limit is reached and the test suite covers only a trip on the answering turn. "The final-turn cost can be estimated": plausible, to be measured.
- **Verdict: keep.**

## P11. Admission rule for code memories (R001)

- **Tractability.** A graph call per memory write; buildable.
- **Safety screen.** No jail element touched.
- **Prior work.** Components: bounded memory, admission rule, call-path fan-in as importance. General idea (importance-ranked memory): novelty risk medium. Specific version: not found in the sources examined, risk low.
- **Evidence.** "Facts about widely called functions are used more": unsupported. It contradicts the existing rule that entries are replaced or merged.
- **Verdict: drop.** Weak premise, and it helps only memories that name a function.

## P12. Sampled cache audit of tool-server turns (R002)

- **Tractability.** Trivial.
- **Safety screen.** No jail element touched.
- **Prior work.** Cache-hit figures per turn are already part of the own-team repertoire (atom A011). Novelty risk high for the general idea and for the specific version.
- **Evidence.** "Checking every turn is too expensive": contradicted; the figure is recorded for every turn.
- **Verdict: drop.** Sampling has no job when the complete check is free.

---

## Tournament

Eight proposals entered (two kept, six in fixed form). Labels were shuffled and neutral: a = P08, b = P04, c = P10, d = P01, e = P06, f = P09, g = P07, h = P05. Every pair was judged in both orders on novelty, feasibility and value together. The same agent judged all pairs, so both orders agree everywhere; four pairs were close (marked *) and were decided by counting which proposal wins two of the three criteria.

| Pair | Winner (both orders) | Reason |
| :- | :- | :- |
| c, f * | c | benefit certain and a day's work; f depends on an unmeasured hit rate |
| c, e | c | same goal (cost), far less to build and no new surface |
| c, b | c | direct saving; b's value depends on how often unrecorded changes occur |
| c, d | c | no unsupported premise |
| c, a | c | fits the bound easily |
| c, g | c | larger value |
| c, h | c | h exceeds the bound unless narrowed |
| f, e | f | serves advisor, cost and code memory at once; e exists elsewhere |
| f, b | f | more goals served |
| f, d | f | larger saving per hit |
| f, a | f | less to build |
| f, g | f | larger value, less known |
| f, h | f | fits the bound |
| b, e * | b | less known and safer; e wins on value only |
| b, d | b | purely mechanical, no unsupported premise |
| b, a | b | no model call, fits the bound |
| b, g | b | less known, more value |
| b, h | b | fits the bound |
| e, d | e | larger, more certain saving |
| e, a | e | saves tokens; a spends them |
| e, g | e | larger value |
| e, h | e | fits the bound |
| d, a | d | small change on existing router; a needs the summary built first |
| d, g | d | less known |
| d, h | d | fits the bound |
| a, g * | a | less known and more value; g wins on feasibility only |
| a, h | a | fewer missing parts |
| g, h * | g | a day's work with a supported premise |

| Place | Proposal | Wins (of 14) |
| :- | :- | :- |
| 1 | P10 Reserved final answer | 14 |
| 2 | P09 Advice memory keyed to code state | 12 |
| 3 | P04 Workspace reconciliation on the heartbeat | 10 |
| 4 | P06 Navigated batch | 8 |
| 5 | P01 Blast-radius feed-forward | 6 |
| 6 | P08 Audited rolling summary | 4 |
| 7 | P07 Tool-server admission gate | 2 |
| 8 | P05 Recipe regression bisect | 0 |
