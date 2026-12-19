# Report: alien ideation for Valence harness features

Run of 2026-12-15, finished 2026-12-16. Frame and fixed decisions: `frame.md`. Full proposals: `proposals.md`. Reviews, search log and tournament: `critique.md`.

Scores are structured judgment by one agent, not measurement. Where the sources show no earlier version of an idea, this report says "not found in the sources examined"; that is not a claim of novelty. No web search was made.

## Result in short

- Catalogue: 55 atoms, 15 groups, 18 actors (Valence, 9 other products, 8 adjacent fields); 15 atoms (27 %) come from adjacent fields.
- 76 sets scored: 60 mechanical ("alien" pool), 8 LLM picks, 8 random.
- Ranked with beta 0.7. The guard was met exactly at its threshold, with no margin (details below).
- 12 proposals decoded and reviewed: 2 kept, 6 kept in a fixed form, 4 dropped.
- Tournament order of the eight: P10, P09, P04, P06, P01, P08, P07, P05.

## Beta and the guard

Rule fixed before scoring: beta 0.7 stands only if the mean coherence of the top 8 ranked sets is at least 1.0 above the mean coherence of the random arm.

| | Mean C | Mean A |
| :- | :- | :- |
| Pool (60 mechanical sets) | 3.62 | 4.13 |
| Random arm (8) | 3.31 | 4.06 |
| LLM arm (8) | 5.88 | 4.38 |
| Top 8 at beta 0.7 | 4.31 | 3.31 |
| Top 8 at beta 0.4 | 5.12 | 3.94 |

The difference at beta 0.7 is 4.3125 minus 3.3125, exactly 1.00. The rule is met, so beta 0.7 was used, but only just: two of the top three sets (C0021, C0057) have a coherence of 3.5, below the pool mean, and both were dropped in review. A reader who finds that margin too thin can use `ranked_beta0.4_sensitivity.json`. At beta 0.4 the sets C0042 (A023, A037, A055), C0059 (A008, A018, A052), C0037 (A002, A031, A047) and C0025 (A028, A033, A054) enter the top 12 and C0001, C0057, C0030 and C0008 leave it. Those four entering sets were not decoded.

## Ideas in tournament order

C is coherence (1 to 7, mean of two passes). U is unavailability, the negative of A, where A is the mean of the two highest actor scores. F is the fused score at beta 0.7 from pool z-scores.

### 1. P10 Reserved final answer (LLM arm, set L002)

- **Summary.** The cost of a worker's last, tool-less answer turn is set aside when the worker starts, and the tool loop may only spend the rest. A worker that runs out of budget therefore still delivers an answer instead of being stopped with nothing.
- **Atoms.** A005 accrual, A012 shared-prefix parallel workers, A020 final turn without tools.
- **Scores.** C 6, U -4.5, F 0.339.
- **Verdict.** Keep. Novelty risk: general idea medium, specific version low to medium; not found in the sources examined.
- **The one test.** Give a worker a ceiling its tool loop will exceed: it must return a final answer and stay at or under the ceiling, where today it halts with an error.
- **Tournament.** 14 wins of 14.

### 2. P09 Advice memory keyed to code state (LLM arm, set L001)

- **Summary.** Each advisor answer is stored with a hash of the question and of the files it cites, and is returned without a model call when both are unchanged. When a cited file changes, only the advice about that file is discarded.
- **Atoms.** A008 advisor pseudo-tool, A013 memoisation, A055 change detection.
- **Scores.** C 6, U -3.5, F 1.225.
- **Verdict.** Fix: key on question text and cited-file hashes, not on the conversation; bound the store and add it to the protected control files. Novelty risk: general idea high, specific version medium; not found in the sources examined.
- **The one test.** Ask the same question twice on unchanged files (the second costs no tokens), then change one cited file (the next call is paid again).
- **Tournament.** 12 wins.

### 3. P04 Workspace reconciliation on the heartbeat (pool, rank 4, set C0029)

- **Summary.** A scheduled job without any model call compares the file writes recorded in the ledger with what actually changed on disk. Changes that are on disk but not in the ledger are reported, and the rest becomes a short "changed since you last looked" list for the next task.
- **Atoms.** A003 double-entry bookkeeping, A038 zero-idle heartbeat, A055 change detection.
- **Scores.** C 5, U -3.5, F 0.946.
- **Verdict.** Keep. Needs path and content hash in the write event, and ignore rules for build output. Novelty risk: general idea high (file-integrity monitoring), specific version low to medium; not found in the sources examined.
- **The one test.** Change one file by hand and one through a shell command between two agent writes: the job must report exactly those two as unrecorded.
- **Tournament.** 10 wins.

