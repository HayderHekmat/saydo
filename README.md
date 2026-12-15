# Valence

**A native Rust (`#![forbid(unsafe_code)]`) agent harness and Tri-Element Orchestrator engineered specifically for Gemini 4's API physics.**

Gemini 4 introduces frontier reasoning tiers (`gemini-4-hydrogen`, `gemini-4-carbon`, `gemini-4-neon`), the stateful Interactions API, 95%-discounted implicit prefix caching, and two-stage Tool Retrieval—yet existing agent harnesses are largely Python/Node loops built around static single-model assumptions.

**Valence** synthesizes the strongest architectural primitives from nine reference agent harnesses into one zero-bloat Rust workspace, adding five Alien-Space breakthroughs tailored to Gemini 4.

---

## Reference Synthesis Matrix

| Reference System | Core Strength Adopted by Valence | How Valence Evolves It |
| :--- | :--- | :--- |
| **Agent Zero** | Unified action-dispatch tools (`fs`, `shell`, `memory`, `skill`), OS-as-tool execution, recursive subagents | Two-stage tool catalog/schema hydration + Sentinel per-action capability enforcement |
| **Hermes Agent** | Open-standard `SKILL.md`, `MEMORY.md`/`USER.md`, offline Dreaming consolidation, ShareGPT trajectory export | Deterministic Rust `DreamCycle` promotes patterns and quarantines auto-drafted skills in `skills/drafts/` |
| **Block Buzz** | Cryptographically signed/hash-chained append-only event stream | Single SHA-256 hash-chained JSONL `EventLedger` uniting durability, tamper detection, replay, and ShareGPT export |
| **Block Goose** | Modular Rust crate architecture, provider-neutral adapter seam | Deep-module crate boundaries (`valence-core`, `valence-sentinel`, `valence-gemini`, `valence-tools`, `valence-orchestrator`, `valence-cli`) |
| **Rakazo & OpenMausBot** | Decoupled adapter contracts, isolated agent profiles, cron/webhook triggers | Zero-idle Rust `HeartbeatScheduler` + least-privilege Antigravity `sidecar.json` blueprint exporter |
| **Paperclip** | Mission → Goal → Task lineage, per-agent USD/token budgets, Heartbeat waking | `GoalLineage` + `BudgetBreaker` circuit breaker checked before every model turn |
| **Meta Muse** | Host-side Sentinel separating LLM runtime from raw credentials | Safe-Rust `Sentinel` with `{{SECRET:handle}}` surrogate handles, egress substitution, and bidirectional output scrubbing |
| **xAI GrokBot** | Multi-agent crew on a shared workspace with dynamic model routing | `TriElementRouter` (`Hydrogen → Carbon → Neon → Hydrogen`) + `fork_workers` sharing identical KV-cache prefix fingerprints |

---

## Crate Map

```text
valence/
├── Cargo.toml                     # Rust 2024 workspace (#![forbid(unsafe_code)])
├── GLOSSARY.md                    # Pure domain vocabulary
├── docs/
│   ├── ARCHITECTURE.md            # Alien-Space Ideation, Cache Physics, Threat Model
│   ├── ROADMAP.md                 # v0.1 → v1.0 phased evolution
│   └── adr/
│       ├── 0001-cache-physics-prefix-pinning.md
│       ├── 0002-sentinel-surrogate-secret-firewall.md
│       ├── 0003-hash-chained-event-ledger.md
│       └── 0004-tri-element-escalation-orchestrator.md
└── crates/
    ├── valence-core/              # ElementTier, GoalLineage, BudgetBreaker, EventLedger
    ├── valence-sentinel/          # CapabilityGrants, path jail, SecretVault, scrubber
    ├── valence-gemini/            # PrefixFrame, PrefixCompiler, Gemini4Adapter, MockScriptedAdapter
    ├── valence-tools/             # Two-stage ToolRegistry + fs, shell, memory, skill tools
    ├── valence-orchestrator/      # TriElementRouter, Orchestrator, fork_workers, HeartbeatScheduler
    ├── valence-ui/                # Embedded axum Web UI: Agent Chats, SVG Topology & Cache Viz
    └── valence-cli/               # `valence` binary (launches Web UI by default)
```

---

## Quickstart (UI-First)

```powershell
# Launch the interactive Valence Web UI (auto-initializes ./valence-cell and opens browser)
cargo run -p valence-cli

# Or bind a custom port / Cell directory without auto-opening browser
cargo run -p valence-cli -- ui --port 8787 --dir ./my-cell --no-open
```

From the browser UI you can create or switch Cells, set `GEMINI_API_KEY`, configure Sentinel `exec_allowlist` & write-only surrogate secrets, chat with named agents (`#crew` `@Name` parallel dispatch + 1-on-1 rooms), inspect the live SVG Orchestration Topology & Cache-Physics charts, run Dream cycles, promote quarantined `SKILL.md` drafts, verify/export the SHA-256 `EventLedger`, and generate Antigravity `sidecar.json` automation blueprints.

### CLI Power Commands

```powershell
# Run an auto-escalating task (uses GEMINI_API_KEY if set, or --simulate offline)
cargo run -p valence-cli -- run "Inspect workspace and summarize setup" --dir ./demo-cell --simulate

# Fork parallel Hydrogen workers sharing an identical pinned prefix fingerprint
cargo run -p valence-cli -- fork "Analyze module A" "Analyze module B" --dir ./demo-cell --simulate

# Verify tamper-evident ledger integrity and export ShareGPT trajectories
cargo run -p valence-cli -- ledger verify --dir ./demo-cell
cargo run -p valence-cli -- ledger export-sharegpt --dir ./demo-cell --out trajectory.jsonl

# Run offline Dreaming consolidation (promotes repeated facts, drafts quarantined skills)
cargo run -p valence-cli -- dream --dir ./demo-cell

# Export a least-privilege Antigravity scheduled sidecar blueprint (never auto-enabled)
cargo run -p valence-cli -- heartbeat --export-sidecar daily-valence-audit --tz Europe/Berlin --cron "0 9 * * *" --prompt "Audit Valence ledger and dream memory"
```

---

## Verification Suite

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
