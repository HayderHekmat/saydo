# ADR 0004: Tri-Element Escalation Orchestrator & Budget Breaker

## Status
Accepted

## Context
Routing every turn to a frontier model (`gemini-4-neon`) wastes latency and cost on routine file reads or edits, while pinning a whole task to a fast model (`gemini-4-hydrogen`) fails on deadlocks, subtle bugs, or complex verification. Unbounded retries can also burn API budgets overnight.

## Decision
1. Implement `TriElementRouter` as a deterministic escalation/de-escalation state machine:
   - Start routine tasks on `Hydrogen` (`gemini-4-hydrogen`).
   - Escalate `Hydrogen -> Carbon` (`gemini-4-carbon`) when verification is required, schema hydration complexity triggers, or `consecutive_errors == 2`.
   - Escalate `Carbon -> Neon` (`gemini-4-neon`) on `consecutive_errors >= 3` or repeated identical tool-call cycle detection.
   - Automatically de-escalate back to `Hydrogen` after 2 consecutive clean tool successes.
2. Pair every task with Paperclip-style `GoalLineage` and enforce a hard `BudgetBreaker` (USD + total tokens) checked prior to every model call.

## Consequences
- **Positive:** Routine turns stay fast and cheap; hard blockers automatically receive frontier reasoning; runaway loops halt deterministically before exceeding budget.
- **Trade-off:** Escalation thresholds are explicit configuration heuristics that may be tuned per workload.