### 4. P06 Navigated batch (pool, rank 6, set C0010)

- **Summary.** The model submits one list of tool calls; the host runs them in order and returns only the last result, so intermediate outputs never enter the context. Each step is still authorised and scrubbed on its own, and the batch stops at the first denial or error.
- **Atoms.** A018 script-batched tool calls, A029 secret surrogates with output scrubbing, A047 driver and navigator.
- **Scores.** C 4.5, U -3.5, F 0.807.
- **Verdict.** Fix: declarative list, no script language; per-step authorisation with final arguments; every step output scrubbed before it is passed on; step limit. Novelty risk: general idea high (Hermes does batching), specific version medium.
- **The one test.** Run the same four-call task as four turns and as one batch: compare input tokens, and check that a registered secret echoed in step one reaches neither step two, the ledger nor the model.
- **Tournament.** 8 wins.

### 5. P01 Blast-radius feed-forward (pool, rank 1, set C0001)

- **Summary.** After each file write the harness asks the code graph how much code depends on the changed functions. When that is a lot, it raises the model tier and switches review on straight away, instead of waiting for the errors.
- **Atoms.** A009 agent profiles with model presets, A037 feed-forward, A055 change detection.
- **Scores.** C 4.5, U -3, F 1.25.
- **Verdict.** Fix: the switch may only raise the tier floor and turn review on, never change permissions; steering text is built by the harness from the count alone. Novelty risk: general idea medium, specific version low to medium; not found in the sources examined. Its premise (dependents predict errors) is unsupported.
- **The one test.** Replay a fixed set of recorded edit tasks with and without the feature and compare failed cheap-tier turns and total cost.
- **Tournament.** 6 wins.

### 6. P08 Audited rolling summary (pool, rank 8, set C0030)

- **Summary.** When pruning is not enough, older turns are replaced by a summary with fixed sections, and the harness checks that summary against the ledger before the agent goes on. If the check fails, the person is asked to confirm or correct it.
- **Atoms.** A016 structured rolling summary, A031 ask before acting, A048 audit sampling.
- **Scores.** C 4, U -3.5, F 0.668.
- **Verdict.** Fix: check the files-touched section completely; sample only the decisions and show them to the person. Tight for two days because the summary itself does not exist yet. Novelty risk: general idea high, specific version low to medium.
- **The one test.** Insert a false "file touched" and a false "decision" into a summary: the file must be flagged and the person asked before the next write.
- **Tournament.** 4 wins.

### 7. P07 Tool-server admission gate (pool, rank 7, set C0056)

- **Summary.** A gate in front of the code-graph bridge refuses calls at once when the server has been slow or failing, and reopens only after a successful probe. A refusal counts as "unavailable", not as an error, so a broken server does not push the task to a more expensive tier.
- **Atoms.** A006 admission control, A036 hysteresis, A052 tool-server bridge.
- **Scores.** C 4.5, U -3.5, F 0.807.
- **Verdict.** Keep, low priority. This is the standard circuit-breaker pattern; novelty risk high. How often the server fails is not measured.
- **The one test.** With a server stub that hangs, a task must finish on the cheap tier using file reads, with no escalation caused by the stub.
- **Tournament.** 2 wins.

### 8. P05 Recipe regression bisect (pool, rank 5, set C0045)

- **Summary.** Repeatable tasks are saved as recipe files, and each run records fingerprints of the prompt, skills and memory in the ledger. When a recipe that worked starts failing, the harness shows which fingerprints changed and can search the changes by halving.
- **Atoms.** A001 hash-chained ledger, A025 recipes, A051 bisection over history.
- **Scores.** C 5, U -3.5, F 0.946.
- **Verdict.** Fix: recipes and fingerprint comparison first; halving only on request, read-only, on a temporary copy, with the cost shown. Over the two-day bound as first written. Novelty risk: general idea medium; specific version not found in the sources examined.
- **The one test.** Plant one breaking edit among several harmless ones in a skill file: the search must name it.
- **Tournament.** 0 wins.

