# ADR 0003: Unified SHA-256 Hash-Chained Event Ledger

## Status
Accepted

## Context
Existing agent platforms split execution state across separate checkpoints, observability logs, security audit tables, and RL fine-tuning exporters—causing drift and operational bloat.

## Decision
Implement a single append-only `EventLedger` in `valence-core` backed by JSONL:
1. Every entry stores `seq`, `timestamp`, `prev_hash`, `hash` (SHA-256 over canonical fields), `actor`, `parent_seq`, `kind`, and `payload`.
2. `verify_chain()` recomputes every hash from genesis (`GENESIS`) forward and rejects any tampered, reordered, or truncated record.
3. `export_sharegpt()` projects the verified ledger directly into Hermes/ShareGPT-compatible conversation trajectories for evaluation or fine-tuning.

## Consequences
- **Positive:** One zero-dependency source of truth covers crash recovery, multi-agent causal provenance, tamper detection, offline replay, and trajectory export.
- **Trade-off:** Very long-lived cells should archive or compact rotated ledger segments in future versions while preserving genesis anchors.
