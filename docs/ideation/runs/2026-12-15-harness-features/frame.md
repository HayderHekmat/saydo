# Frame: harness features, 2026-12-15

Method: skills `idea-atoms` and `alien-ideation` (adapted from arXiv 2603.01092). Run folder: `docs/ideation/runs/2026-12-15-harness-features/`. Catalogue: `docs/ideation/catalogue.json` and `catalogue.md`.

## Domain

New features for Valence, a pure-Rust LLM agent harness. Workspace of 7 crates: core (ledger, budget), sentinel (security jail), Gemini adapter, tools, orchestrator, web UI (embedded vanilla HTML/JS), CLI.

Goals: co-worker and advisor agents, lower token cost, embedded code-graph memory, a simpler UI.

## What an idea must be

One concrete harness feature.

Hard constraints (a reviewer rejects an idea that breaks any of them):

1. One developer can build it in at most two days.
2. Rust or vanilla JS only.
3. No new heavy dependency.
4. No hosted service.
5. No unsafe code.
6. It does not weaken the security jail. The jail has four elements, each checked separately in the critique:
	- path jail (file paths resolved and held inside the workspace),
	- exec allow-list (only allow-listed command prefixes run),
	- secret surrogates (the model sees placeholders, output is scrubbed),
	- write-protected control files (policy files cannot be written by the agent).

## Already built or being built (own-team repertoire, not new ideas)

Hash-chained event ledger; budget circuit breaker per actor; three model tiers with automatic escalation and de-escalation; immutable cached prompt prefix with fingerprint; shared-prefix parallel workers; skills as Markdown capsules with a quarantined drafts folder; bounded memory files; zero-idle cron heartbeat; secret surrogates; Advisor pseudo-tool (one compact call to the strongest tier, capped per task, own budget line); automatic advisor consult instead of escalating the whole loop; peer review of a finished answer by a second agent in one call (APPROVE/REVISE); plan mode; clipping of tool output; prune-first compaction; a final turn without tools; chat memory as bounded prior turns; an `mcp` tool reaching a code-graph server over stdio with lazy tool discovery; skill templates; agent avatars.

The repository documents lag this list (they do not mention the advisor, peer review or plan mode, and the roadmap lists MCP as future). The list above is the authority.

## Catalogue

55 atoms, 15 of them adjacent-field (27 %), 15 groups, 18 actors (Valence, 9 other products, 8 adjacent fields), 22 sources.

The 28 atoms of the earlier ideation section in `docs/ARCHITECTURE.md` are reused inside the own-team repertoire, merged as follows:

| Earlier atom | Catalogue atom |
| :- | :- |
| P1, M3 | A007 model tiers with escalation |
| P2, P3, S1, S2, M1 | A011 immutable cached prefix (append-only steering and cache-hit telemetry folded in) |
| P4, M5 | A019 two-stage tool catalogue |
| P5, M2 | A012 shared-prefix parallel workers in one process |
| P6 | A001 hash-chained ledger |
| P7 | A028 path jail and exec allow-list |
| S3 | A034 doom-loop guard |
| S4, M6 | A023 offline consolidation into quarantined drafts |
| S5 | A022 skill capsules |
| S6 | A004 budget breaker with goal lineage |
| S7, M7 | A038 zero-idle heartbeat |
| M4 | A029 secret surrogates |
| D1 to D7 | not atoms (pains, not mechanisms); each is kept as the "why" clause of the atom that answers it |

## Bounds and deviations from the skill defaults