## Dropped

| Proposal | Set, arm | Atoms | C | U | F | Reason |
| :- | :- | :- | :- | :- | :- | :- |
| P02 Caller checklist with a sticky switch | C0021, pool rank 2 | A027, A036, A054 | 3.5 | -3 | 0.972 | the two-mark switch has no job; the rest is covered by set C0050 |
| P03 Read ledger balanced against the call closure | C0057, pool rank 3 | A003, A017, A054 | 3.5 | -3 | 0.972 | bookkeeping costs more than the reading it saves; call graph is incomplete |
| P11 Admission rule for code memories | R001, random | A006, A024, A054 | 2.5 | -3.5 | 0.25 | unsupported premise; conflicts with the replace-or-merge rule |
| P12 Sampled cache audit of tool-server turns | R002, random | A011, A048, A052 | 3 | -4.5 | -0.497 | the full check is already free, so sampling has no job |

## Ranked, not decoded (bound)

| Rank | Set | Atoms | C | U | F |
| :- | :- | :- | :- | :- | :- |
| 9 | C0004 | A029 secret surrogates, A031 ask before acting, A049 undo timeline | 5 | -4 | 0.503 |
| 10 | C0014 | A001 ledger, A025 recipes, A044 agent card and invoke endpoint | 5 | -4 | 0.503 |
| 11 | C0050 | A027 checklist, A032 plan mode, A053 symbol search and architecture overview | 5 | -4 | 0.503 |
| 12 | C0008 | A028 path jail, A039 webhook-triggered routines, A049 undo timeline | 3 | -3.5 | 0.39 |

C0008 would need the safety screen first: a webhook is a new inbound surface.

## Comparison of arms

- **LLM arm.** Highest coherence (5.88) and slightly higher availability than the pool (4.38 against 4.13). Both decoded picks survived review and took the first two tournament places.
- **Pool (mechanical).** Lower coherence (3.62) but the lowest availability among its top sets (3.31). Of the top 8, six survived (two as they are, four fixed) and two were dropped as incoherent.
- **Random arm.** Coherence 3.31; both decoded sets were dropped.
- **Caution.** The agent that wrote the LLM picks also scored them and could recognise them, so the arm's coherence advantage is probably overstated. The mechanical pool supplied the ideas the picker did not think of (P04, P01, P06).

## Deviations from the skill defaults

Items 1 to 8 were fixed in `frame.md` before scoring; items 9 to 12 were found during the run.

1. 60 sets instead of 300, arms of 8 instead of about 10 (bound set by the requester).
2. One agent did all scoring, reviewing and tournament judging. The two coherence passes never differ by 2 or more, so they are not independent; reviewer and tournament judge are not fresh or blind.
3. Batch files showed atom id and short name, not full text (tool output above about 4 KB is cut); the judge had the texts in context.
4. Integer scores.
5. Availability was prefilled from the repertoires by a fixed rule and corrected by hand in five places (`judging/avail_overrides.json`). The team has an atom in 14 of 15 groups, so A takes few distinct values and mostly counts own-team atoms in a set.
6. The pool for z-scores is the 60 mechanical sets; arm sets were scored with the pool's mean and standard deviation (`arm_scores.json`).
7. The intruder check was done by the catalogue author.
8. No web search; prior work was searched only in the repository and the brief.
9. Found during the run: Valence already has agent profiles (`AgentProfile`), so atom A009 should be in the own-team repertoire. Not rescored. Add it before the next run.
10. Found during the run: the guard was met exactly at the threshold (see above).
11. Found during the run: the source under `crates/` changed while it was being read (`mcp_tool.rs` appeared, line numbers moved). Evidence statements describe the code as read on 2026-12-15 and 2026-12-16.
12. Found during the run: the ideation agent could not write this file itself; the coordinator saved the returned text unchanged.

## Files

- `frame.md`, `candidates.json` (76 sets with arm tags), `pool.json` (the 60 ranked from), `scores.json`, `ranked.json` (beta 0.7), `ranked_beta0.4_sensitivity.json`, `arm_scores.json`, `proposals.md`, `critique.md`, `report.md`.
- `judging/`: coherence scores with one-line reasons for both passes, the blind-id keys, the availability overrides, the LLM-arm picks.
- `../../catalogue.json`, `../../catalogue.md`.
