# Idea-atom catalogue

New features for Valence, a pure-Rust LLM agent harness (7 crates: core ledger/budget, sentinel security jail, Gemini adapter, tools, orchestrator, web UI with embedded vanilla HTML/JS, CLI). Goals: co-worker and advisor agents, lower token cost, embedded code-graph memory, a simpler UI. Hard constraints: one developer, at most two days, Rust or vanilla JS, no new heavy dependency, no hosted service, no unsafe code, must not weaken the security jail (path jail, exec allow-list, secret surrogates, write-protected control files). Extended 2026-12-19 for concurrent multi-task desktop control and lower latency: one prompt split into parallel activities, several agents on one Windows 11 desktop, per-agent isolation, lower end-to-end latency. Extra hard constraints: one physical cursor and one keyboard focus per desktop, no unsafe Rust, no administrator rights, the user can always stop. Extended 2026-12-21 for monetization (ways for Saydo, the renamed Valence, to earn recurring money): atoms A088-A137 are pricing, hosting, distribution and assurance mechanisms. For that run the constraints 'no hosted service' and 'at most two days' do not apply; see runs/2026-12-21-monetization/frame.md.

137 atoms, 46 adjacent-field (34%), 33 groups, 38 actors. A088-A137, G24-G33 and the last 11 actors were added on 2026-12-21 for monetization. A056-A087, G16-G23 and the last 9 actors were added on 2026-12-19; A009 joined the team repertoire then.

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
| A009 | G03 | domain | Agent profiles with model presets | team, agentzero, groupbots |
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
| A056 | G16 | adjacent | Input grab | wm |
| A057 | G16 | adjacent | Sector handoff | atc |
| A058 | G16 | domain | Process-wide input lease | team |
| A059 | G16 | adjacent | Focus-stealing prevention | wm, winplat |
| A060 | G17 | adjacent | Snapshot reads over versions (MVCC) | dbms |
| A061 | G17 | adjacent | Optimistic concurrency with validation at commit | dbms |
| A062 | G17 | domain | Element ids checked against the table the model saw | freefall |
| A063 | G18 | domain | Change-gated frame capture | freefall |
| A064 | G18 | adjacent | Damage regions | wm |
| A065 | G18 | domain | Cached desktop metadata | team |
| A066 | G17 | domain | Speculative screenshot during classification | team |
| A067 | G17 | adjacent | Client-side prediction with reconciliation | netcode |
| A068 | G17 | adjacent | Speculative execution with commit or squash | cpu |
| A069 | G22 | domain | Dry-run control | team |
| A070 | G19 | domain | Line-by-line streamed execution | freefall |
| A071 | G19 | domain | Six-clock latency breakdown | freefall |
| A072 | G16 | adjacent | Priority inheritance | ossched |
| A073 | G20 | adjacent | Time slicing with a quantum | ossched |
| A074 | G20 | adjacent | List scheduling over a dependency graph | compilers |
| A075 | G16 | adjacent | Two-phase locking | dbms |
| A076 | G16 | adjacent | Workcell zone interlocks | robotics |
| A077 | G21 | domain | Typed fast judgments | freefall |
| A078 | G21 | domain | Zero-token shortcut matching | team |
| A079 | G21 | domain | Intent and screenshot-need classifier | team |
| A080 | G22 | domain | Accessibility control patterns on background windows | winplat |
| A081 | G22 | domain | Capture of a covered window | winplat |
| A082 | G22 | domain | Job objects | winplat |
| A083 | G22 | domain | Separate desktop objects | winplat |
| A084 | G22 | domain | Warm helper process for platform calls | team |
| A085 | G23 | domain | Countdown confirmation of irreversible actions | freefall |
| A086 | G23 | domain | User input preempts the agent | freefall |
| A087 | G23 | adjacent | Speed and separation monitoring | robotics |
| A088 | G24 | domain | Idle-paused compute allowance | team, groupbots |
| A089 | G24 | domain | Stopped machine billed for storage only | flyio, orgo |
| A090 | G24 | domain | Scale to zero with wake on request | flyio |
| A091 | G24 | domain | Exhausted allowance queues work without overage | groupbots |
| A092 | G24 | adjacent | Prepaid balance | utilities |
| A093 | G24 | adjacent | Capacity charge plus usage charge | utilities |
| A094 | G25 | domain | Longer minimum term on smaller plans | netcup |
| A095 | G25 | domain | Prepaid term discount | groupbots, flyio, orgo, netcup |
| A096 | G25 | domain | Introductory price without minimum term | onecom |
| A097 | G25 | adjacent | Yield management | utilities |
| A098 | G25 | domain | Regional price multipliers | flyio |
| A099 | G26 | domain | Pooled resource plan | orgo |
| A100 | G26 | domain | Concurrency-capped plan | groupbots |
| A101 | G26 | domain | Seat price with a shared allowance that grows per seat | groupbots |
| A102 | G26 | domain | Shared rather than dedicated cores | netcup |
| A103 | G26 | adjacent | Risk pooling | insurance |
| A104 | G27 | domain | Model usage at the provider's price | team, groupbots |
| A105 | G27 | domain | Bring your own model account | team, groupbots |
| A106 | G27 | domain | Cost-plus on metered third-party services | groupbots |
| A107 | G27 | domain | Branded pass-through checkout | team, orgo |
| A108 | G27 | adjacent | Franchising | retail |
| A109 | G27 | adjacent | Certification mark for trained partners | retail |
| A110 | G28 | domain | Managed dedicated instance | team, groupbots, msp |
| A111 | G28 | domain | One machine per customer cloned from a prepared machine | team, orgo, msp |
| A112 | G28 | domain | Onboarding call bundled into the middle tiers | groupbots, msp |
| A113 | G28 | adjacent | Pay per hour of operation | outcome |
| A114 | G28 | adjacent | Retainer | msp |
| A115 | G29 | domain | Open-core split by buyer | team, opencore |
| A116 | G29 | domain | Commercial licence alongside the open one | opencore |
| A117 | G29 | domain | Paid support with a response-time commitment | groupbots, flyio, opencore |
| A118 | G29 | domain | Sponsor-first releases | opencore |
| A119 | G29 | domain | Free while your own computer is on | groupbots |
| A120 | G29 | domain | Self-hosted organisation licence priced per seat | groupbots |
| A121 | G30 | adjacent | Third-party timestamp attestation | accounting |
| A122 | G30 | adjacent | Independent audit opinion | accounting |
| A123 | G30 | adjacent | Escrow | accounting |
| A124 | G30 | adjacent | Service credit on measured failure | outcome |
| A125 | G30 | adjacent | Behaviour-priced premium | insurance |
| A126 | G31 | domain | Price per resolved outcome | outcome |
| A127 | G31 | adjacent | Contingency fee | outcome |
| A128 | G31 | adjacent | Shared-savings contract | outcome |
| A129 | G32 | domain | Cloud marketplace listing with a software fee | team, groupbots, cloudmkt |
| A130 | G32 | domain | Platform revenue share on third-party extensions | cloudmkt |
| A131 | G32 | domain | One-click deployment onto third-party hosts | groupbots, cloudmkt |
| A132 | G32 | domain | Referral credit | orgo, cloudmkt |
| A133 | G32 | domain | Licence-bearing and scarce resources as add-ons | orgo, onecom |
| A134 | G32 | adjacent | Razor and blades | retail |
| A135 | G33 | domain | Data location as a plan choice | groupbots, netcup, onecom |
| A136 | G33 | adjacent | Preconfigured appliance with a subscription | retail |
| A137 | G33 | domain | Rented physical devices from stock | orgo |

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
- **G16** (A056, A057, A058, A059, A072, A075, A076): Each shared input channel or space (the pointer, the keyboard focus, a zone, a record, an aircraft) has at most one owner at a time, taken and released or handed over through an explicit step and, for multi-step work, held until the work is done, with rules that keep an urgent waiter or the person from being starved, so no multi-step operation is split by another actor and actors with disjoint claims proceed at once.
- **G17** (A060, A061, A062, A066, A067, A068): Work that depends on a view of shared state, or on a guess not yet confirmed, is done provisionally and checked just before its effect lands (the version read, the element table seen, the guess made), then committed if the check holds and discarded or redone if not, so nobody blocks while thinking and nothing lasting is built on a stale view or a wrong guess.
- **G18** (A063, A064, A065): Observation cost is made to follow the amount of change instead of the size of what is observed, by measuring change cheaply first and sending, storing or describing only what is new.
- **G19** (A070, A071): End-to-end latency is cut by overlapping the stages of a step and by timing each stage separately, so the slowest stage is both visible and no longer forced to wait for the others to finish.
- **G20** (A073, A074): One execution resource is shared among competing tasks by explicit rules on order and duration, giving each task turns or issuing it as soon as its inputs are ready, so all tasks progress and the total time follows the longest dependency chain rather than the sum of all work.
- **G21** (A077, A078, A079): A program acts on or observes one window through the window system's own interfaces rather than through the shared pointer and screen, so the window need not be in front and the user's pointer and focus are left alone.
- **G22** (A069, A080, A081, A082, A083, A084): An agent's work is kept apart from the person's session and from other tasks by operating-system means rather than by the shared pointer and screen: it acts on and observes windows through the window system's own interfaces, runs in a rehearsal mode with no effect, or is enclosed in a process group, a separate desktop or a helper process, so it can be limited, checked and shut down as a unit without taking the person's pointer or focus.
- **G23** (A085, A086, A087): The human always outranks the machine on a shared space: risky machine actions wait in the open where the person can cancel them, and the person's presence or input slows or stops the machine at once.
- **G24** (A088, A089, A090, A091, A092, A093): What the customer pays follows the time a resource is actually active rather than the time it exists: a meter that pauses when idle, a parked state that costs almost nothing, a balance or allowance that bounds the total, so an always-available service can be sold cheaply to customers who use it seldom.
- **G25** (A094, A095, A096, A097, A098): One and the same capacity is sold at different prices according to what the buyer commits to (a term, an advance payment, a restriction, a location), so the seller recovers fixed costs from the customers who would otherwise leave soonest and fills capacity that would otherwise go unsold.
- **G26** (A099, A100, A101, A102, A103): Many independent demands are served from one common pool sized for their combined peak rather than for the sum of their individual peaks, because they rarely peak together; the price is tied to the pool, and the saving from sharing is split between seller and buyers.
- **G27** (A104, A105, A106, A107, A108, A109): A seller stands between a customer and a third party's product or brand and earns from the position rather than from making the thing: it passes the third party's cost through openly, adds a visible percentage, lends or borrows a name, and lets the other party carry the cost it cannot predict.
- **G28** (A110, A111, A112, A113, A114): The customer pays for a private thing kept working by the people who know it best: one instance per customer, set up and run by the vendor or its expert, priced by the month or by the working hour, so the vendor sells its operating knowledge and carries the reliability risk.
- **G29** (A115, A116, A117, A118, A119, A120): The same software exists in a free form and a paid form, and the line between them is drawn where the paying party's own need begins (an organisation's control and compliance, a legal term, a guaranteed answer, early access, running while the user is away), so the free form stays complete enough to spread.
- **G30** (A121, A122, A123, A124, A125): Trust is sold as a product: a party with nothing to gain from the outcome records, signs, holds or measures something for two others, or a seller binds itself to pay on a measured failure, so a claim can be relied on without trusting the party that makes it.
- **G31** (A126, A127, A128): The price is tied to a measured result instead of to effort or access: the provider is paid per outcome, on success only, or from the saving it produces, so the risk of wasted work moves to the provider and the definition of the measurement becomes the contract.
- **G32** (A129, A130, A131, A132, A133, A134): Revenue comes through somebody else's channel or from what attaches to the base product: a marketplace or host that already has the buyer's account, customers who bring customers, extensions and add-ons that sell on top of a cheap or free base.
- **G33** (A135, A136, A137): Where the computation physically sits is itself the product: a chosen country, a device in the customer's own building or a rented physical machine, sold to buyers for whom location, possession or a hardware licence decides whether they can buy at all.
