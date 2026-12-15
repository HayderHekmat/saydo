# ADR 0002: Sentinel Host-Side Surrogate Secret Firewall

## Status
Accepted

## Context
Giving an autonomous agent raw API keys or database passwords in environment variables or prompt text creates an immediate prompt-injection exfiltration risk: a malicious repository file or web response can trick the agent into printing `$GEMINI_API_KEY` or sending it via `curl`.

## Decision
Adopt Meta Muse's host-side capability firewall pattern inside `valence-sentinel`:
1. `SecretVault` stores raw secret values purely in host memory (with redacted `Debug` output) keyed by opaque `SurrogateHandle`s (`{{SECRET:<handle>}}`).
2. Each secret carries explicit `allowed_tools` and `allowed_targets` rules.
3. `Sentinel` resolves `{{SECRET:<handle>}}` strictly at the moment an authorized tool invokes an authorized target, and `ToolRegistry::dispatch` unconditionally applies `Sentinel::scrub_observation` to scrub all registered raw secret values from outputs before returning observations to the model or writing to the ledger.
4. All filesystem paths pass through canonical path-traversal jailing before any read, write, or listing occurs.

## Consequences
- **Positive:** Secrets never enter LLM prompts, model responses, or `EventLedger` records; even accidental `echo` of a resolved secret is scrubbed to `[REDACTED:<handle>]`.
- **Trade-off:** Tools and scripts that need credentials must reference `{{SECRET:<handle>}}` rather than reading host environment variables directly.
