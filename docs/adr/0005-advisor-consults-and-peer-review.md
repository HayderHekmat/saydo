# ADR 0005: Advisor consults, peer review and plan mode

## Status
Accepted

## Context
ADR 0004 moves a stuck task up to Neon and keeps it there until tools succeed again. Every turn on the stronger tier resends the whole conversation at the higher price, although the task usually needs one piece of judgment, not a stronger executor. People also asked for two kinds of team member: one that does the work and one that only gives an opinion.

## Decision
1. **Advisor consult.** The loop offers a pseudo-tool named `advisor`. A call makes one tool-less request to the advisor tier (Neon by default) with a compact summary of recent steps and the agent's question, and returns one short answer. Consults are capped per task (`max_advisor_calls`, default 2) and charged to the budget actor `<agent>/advisor`.
2. **Modes.** `off`: the tool is not offered. `on_demand`: the agent decides when to ask. `auto`: as on demand, and when the router would escalate to Neon the harness makes one consult and holds the loop at Carbon (`TriElementRouter::hold_at`). No consult is made when the budget is close to the reserved final answer or when the next turn is the last.
3. **Agent kinds.** An agent is a `coworker` or an `advisor`. An advisor runs under a read-only Sentinel Policy, in a one-to-one chat and as a worker in the team room.
4. **Peer review.** On request, a second agent (the first advisor on the team, otherwise any other agent) reviews the answer with one Carbon call and replies APPROVE or REVISE. REVISE triggers exactly one revision.
5. **Plan mode.** A turn can run under `SentinelPolicy::read_only()`. The reply is stored with `mode: "plan"`, and nothing changes until the operator approves.

6. **Team room.** Room agents get the earlier room messages as prior turns, each reply marked with its author, and identical for every agent so they share the cache. Plan first runs every addressed agent read-only; an approval that names nobody goes to the agents that planned. Second opinion is one review of the whole round by the first advisor: one call whatever the number of agents. A REVISE verdict is shown and nobody revises automatically, because the room has no single owner of the answer.

## Consequences
- **Positive:** Hard steps get strong-model judgment for the price of one small request. Review and planning are opt-in per message, so simple tasks cost what they did before.
- **Trade-off:** A consult sees a summary, not the full history, so it can miss context. The cap keeps a confused agent from consulting in a loop.
- **Limits:** Read-only mode still lets the memory tool record notes. Plan mode and peer review are not offered in the team room.
- **Interactions:** A turn that only asks the advisor does not count as a clean tool turn, so it cannot de-escalate the router or reset its error streak. Advice returned as a tool result is exempt from context compaction. An empty review counts as approval, so it cannot trigger a paid revision.
