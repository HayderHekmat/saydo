# ADR 0001: Cache-Physics Prefix Pinning & Shared-Prefix Forking

## Status
Accepted

## Context
Multi-turn agent harnesses routinely place dynamic timestamps, remaining budgets, tool schemas for every available tool, and mutable system prompts at the start of every request. Under Gemini 4's implicit prefix caching (up to 95% input token discount once prefixes cross threshold), any single-byte mutation near the beginning of the prompt invalidates the KV cache for the entire conversation—and across parallel subagents.

## Decision
1. Partition every compiled prompt into four strict regions via `PrefixCompiler`:
   - `PrefixFrame` (immutable constitution, sorted skill digests, Stage-1 compact tool catalog) hashed into a deterministic `prefix_fingerprint`.
   - Append-only conversation turns + lazily hydrated Stage-2 tool schemas.
   - Append-only `SystemSteering` directives appended *after* turns when tiers escalate or policies shift.
   - `VolatileSuffix` (timestamp, active tier, budget remaining) placed strictly at the trailing edge.
2. Subagent pools spawned via `fork_workers` clone the parent `PrefixFrame` verbatim so all concurrent `Hydrogen` workers share an identical `prefix_fingerprint`.

## Consequences
- **Positive:** Adding turns, injecting escalation steering, or updating runtime telemetry never mutates `prefix_fingerprint`. Concurrent subagent workers can reuse the same warmed prefix cache.
- **Trade-off:** Callers must pass mid-run instructions as `SystemSteering` rather than editing system prompts in place.
