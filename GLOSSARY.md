# Valence Domain Glossary

Canonical domain language for Valence. Terms defined here carry one strict meaning across all modules, documentation, and decisions.

---

### `Adapter Seam`
The boundary separating agent orchestration from external model providers. Any model backend that fulfills the seam's request-and-response contract is interchangeable without altering orchestration, security, or ledger logic.

### `Budget Breaker`
A hard expenditure circuit breaker enforcing maximum dollar and total-token ceilings both per individual worker and across an entire task tree. It trips before a model invocation can exceed its ceiling.

### `Capability Grant`
An explicit, least-privilege authorization allowing a specific action within bounded parameters—such as reading a jailed directory subtree, writing a jailed target, executing an allowlisted command prefix, reaching a named host, or substituting a named secret handle for an authorized tool and target.

### `Cell`
An isolated execution workspace governed by one policy boundary, one persistent memory store, one skill library, and one append-only event ledger.

### `Dream Cycle`
An offline consolidation pass over recorded episodic observations that deduplicates entries, promotes recurring patterns into durable long-term memory, and synthesizes candidate skill drafts into quarantine without burning model-turn tokens during active execution.

### `Element Tier`
One of the three ordered reasoning strata of Gemini 4:
- **Hydrogen**: Fast, high-throughput, 1M-context execution tier for routine turns and parallel worker fans.
- **Carbon**: Intermediate analytical tier for verification, complex schema hydration, and recovery from repeated errors.
- **Neon**: Deep frontier reasoning tier reserved for architectural planning, deadlock resolution, and high-stakes safety reviews.

### `Event Ledger`
An append-only, cryptographically hash-chained sequence of domain events recording every task start, model invocation, tier transition, capability decision, tool execution, steering update, subagent fork, budget halt, memory consolidation, and completion. It serves simultaneously as the durability log, tamper-evident audit trail, replay tape, and trajectory export source.

### `Goal Lineage`
The hierarchical chain connecting an individual task back through its parent task, parent goal, and overarching mission so every worker understands why its bounded action exists.

### `Heartbeat`
A zero-idle waking schedule that evaluates due periodic tasks against current time and remaining budget, invoking the orchestrator only when work is genuinely due and burning zero tokens while idle.

### `Prefix Fingerprint`
A deterministic cryptographic digest uniquely identifying a compiled static prompt prefix. Two requests or workers sharing the same fingerprint are guaranteed to share an identical leading token prefix.

### `Prefix Frame`
The immutable, canonically ordered leading region of every prompt—composed of constitutional instructions, loaded skill summaries, and the compact tool index—explicitly separated from conversation turns, steering directives, and volatile runtime telemetry.

### `Sentinel Policy`
The deny-by-default host authority governing a Cell. It mediates every filesystem, process, network, and credential boundary before execution and scrubs sensitive material from every returning observation.

### `Skill Capsule`
A self-contained, portable capability specification carrying metadata and procedural instructions. Newly auto-drafted capsules enter quarantine until explicitly reviewed and promoted.

### `Surrogate Handle`
An opaque placeholder token exposed to the model in place of a real credential. The host resolves it solely at an authorized execution boundary and never permits the underlying secret value to enter prompt context or observations.

### `System Steering`
An append-only mid-run policy or escalation directive inserted after the conversation history rather than mutating the leading instructions, preserving prefix cache alignment while shifting subsequent model behavior.