| Skill default | This run | Why |
| :- | :- | :- |
| 300 candidate sets | 60 sets of k=3 (`--n 60 --seed 1`) | bound set by the requester: one sitting |
| LLM arm and random arm of about 10 | 8 and 8 | same |
| Random arm unspecified | 8 sets from the same sampler with `--seed 2`, first 8 not already in the pool | same generator as the pool, so the arm is a fair baseline |
| Pool for z-scores | the 60 mechanical sets only; arm sets get C, A and F computed with the pool's mean and standard deviation | arms must not shift the pool statistics or take ranked places |
| Parallel judge subagents, separate calls | one agent scores all sets in three passes (coherence order A, coherence order B, availability), each pass in a different shuffle with blind ids and arm labels hidden | single-agent run |
| Atoms shown to the judge as id plus full text | batch files list id plus short name; the judge wrote the catalogue in the same session and has every atom text in context | tool output above about 4 KB is cut here |
| Availability judged for every actor by hand | prefilled from the repertoires, then corrected by hand for the highest actors of each set. Prefill per actor: 1 + 2 x (atoms in repertoire) + 0.67 x (atoms not in repertoire but in a group where the actor has an atom), rounded, 1 to 7 | 76 sets x 18 actors; the rule uses only the listed repertoires, as the skill demands |
| Real-valued scores | integers | allowed by the requester |
| Intruder check by a fresh judge | done by the catalogue author. Two weak memberships noted and kept: A037 feed-forward in G10 and A041 sterile cockpit in G11 | single-agent run |
| Fresh reviewer per proposal, blind tournament judge | same agent; tournament uses shuffled neutral labels | single-agent run; blindness is nominal |
| Web prior-work search | none. Prior work is searched in the repository (docs and `crates/`) and in the actor descriptions of the brief only | requester's instruction |
| Atom rationale stored | rationale was considered per atom but only the rating is stored (schema has no field) | brevity |

## Decisions fixed before scoring

- Rank: `--beta 0.7 --top 12 --cap 2` on the 60 pool sets.
- Guard: beta 0.7 stands only if the mean C of the top 8 ranked sets is at least 1.0 point (on the 1 to 7 scale) above the mean C of the random arm. Otherwise rank again at beta 0.4 and use that result.
- Decode: ranked sets 1 to 8, plus L001 and L002 (LLM arm) and R001 and R002 (random arm), the first two by id in each arm, not the best two. Ranked sets 9 to 12 are listed in the report as "ranked, not decoded (bound)".
- The 8 LLM picks were written before the script output was looked at.
- No rescoring after ranking.
- Verdicts: keep, fix or drop. A "fix" proposal enters the tournament in its fixed form. A "drop" does not.
- Tournament: all pairs of kept and fixed proposals, each pair judged in both orders, rank by wins, ties by head-to-head.

## Recorded after the run (outcomes and further deviations)

- Guard outcome: mean C of the top 8 at beta 0.7 is 4.3125, mean C of the random arm is 3.3125, difference exactly 1.00. The rule is met with no margin, so beta 0.7 was used. Two of the top three sets (C0021, C0057) have C 3.5, below the pool mean of 3.62; both were dropped in review. The beta 0.4 ranking is kept as `ranked_beta0.4_sensitivity.json`; it would bring in C0042, C0059, C0037 and C0025 and remove C0001, C0057, C0030 and C0008.
- The two coherence passes never differ by 2 or more, so they are not independent judgments.
- Availability was corrected by hand in five places (`judging/avail_overrides.json`). The team has an atom in 14 of 15 groups, so A takes few distinct values and mostly counts own-team atoms in a set.
- The judge could recognise the LLM-arm sets while scoring them; that arm's coherence is probably overstated.
- Valence already has agent profiles (`AgentProfile` in `valence-ui/src/state.rs`), so atom A009 should be in the own-team repertoire. Found during the critique; not rescored, as fixed above. For set C0001 it would raise A from 3 to 3.5 and lower F from 1.25 to about 0.8, still inside the top 8. Add A009 to the team repertoire before the next run.
- The source under `crates/` changed while it was being read (`mcp_tool.rs` appeared, line numbers moved). Evidence statements describe the code as read on 2026-12-15 and 2026-12-16.
- `report.md` could not be written: the harness refuses report files written by a subagent. Its text was returned to the coordinator in the final message instead.
