# Idea-atom catalogue

New features for Valence, a pure-Rust LLM agent harness (7 crates: core ledger/budget, sentinel security jail, Gemini adapter, tools, orchestrator, web UI with embedded vanilla HTML/JS, CLI). Goals: co-worker and advisor agents, lower token cost, embedded code-graph memory, a simpler UI. Hard constraints: one developer, at most two days, Rust or vanilla JS, no new heavy dependency, no hosted service, no unsafe code, must not weaken the security jail (path jail, exec allow-list, secret surrogates, write-protected control files).

55 atoms, 15 adjacent-field (27%), 15 groups, 18 actors.

| Id | Group | Origin | Name | Used by |
| :- | :- | :- | :- | :- |
| A001 | G01 | domain | Hash-chained event ledger | team, buzz |
| A002 | G01 | domain | Per-agent signing identity | team, buzz |
| A003 | G01 | adjacent | Double-entry bookkeeping | accounting |
| A004 | G02 | domain | Budget circuit breaker per actor | team |
| A005 | G02 | adjacent | Accrual (cost reserved at commitment) | accounting |
| A006 | G02 | adjacent | Admission control | opsresearch |
| A007 | G03 | domain | Model tiers with automatic escalation and de-escalation | team |
| A008 | G03 | domain | Advisor pseudo-tool | team, zerostack |
| A009 | G03 | domain | Agent profiles with model presets | agentzero, groupbots |
| A010 | G03 | adjacent | Triage | medicine |
| A011 | G04 | domain | Immutable cached prompt prefix with fingerprint | team, hermes |
| A012 | G04 | domain | Shared-prefix parallel workers | team |
| A013 | G04 | adjacent | Memoisation and incremental computation | compilers |
| A014 | G05 | domain | Clipping of tool output | team |
| A015 | G05 | domain | Prune-first context compaction | team, hermes |
| A016 | G05 | domain | Structured rolling summary | hermes |
| A017 | G05 | adjacent | Dead-code elimination | compilers |
| A018 | G06 | domain | Script-batched tool calls | hermes |
| A019 | G06 | domain | Two-stage tool catalogue with lazy schema loading | team |
| A020 | G06 | domain | Final turn without tools | team |
| A021 | G06 | domain | Read-only delegated sub-tasks returning summaries | agentzero, hermes, goose |
| A022 | G07 | domain | Skills as lazily loaded Markdown capsules | team, hermes |
| A023 | G07 | domain | Offline consolidation into quarantined drafts | team, hermes |
| A024 | G07 | domain | Bounded memory files with usage header | team, hermes |
| A025 | G07 | domain | Recipes (parameterised task files) | goose |
| A026 | G07 | domain | Whole team in one Markdown file | groupbots |
| A027 | G07 | adjacent | Checklist at fixed pause points | aviation, medicine |
| A028 | G08 | domain | Path jail, exec allow-list and protected control files | team |
| A029 | G08 | domain | Secret surrogates with output scrubbing | team |
| A030 | G08 | domain | Permission mode ladder | zerostack, goose |
| A031 | G09 | domain | Ask before acting, with human hand-off | zerostack, groupbots |
| A032 | G09 | domain | Plan mode | team |
| A033 | G09 | adjacent | Read-back | aviation |
| A034 | G10 | domain | Doom-loop guard | team, zerostack |
| A035 | G10 | adjacent | Watchdog timer | control |
| A036 | G10 | adjacent | Hysteresis | control |
| A037 | G10 | adjacent | Feed-forward | control |
| A038 | G11 | domain | Zero-idle scheduled heartbeat | team, groupbots |
| A039 | G11 | domain | Webhook-triggered routines | groupbots |
| A040 | G11 | domain | Input queue and side question | zerostack |
| A041 | G11 | adjacent | Sterile cockpit | aviation |
| A042 | G12 | domain | Group chat with @mentions | team, groupbots |
| A043 | G12 | domain | Branch as chat room | buzz |
| A044 | G12 | domain | Agent card and invoke endpoint | agoragentic |
| A045 | G13 | domain | Peer review of a finished answer | team, review |
| A046 | G13 | domain | Chained prompt modes with a mode-to-model map | zerostack |
| A047 | G13 | adjacent | Driver and navigator | review |
| A048 | G13 | adjacent | Audit sampling | accounting |
| A049 | G14 | domain | Undo timeline of agent state | agentzero, gitbutler, vcs |
| A050 | G14 | domain | Virtual branches | gitbutler |
| A051 | G14 | adjacent | Bisection over history | vcs |
| A052 | G15 | domain | Tool-server bridge with lazy tool discovery | team, goose, cbm |
| A053 | G15 | domain | Symbol search and architecture overview from a code graph | cbm |
| A054 | G15 | domain | Call-path tracing | cbm |
| A055 | G15 | domain | Change detection mapped to symbols | cbm |

## Groups (super-atoms)

- **G01** (A001, A002, A003): A record gains trust when each entry is bound to something that must agree with it (the previous entry's hash, a signer's key, an equal opposite entry), so that an error or forgery shows up as a mismatch without inspecting every entry.
- **G02** (A004, A005, A006): A shared resource is protected by checking a request against the remaining capacity before the request is accepted, counting commitments already made, instead of noticing exhaustion afterwards.
- **G03** (A007, A008, A009, A010): Scarce expensive reasoning is assigned by a cheap rule that decides which work needs it, so that routine work runs on cheap capacity and the expensive capacity is spent only where it changes the result.
- **G04** (A011, A012, A013): Computation already paid for is reused by keeping its input byte-identical and identifying it by a hash, so that repeated or parallel work pays only for what differs.
- **G05** (A014, A015, A016, A017): Material in a working context is removed according to whether a later step still needs it, cheapest removal first, so that the context stays within its limit without losing the state the task depends on.
- **G06** (A018, A019, A020, A021): Intermediate work is carried out away from the main reasoning context and only its outcome is brought back, so that the main context grows with results and not with the work that produced them.
- **G07** (A022, A023, A024, A025, A026, A027): Procedures, team structure and remembered facts are kept as small bounded plain-text files that people can read, review and share, loaded only when needed and gated before they gain authority.
- **G08** (A028, A029, A030): The limits of what an agent may read, run and know are enforced by the host outside the model, in terms of a few named rules, so that no text the model reads or writes can widen them.
- **G09** (A031, A032, A033): An intended action is stated in words and confirmed by a second party before it is carried out, so that a misunderstanding costs one exchange and not a wrong action.
- **G10** (A034, A035, A036, A037): A loop is kept healthy by an outside mechanism that watches simple signals (repeats, missed deadlines, threshold crossings, known disturbances) and corrects or stops the loop without relying on the loop's own judgment.
- **G11** (A038, A039, A040, A041): When an agent is started and when it may be interrupted are decided by explicit rules about triggers and safe points, so that idle time costs nothing and attention during critical work is not diverted.
- **G12** (A042, A043, A044): Agents and people reach each other through explicit addressing in a shared, structured place (a name in a room, a room per line of work, a published entry point), so that who hears what is visible and controllable.
- **G13** (A045, A046, A047, A048): Work is checked by a second, differently placed observer, at the end, continuously, per phase or on a sample, because the author of work is the worst placed to see its errors.
- **G14** (A049, A050, A051): Changes are stored as an ordered history of separable units, so that any earlier state can be restored, parallel change sets can be kept apart and a fault can be located by searching the history.
- **G15** (A052, A053, A054, A055): Source code is turned into a queryable graph reached through a generic tool bridge, so that questions about structure and impact are answered by graph lookups costing few tokens instead of by reading files.
