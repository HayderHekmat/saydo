# Changelog

All notable changes to Saydo are listed here. Versions follow [Semantic Versioning](https://semver.org); before 1.0, a minor version may change behaviour.

Each release on GitHub attaches prebuilt binaries for **Windows x64** (`saydo.exe` and `saydo-<tag>-windows-x64.zip`), **Windows ARM64** (`saydo-<tag>-windows-arm64.zip`), **Linux x64** (`saydo-<tag>-linux-x64.tar.gz`), and **macOS ARM64** (`saydo-<tag>-macos-arm64.tar.gz`), each with `LICENSE` and `NOTICE.md`, plus a combined `SHA256SUMS.txt`. The [Release workflow](.github/workflows/release.yml) builds them when a `v*` tag is pushed, and takes the release notes from the matching section below.

## How to make a release

1. Add a section `## [x.y.z] - YYYY-MM-DD` at the top of this file, and set `version` in `[workspace.package]` of `Cargo.toml` to the same number.
2. Merge that change to `main`.
3. Tag the merge commit and push the tag:

   ```powershell
   git tag -a vX.Y.Z -m "Saydo vX.Y.Z"
   git push origin vX.Y.Z
   ```

4. Wait for the Release workflow to finish. It creates the GitHub release with the files above, and fails if this file has no section for that version.

## Unreleased

## [0.18.5] - 2027-01-02

### Security

- **AWS & prefix key detection after JSON-escaped newlines** (`crates/saydo-sentinel/src/vault.rs`, `crates/saydo-ui/src/proxy_guard.rs`): treated JSON-escaped `\n`/`\r`/`\t` sequences (odd backslash count) as token boundaries in `has_aws_access_key`, `has_token_with_prefix`, and `redact_builtin_secrets`, and decoded JSON string values in `scan_outbound_payload` so keys at the start of a `.env` line or using Unicode escapes (`\u0041KIA...`) are blocked with `403`.
- **Exec wrapper unwrapping in destructive-command and taint-sink checks** (`crates/saydo-sentinel/src/policy.rs`, `crates/saydo-sentinel/src/taint.rs`): added shared `effective_program` helper to unwrap leading `VAR=value` assignments and wrappers (`env`, `command`, `exec`, `builtin`, `nice`, `ionice`, `nohup`, `time`, `timeout`, `stdbuf`, `setsid`, `sudo`, `doas`, `xargs`, `busybox`, including full paths and flags) plus versioned interpreter basenames (e.g. `python3.12`) in both `destructive_marker` and `shell_reaches_network` / `is_git_push`.
- **Stricter shell metacharacter and Unicode separator rejection** (`crates/saydo-sentinel/src/policy.rs`): rejected `(`, `)`, ASCII control characters other than tab, Unicode whitespace/control separators (`\x0b`, `\x0c`, `U+0085`, `U+2028`, `U+2029`), and non-ASCII characters outside single quotes inside `contains_shell_metacharacters` while keeping the single-pass ASCII byte fast path provable for Kani; updated `split_shell_segments` to split on those separators as well.
- **Shell read taint tracking (pre- and post-exec)** (`crates/saydo-sentinel/src/taint.rs`, `crates/saydo-sentinel/src/execution_gate.rs`): ran `classify_search_output_taint` on `shell` stdout so hits like `grep -rn ignore .` returning `downloads/mail.eml:1:...` taint the cell `Untrusted`, and added `classify_shell_pre_exec_taint` before execution to taint reads of `config.sources` or outside-workspace paths via `cat`/`head`/`tail`/`grep`/`rg`/`find -exec`/`awk`/`sed`/interpreters.

### Added

- **OpenAI Responses API (`/v1/responses`, `/responses`) proxy routes** (`crates/saydo-ui/src/proxy.rs`): routed `/v1/responses` and `/responses` through the loopback proxy with outbound DLP scanning, budget tracking, and inbound tool-call guard for Codex CLI (`wire_api = "responses"`, `supports_websockets = false`).

### Fixed

- **Accurate proxy DLP block messages** (`crates/saydo-sentinel/src/vault.rs`, `crates/saydo-ui/src/proxy_guard.rs`): added `SecretVault::contains_registered_secret` so built-in credential patterns, generic prefixes, and high-entropy tokens are no longer mislabeled as `"registered SecretVault value detected"`.
- **Upstream-specific `saydo proxy` startup banner** (`crates/saydo-cli/src/main.rs`): printed only the relevant env var / config snippet for the configured `--upstream` (including the `CLAUDE_CODE_MAX_RETRIES=0` tip for Anthropic and `~/.codex/config.toml` settings for OpenAI).
- **Relative `--dir` on OpenCode ACP route** (`crates/saydo-cli/src/main.rs`, `crates/saydo-gemini/src/byoa.rs`): canonicalized `--dir` once at CLI entry (`cmd_run`/`cmd_fork`, failing clearly if missing or not a directory) and normalized `working_dir` in `generate_acp_turn` so ACP `session/new` always receives an absolute `cwd` when `--dir` is `.` or `./sub`.

## [0.18.4] - 2027-01-02

### Security

- **Upgrade `zbus` to `6.12.0` (`RUSTSEC-2026-0752`)** (`Cargo.lock`): bumped `zbus` and `zbus_macros` `6.11.0` → `6.12.0` and `zbus_utils` `6.2.1` → `6.3.0` to resolve the D-Bus service deadlock advisory published `2026-12-31` and restore clean `cargo audit` and `cargo deny` checks.

### Fixed

- **Kani timeout in `contains_shell_metacharacters`** (`crates/saydo-sentinel/src/policy.rs`): replaced 10 sequential `str::contains` scans with a single-pass ASCII byte scan (semantically identical for UTF-8) so `prove_command_prefix_no_partial_token_bypass` completes well inside the 90s timeout (`5/5` formal proofs verified).

### Changed

- **Updated README benchmark & security tables** (`README.md`): refreshed `v0.18.3` proxy latency and UTP v0.2 benchmark figures and default-branch security check results (including `5/5` Kani proofs verified).

## [0.18.3] - 2026-12-31

### Security

- **Shell allowlist & destructive-command bypass** (`crates/saydo-sentinel/src/policy.rs`): rejected `\n`, `\r`, `\0`, and single `&` as shell metacharacters in `authorize_exec` and `command_has_prefix`, and split commands on all shell separators inside `destructive_marker` so every segment is checked.
- **Proxy DLP non-UTF-8 & compressed body bypass** (`crates/saydo-ui/src/proxy_guard.rs`, `crates/saydo-ui/src/proxy.rs`): scanned outbound payloads and SSE streams using `String::from_utf8_lossy` instead of failing open on invalid UTF-8, bounded-decompressed gzip outbound payloads before scanning, and blocked uninspectable `Content-Encoding` bodies in `Block` mode.
- **Taint `allow_hosts`, sinks & `fs.search` coverage** (`crates/saydo-sentinel/src/taint.rs`, `crates/saydo-sentinel/src/execution_gate.rs`):
  - Extracted every URL host in text order so multi-URL commands are allow-listed only when at least one host is present and every host matches `allow_hosts`.
  - Added the `computer_egress` sink (`open_url`, `type_text`, `sequence`, `hotkey`) and detected network calls from `python3`/`node`/`ruby`/`perl`/`php`/`gh`/`aws`.
  - Inspected `fs.search` / search tool output paths against `config.sources` and workspace boundaries so matches inside `downloads/` or outside the cell set `TaintLabel::Untrusted`.
- **Approved HTML plugin isolation & symlink containment** (`crates/saydo-ui/src/server.rs`, `crates/saydo-ui/src/roam.rs`, `crates/saydo-ui/assets/index.html`, `crates/saydo-ui/assets/app.js`):
  - Removed `allow-same-origin` from plugin iframes, switched plugin CSP to opaque `sandbox` with `connect-src 'none'`, rejected `Origin: null` on `/api/*`, and added a narrow read-only `postMessage` bridge (`ledger`, `viz`, `board`).
  - Canonicalized `read_approved_plugin_file` paths and refused symlinks/junctions escaping the plugin directory.
- **Proxy tool-call guard for OpenAI Responses API & Gemini streaming** (`crates/saydo-ui/src/proxy_guard.rs`): inspected and rewrote blocked `function_call` items in `/v1/responses` JSON/SSE and `functionCall` parts in Gemini `streamGenerateContent` SSE.
- **Ledger integrity & cross-process locking** (`crates/saydo-core/src/ledger.rs`): added cross-process advisory file locking (`File::lock`), verified entry SHA-256 hashes alongside `prev_hash` in `catch_up`, and wrote checkpoints atomically via temp file + `sync_all` + rename.
- **Broadened ledger secret redaction** (`crates/saydo-sentinel/src/vault.rs`, `crates/saydo-sentinel/src/guard.rs`, `crates/saydo-orchestrator/src/engine.rs`): redacted `.env` and secret-named env var values (`*KEY*|*TOKEN*|*SECRET*|*PASSWORD*`), generic `sk-`/`pk-`/`gh*`/`xox*` tokens (≥20 chars), and high-entropy tokens (≥32 chars, preserving UUIDs and 64-hex SHA-256 hashes) across every ledger field on both OpenCode/BYOA and provider routes.

### Fixed

- **Proxy SSE token & USD budget enforcement** (`crates/saydo-ui/src/proxy.rs`): parsed streaming usage from OpenAI (`include_usage`), Anthropic (`message_start` + `message_delta`), and Gemini (`usageMetadata`) SSE responses and computed model-priced USD cost (including cache-read and cache-write rates) instead of recording `$0`.
- **OpenAI reasoning token double-billing** (`crates/saydo-core/src/domain.rs`, `crates/saydo-gemini/src/openai.rs`): kept `thinking_tokens` as an informational breakdown so `completion_tokens` is billed once.
- **Non-sandboxed shell output memory cap** (`crates/saydo-tools/src/shell_tool.rs`): capped stdout/stderr capture to 1 MiB head+tail per stream with truncation markers while continuing to drain child pipes until EOF.
- **NaN/negative budget cost hardening** (`crates/saydo-core/src/budget.rs`): rejected non-finite and negative costs in `BudgetBreaker::record_cost` and failed closed in `check_can_proceed`.
- **OpenCode 2.3 `--model` pinning & ACP model reporting** (`crates/saydo-gemini/src/byoa.rs`): pinned models at spawn time via `OPENCODE_CONFIG_CONTENT`, supported `session/set_config_option` + `configOptions`, fell back to the spawn-time pin on `-32601`, and recorded the actual ACP-reported model (or `"unknown"` instead of `opencode-default`).
- **Fresh workspace taint initialization** (`crates/saydo-core/src/ledger.rs`, `crates/saydo-sentinel/src/taint.rs`, `crates/saydo-sentinel/src/execution_gate.rs`, `crates/saydo-orchestrator/src/engine.rs`, `crates/saydo-ui`, `crates/saydo-cli`): initialized a clean `.saydo/taint.json` with a `taint_initialized` ledger entry on brand-new folders while keeping deletion after init fail-closed.

## [0.18.2] - 2026-12-31

### Added

- **Supply-chain & enterprise trust signals**:
  - Added OpenSSF Scorecard workflow (`.github/workflows/scorecard.yml`, uploading SARIF to code scanning and publishing badge results) and enabled both the Scorecard and OpenSSF Best Practices passing (`19095`) badges in `README.md`.
  - Added `cargo-deny` policy (`deny.toml` covering advisories, permissive license allow-list, duplicate-crate warnings, and crates.io-only sources) and a `cargo deny check` CI job in `.github/workflows/security.yml`.
  - Added `cargo-auditable` release builds, CycloneDX 1.5 JSON SBOM generation (`saydo-<tag>-sbom.cdx.json`, included in `SHA256SUMS.txt`), and SLSA build provenance attestations (`actions/attest-build-provenance`) in `.github/workflows/release.yml`, with `gh attestation verify` instructions in `README.md`.
  - Added [`IT-SECURITY-SHEET.md`](IT-SECURITY-SHEET.md) for IT and Datenschutz reviewers, linked from `README.md` and `SECURITY.md`.
  - Documented the offline reproducible proxy safety benchmark command (`cargo test -p saydo-ui --test proxy_benchmark -- --nocapture`) in `README.md`.
- **Durable per-cell taint tracking** (`saydo-core`, `saydo-sentinel`, `saydo-orchestrator`, `saydo-tools`, `saydo-ui`, `saydo-cli`): added persistent per-cell taint state and ledger events wired into Orchestrator, MCP server, loopback proxy guard, UI API/badge, and `saydo taint` CLI, plus behavior tests and documentation.

### Changed

- **Workflow & policy hardening**: added top-level `permissions: contents: read` and `persist-credentials: false` to `.github/workflows/codeql.yml`, aligned pinned `github/codeql-action` SHAs, updated `.github/dependabot.yml` to weekly `cargo` and `github-actions` schedules, and documented vulnerability response timelines and test/lint procedures in `SECURITY.md` and `CONTRIBUTING.md`.
- **Leaner defaults & prompt/session optimizations**:
  - Pooled warm ACP child processes across turns with periodic idle reaping (`crates/saydo-gemini/src/byoa.rs`) and parsed reported ACP `usage` fields into `TokenUsage`.
  - Omitted unused UI/crew tool schemas (`agents`, `teams`, `plugins`, `board`, `a2ui`) on tasks that do not mention them (`crates/saydo-orchestrator/src/engine.rs`), keeping core tools declared and prompt caching stable.
  - Defaulted `CellConfig` to `context_profile: "lean@1"` and `advisor: "off"`, composed `DEFAULT_CONSTITUTION` sections conditionally for active tools, and cached `SkillTool::discover()` directory walks by `(mtime, size, count)` stamp (`crates/saydo-ui/src/state.rs`).
  - Deduplicated built-in secret pattern detectors between `saydo-sentinel` (`vault.rs`) and `saydo-ui` (`proxy_guard.rs`).

### Fixed

- **OpenCode ACP model pinning & reporting** (`crates/saydo-gemini/src/byoa.rs`): propagated `session/set_model` errors instead of ignoring them and recorded the model ID returned by the ACP server.
- **Premature `completed` status on plan-only replies** (`crates/saydo-orchestrator/src/engine.rs`, `crates/saydo-cli/src/main.rs`): added `TaskStatus::Incomplete`, nudged once on short plan-only replies with no tool calls, and exited non-zero from `saydo run` when `status != Completed`.
- **Secret redaction in ledger and provider path** (`crates/saydo-sentinel/src/vault.rs`, `crates/saydo-orchestrator/src/engine.rs`): redacted built-in secret patterns (`sk-proj-*`, `sk-ant-api*`, `ghp_*`, `AKIA*`, PEM keys) inside `SecretVault::scrub` and scrubbed `ledger.append` payloads (including `TaskStarted.lineage`).
- **UTP token quota forwarding** (`crates/saydo-ui/src/utp_bridge.rs`, `crates/saydo-gemini`): wired `utp_token_pool` through a `task_local!` scope into `max_tokens` / `max_output_tokens` / `maxOutputTokens`.
- **Voice barge-in & interrupt handling** (`crates/saydo-ui/assets/app.js`): exempted interrupt commands from echo filtering, shortened the post-speech echo window from 15s to 3s, detected interrupts on interim speech results, supported short multi-word interrupt phrases, and interrupted active turns on new spoken commands.
- **Release SBOM, Dockerfile pin & `utp-workspace` SQLite upgrade** (`.github/workflows/release.yml`, `sbx-kit/computer/Dockerfile`, `utp-workspace/Cargo.toml`): removed conflicting `--override-filename` flag from `cargo cyclonedx --describe binaries` (reading `crates/saydo-cli/saydo_bin.cdx.json`), pinned `debian:bookworm-slim` by `@sha256` digest, and upgraded `rusqlite` `0.32` → `0.44` (`libsqlite3-sys` `0.41.0`) to resolve `RUSTSEC-2026-0459` (CVE-2026-119375).

## [0.18.1] - 2026-12-30

### Fixed

- **OpenAI-compatible local backend handling** (`crates/saydo-gemini/src/openai.rs`):
  - Preserved structured JSON `function.arguments` objects returned directly by Ollama / llama.cpp instead of silently falling back to `{}` (both non-streaming and SSE paths).
  - Enabled plain reasoning replay (`reasoning_content` / `reasoning`, preserving the original wire key) for `Ollama`, `LlamaCpp`, `LmStudio`, `NvidiaNim`, and `Compatible` alongside `DeepSeek`, skipping it when structured `reasoning_details` or `thinking_blocks` are present, and ignoring whitespace-only `reasoning_content` so it does not shadow `reasoning`.
  - Synthesized collision-free `vcall_<hex>` IDs when `tool_calls[].id` is missing or blank so parallel calls and reasoning replay match cleanly.
  - Prevented unindexed SSE `tool_calls` with complete JSON string or object arguments from collapsing into slot `0`, while still concatenating fragmented JSON deltas.
  - Parsed array-shaped `content` parts instead of silently dropping them, surfaced HTTP `200` JSON `error` bodies as `ApiStatus`, and included reasoning bytes in fallback output token estimates when `usage` is omitted.
  - Drained the full HTTP request body in the Windows-flaky `locality_controls_pricing_prefix_and_fallback_estimate_skips_base64` mock TCP test server before replying.

## [0.18.0] - 2026-12-29

### Added

- **A2UI v1.0 declarative surfaces & plugins** (`crates/saydo-ui`): added A2UI v1.0 live surface streaming (`LiveUpdate::A2ui`), declarative plugin support, and optional TUI viewer, cleanly merged alongside `v0.17.0`'s isolated container computer cards and state refresh events.
- **Redesigned README** (`README.md`): modernized into a concise, scannable layout with OS-collapsible install blocks, visual screenshot grids, verified 30-backend table, UTP protocol architecture summary, and preserved CI marker blocks.
- **Paper & Carbon dual-theme static site & SEO expansion** (`docs/site/`, `docs/assets/`, `docs/img/utp-architecture.jpg`): rebuilt the public site with a persistent light/dark theme toggle, self-hosted variable fonts (zero cookies/trackers/CDNs), interactive 6-tab product showcase, Clay avatars, and six new pages (`features.html`, `teams.html`, `security.html`, `benchmarks.html`, `utp.html`, `models.html`, `compare.html`, `404.html`), plus `robots.txt`, `sitemap.xml`, `llms.txt`, `site.webmanifest`, and JSON-LD structured data.

## [0.17.0] - 2026-12-29

### Added

- **Inbound email relay & hardened webhooks** (`crates/saydo-ui`, `crates/saydo-core`): added inbound email relay configuration and hardened inbound webhooks with Standard Webhooks verification, replay deduplication, filters, and oversized payload spill.
- **Isolated container computer backend** (`crates/saydo-tools`, `crates/saydo-ui`): added multi-agent inline Computer card with Chromium, xterm, and `pcmanfm` file manager, per-agent own-computer lifecycle actions (`start`/`stop`/`status`/`show`), persistent workspace volume with jailed file API, optional workspace mount (`none`/`ro`/`rw`), embedded scaled noVNC viewer, fail-closed URL/token checks, unattended guard, and Kiri/Docker Desktop discovery on Windows.
- **Backup model failover & routine wake gates** (`crates/saydo-orchestrator`, `crates/saydo-ui`): added ordered `backup_models` with account vs turn failover and recovery notices, plus routine `check_script` wake gates, `ends_at` auto-pause, and model pinning.
- **Next-prompt suggestions, typed workflows & memory archiving** (`crates/saydo-orchestrator`, `crates/saydo-ui`): added ghost-text next-prompt suggestion SSE with secret scrubbing and script checks, typed workflow output schemas with `format_version` guard, interpolation, and secret-checked export, and LRU memory soft-archiving with auto-restore and event-driven background review.
- **Zero-token fast paths** (`crates/saydo-orchestrator`, `crates/saydo-ui`): added zero-token fast paths for browser, terminal, folder, workspace info, and own-computer lifecycle commands.
- **Docs & screenshots** (`README.md`, `DESIGN.md`, `docs/img/`): refreshed README, design system notes, and UI screenshots/GIFs.

### Fixed

- **Dark-shell status tokens & light-mode code blocks** (`crates/saydo-ui/assets/app.css`): re-scoped `--elevated`, `--ok`, `--warn`, `--warn-tint`, `--on-warn-tint`, `--danger`, `--danger-tint`, and `--on-danger-tint` on `.sidebar`, `.topbar`, and `.power-screen` (raising `.computer-pill.is-control` contrast to ~7.2:1 in Light Mode) and switched `.msg-body pre` / `.code-block-wrap` / `.code-block-head` to theme tokens while keeping `#0c0c0e` strictly in dark mode.
- **Consent-card failure recovery** (`crates/saydo-ui/assets/app.js`, `crates/saydo-ui/assets/app.css`): guarded `[data-consent-answer]` against double-clicks, added `aria-busy` pending labels, re-enabled both buttons on failure, and rendered an inline `role="alert"` error message with retry guidance.
- **Voice draft-only default & visible receipt revert** (`crates/saydo-ui/assets/index.html`, `crates/saydo-ui/assets/app.js`, `crates/saydo-ui/assets/app.css`): unchecked `#opt-voice-auto` by default (draft-only until confirmed), surfaced a 12 px `Revert` / `Delete created file` / `Review & revert` action directly on the receipt header row, and wired `Review & revert` to open the receipt and focus the first revert control.
- **Live chat avatar refresh** (`crates/saydo-ui/assets/app.js`): reload the active chat and pending card in `saveAgent()` after `refreshState()` so edited agent avatars update immediately without a page reload, preserving scroll position and open receipts.
- **Fast-path routing & viewer polish** (`crates/saydo-tools`, `crates/saydo-ui`): auto-enabled computer tool on container start, routed fast-path desktop actions to the isolated container, and normalized URLs and noVNC scaling.

## [0.16.2] - 2026-12-29

### Fixed

- **Live UI refresh across open tabs** (`crates/saydo-ui`): broadcast `LiveUpdate::State { models }` from config, model, provider, sign-in, agent, team, library apply, and agent/team tool mutations via `LiveTurns::state_updated` / `models_updated` so open tabs refresh roster, model menus, provider settings, and open agent/team dialogs without a manual reload.
- **Studio light theme & active work motion** (`crates/saydo-ui/assets/app.css`): refine Studio light-mode surface, border, and hover contrast across sidebar controls and extend active-work avatar motion to `.activity-row.is-busy` and `.avatar.is-working`.
- **Config model-refresh parity** (`crates/saydo-ui/src/server.rs`, `crates/saydo-ui/assets/app.js`): unify `config_changes_models` / `configChangesModels` null and whitespace-trimmed `api_key` handling and share `reloadModelsAndViews()` across `saveConfig` and `scheduleStateRefresh`.

### Tests

- Added unit tests covering `LiveTurns::state_updated` / `models_updated`, `config_changes_models`, server state/model endpoint broadcasts, `AgentsTool` / `TeamsTool` mutations, and `post_library_apply` for agent and team templates.

## [0.16.1] - 2026-12-28

### Added

- **ACP coding-agent presets** (`crates/saydo-core`, `crates/saydo-gemini`, `crates/saydo-cli`, `crates/saydo-ui`): added seven Agent Client Protocol (ACP) coding-agent presets (`pi`, `claude-agent`, `cline`, `bob`, `kilo-cli`, `cursor`, `opencode-cli`) with a one-shot stdio JSON-RPC 2.0 turn runner (`initialize`, `session/new`, optional `session/set_model`, `session/prompt`), streaming `agent_message_chunk` output, and automatic rejection or cancellation of permission requests.
- **ACP docs & glossary** (`README.md`, `GLOSSARY.md`): documented the new ACP presets, transport flow, and known limits.

### Fixed

- **ACP stderr shutdown & buffering** (`crates/saydo-gemini/src/byoa.rs`): kill the child process and bound stderr draining (1 s timeout + abort) with a 4 KiB tail cap so turns cannot hang when stderr stays open, and simplify ACP RPC helpers into `AcpClient`.
- **Provider test HTTP 402 error reporting** (`crates/saydo-gemini/src/catalog.rs`): handle HTTP 402 explicitly in `ProviderCatalog::test_endpoint`, name the tested model, and surface bounded provider error messages from non-2xx chat probe responses.

## [0.16.0] - 2026-12-28

### Added

- **UTP v0.2 workspace & bridge** (`utp-workspace`, `crates/saydo-ui`): added `utp-core`, `utp-proxy` (with SQLite ledger, LLM client, and UI), `utp-bench`, protocol specification, benchmark analysis scripts, and Saydo's UTP proxy bridge with config fields and memory anchors.
- **Turn output spill & prefix drift guard** (`crates/saydo-tools`, `crates/saydo-orchestrator`): spill oversized non-fs tool outputs with schema summaries and enforce turn output spill budget and prefix drift guard.
- **Retry helpers, session refs & reasoning replay** (`crates/saydo-gemini`): added retry helpers, session references, and reasoning replay support.
- **Clay avatar set** (`crates/saydo-ui/assets/avatars`, `docs/assets`): added 9 clay avatar WebP assets (`clay-analyst`, `clay-coder`, `clay-explorer`, `clay-helper`, `clay-keyboard`, `clay-listener`, `clay-planner`, `clay-shield`, `clay-star`) and updated README media assets.

### Changed

- **Web UI & assets** (`crates/saydo-ui`): updated `index.html`, `app.css`, `app.js`, and `server.rs` with UTP metrics, comparison views, light tints, and updated avatars.
- **Docs & README** (`README.md`, `DESIGN.md`, `GLOSSARY.md`): reframed `## Design principles` (removing third-party idea table in favor of Saydo's unified design while keeping `NOTICE.md`), updated `## Architecture` crate map, and refreshed docs screenshots/GIF.
- **Release workflow** (`.github/workflows/release.yml`): added automated README proxy & UTP benchmark job after release publishing.

## [0.15.3] - 2026-12-27

### Fixed

- **v0.15.2 issues in saydo-ui** (crates/saydo-ui): resolved remaining v0.15.2 issues across the web UI.
- **v0.15.2 review, sandbox, streaming, ledger, workflow, and UI issues** (crates/saydo-ui, crates/saydo-tools, crates/saydo-core, crates/saydo-cli): resolved review, sandbox, streaming, ledger, workflow, and UI issues.
- **Unix program resolution via PATH** (crates/saydo-tools/src/shell_tool.rs): resolve Unix programs via PATH instead of the Windows-only rightkit sandbox resolver.
- **zbus upgrade** (Cargo.lock): upgraded zbus to 6.9.0 to resolve RUSTSEC-2026-0724.
- **Static MSVC C runtime** (Cargo.toml): statically link the MSVC C runtime on Windows.

### Changed

- **Static site redesign** (docs/site): redesigned the static site and added DESIGN.md and PRODUCT.md.

## [0.15.2] - 2026-12-27

### Added

- **About version info (UI/API/CLI)** (`crates/saydo-ui`, `crates/saydo-cli`): added About version reporting across the web UI, API, and CLI, and deduplicated plugin library saves (#40).
- **Per-agent allowed write paths** (`crates/saydo-sentinel/src/policy.rs`, `guard.rs`, `crates/saydo-orchestrator/src/engine.rs`, `crates/saydo-ui`): added optional `allowed_write_paths` patterns per agent (normalized to strip `./` and leading `/`), enforced in `SentinelPolicy::authorize_write` for both 1:1 chats and parallel Team Room workers (`fork_named_workers_scoped`), and surfaced in each agent's prompt.
- **Team Goal, Soul & Rules + `RULES.md` editor** (`crates/saydo-ui`): added `goal`, `soul`, and `rules` fields to `TeamProfile` and the Team dialog, injected team context (`[Team: <name>]`, Focus, Goal, Team Soul, Team Rules) into every team member's prompt, and added an editable `RULES.md` panel alongside `SOUL.md`.
- **Workflow step verification** (`crates/saydo-ui/src/library.rs`, `server.rs`, `assets/app.js`): added optional `expected_files` and `expected_pattern` checks per workflow step (`POST /api/workflow/verify-step`) so missing deliverables or verdicts fail the step instead of marking the workflow finished.
- **Ledger checkpoint recovery** (`crates/saydo-core/src/ledger.rs`, `crates/saydo-cli/src/main.rs`): added `saydo ledger reset-checkpoint` and an interactive `reset` recovery prompt on startup when `.saydo/` was wiped or recreated at the same path, plus automatic external-checkpoint skipping for temporary directories (`std::env::temp_dir()`).

### Fixed

- **CLI prompt truncation losing agent role & task** (`crates/saydo-gemini/src/byoa.rs`): pinned `[SYSTEM]`, the first user message (role + task), the latest user message, and `[SAYDO_TOOLS]`/`[CONSTRAINTS]` in `format_cli_prompt_with_cap`, trimming oldest `[TOOL_RESULT]` bodies first and raising the stdin-fed Claude Code cap to `120_000` characters.
- **Claude Code prompt caching** (`crates/saydo-gemini/src/byoa.rs`): pooled warm Claude Code sessions (`claude -p --resume <session_id>`) across turns within an agent step with capped delta prompts, and set `DISABLE_PROMPT_CACHING=1` on one-shot calls.
- **Linux OS sandbox for external tools & child processes** (`crates/saydo-tools/src/shell_tool.rs`): allowed allowlisted tools outside `/usr` (such as `/opt/node22` or `nvm`) to read/execute their `bin` and sibling runtime directories without exposing `$HOME/.local/share`, and switched workspace sandboxes to `SeccompMode::NetworkOnly` so test runners (`node --test`) can spawn sandboxed child processes.
- **Deleted agent/team chat cleanup** (`crates/saydo-ui/src/server.rs`, `agent_tool.rs`): cleared `.saydo/chats/<id>.jsonl` when removing an agent or team via the API or agent/team tools, and cleared orphaned `parent_id` references on remaining agents.
- **Workflow chat-switch & Second opinion reliability** (`crates/saydo-ui/assets/app.js`): verified step replies directly from the server response instead of the active view so switching chats or enabling Second opinion does not spuriously fail a workflow.

## [0.15.1] - 2026-12-26

### Added

- **Inbound & outbound DNS rebinding defense** (`crates/saydo-gemini/src/catalog.rs`, `crates/saydo-ui/src/proxy.rs`, `crates/saydo-tools/src/webhook_tool.rs`, `crates/saydo-tools/src/mcp_tool.rs`): added connect-time `SafeDnsResolver` (`reqwest::dns::Resolve`) and shared `classify_ip`/`classify_host` validation across `saydo proxy`, `ProviderCatalog`, `post_webhook`, and Streamable HTTP MCP sessions, blocking link-local/metadata/unspecified IPs (including IPv4-mapped IPv6) and public-domain rebinds to loopback/RFC1918 targets while preserving explicit local upstreams. Enforced fail-closed loopback `Host`/`Origin` middleware across all proxy routes (`/health`, `/events`, `/v1/*`, `/v1beta/*`) with simulated inbound and outbound DNS-rebinding tests.
- **Graph-scoped GateGuard `batch-deny` & `saydo mcp setup --shell`** (`crates/saydo-sentinel/src/execution_gate.rs`, `crates/saydo-orchestrator`, `crates/saydo-tools/src/mcp_server.rs`, `crates/saydo-cli/src/main.rs`): extended `batch-deny` to direct 1-hop caller/callee neighbors from `trace_path` outputs (JSON and indented plain-text) and added `--shell posix|powershell|cmd` quoting for MCP setup snippets.
- **Lean context profile & project stack detection** (`crates/saydo-gemini/src/prefix.rs`, `crates/saydo-ui/src/state.rs`, `crates/saydo-ui/src/server.rs`): added `lean@1` context profile with deferred skill routing and automatic project stack detection.
- **Learning pipeline v2** (`crates/saydo-tools/src/learning_pipeline.rs`): added HMAC provenance verification, failure extraction, and replay evaluation.

### Fixed

- **UI Canvas CSS escape sanitizer & selector anchors** (`crates/saydo-ui/src/roam.rs`): added `data-saydo-id` anchors (stripped on `.edited.html` export) and hardened `decodeCssEscapes` against escaped quotes outside CSS strings.
- **Interactive `cmd.exe` quoting** (`crates/saydo-tools/src/mcp_server.rs`): stopped doubling `%` in `--shell cmd` snippets and guided users with `%VAR%` paths to `--shell powershell`.
- **CodeQL & template import bounds** (`crates/saydo-ui/src/library.rs`, `crates/saydo-ui/src/server.rs`): bounded template imports, removed secondary deserialization, and split doctor/skills/library routes.

## [0.15.0] - 2026-12-26

### Added

- **Unified `ExecutionGate` / GateGuard** (`crates/saydo-sentinel/src/execution_gate.rs`, `crates/saydo-orchestrator`, `crates/saydo-tools/src/mcp_server.rs`, `crates/saydo-ui`): added opt-in first-touch pre-edit verification, parallel `batch-deny`, word-boundary code-graph caller-impact checks (including `get_code_snippet`, Rust `pub const`/`pub static`/`pub mod`/`pub(crate)`/`pub(super)`, and Python `def`/`async def`/`class`), lexical `.`/`..` path normalization, and string-safe comment-only edit filtering.
- **Verifiable `LearningPipeline`** (`crates/saydo-tools/src/learning_pipeline.rs`, `crates/saydo-tools/src/memory_tool.rs`, `crates/saydo-ui/src/server.rs`): added host-owned `.saydo/dream_candidates.json` provenance tracking for Dream Cycle drafts with fail-closed parsing, frontmatter-only `status: quarantined` stripping, and strict rejection of unrecorded/forged `candidate_id` claims.
- **`saydo proxy --shield`** (`crates/saydo-cli/src/main.rs`): added zero-config companion shield mode that forces `block` mode, attaches workspace `SentinelPolicy`, honors `SAYDO_HARD_BLOCK_DESTRUCTIVE_SHELL`, fails explicitly on corrupt `saydo.json`, and avoids creating `.saydo/ledger.jsonl` unless `--dir` is provided or `.saydo/` already exists.
- **`saydo doctor --harness-audit`** (`crates/saydo-ui/src/doctor.rs`, `crates/saydo-cli/src/main.rs`): scans external harness configs and scripts (`.claude/`, `.cursor/`, `.codex/`, `.mcp.json`, `hooks/`, `skills/`, including `.toml`/`.yaml`/`.yml`/`.bat`/`.cmd`), skips `node_modules`/`.git`, ignores `||` logical OR, bounds `rm -rf /` checks, and prevents comment lines from downgrading active `--dangerously-skip-permissions` findings.
- **UI Canvas Roam plugin** (`crates/saydo-ui/src/roam.rs`): added built-in DOM mockup inspector with desktop/mobile preview, edit log export (`.edits.json`), child-safe text editing, normalized style diffing, blob URL cleanup, copy feedback, and hardened HTML/inline-style sanitization.

### Changed

- **UI Automation module extraction** (`crates/saydo-tools/src/ui_tree.rs`, `computer_tool.rs`, `lib.rs`): extracted the Windows UI Automation scanner and 2D spatial layout matrix formatter into `ui_tree.rs` while keeping `warm_ui_controls_helper` re-exported at the crate root.

### Fixed

- **MCP CLI snippet escaping** (`crates/saydo-tools/src/mcp_server.rs`): hardened `escape_double_quoted` to double backslashes before `"`, `$`, `` ` ``, and end-of-string and strip `\r`/`\n`, and documented the POSIX-style escaping assumption for PowerShell users.
- **Doctor privacy audit skipped directories** (`crates/saydo-ui/src/doctor.rs`): reported only non-empty directories beyond `MAX_WALK_DEPTH` in `PrivacyAudit.skipped_dirs` and removed the unused `serde(default)` attribute.
- **Security workflow PR loop** (`.github/workflows/security.yml`): skipped rewriting `README.md` and opening a new `chore/security-results` PR when the 4-row security results table is unchanged (ignoring date and run URL changes).

## [0.14.4] - 2026-12-25

### Added

- **Desktop Sentinel safety policy & app confinement** (`crates/saydo-sentinel/src/desktop_guard.rs`, `policy.rs`, `guard.rs`, `proofs.rs`, `crates/saydo-tools/src/computer_tool.rs`): added deterministic sensitive-window denial and screenshot pixel redaction (password managers, authenticators, OS security prompts, and Saydo's own desktop/browser windows), optional **Confine to app(s)** (`desktop_only_apps` / `--only-app`), and **Allow once** holds (`DesktopRiskClass`: `send`, `delete`, `pay`, `run`, `secret`) with focus tracking across `sequence` steps (including `focus_window`, `click`, `drag`, and `open_app`).
- **Tree-first Windows UI Automation mapping & adaptive settle** (`crates/saydo-tools/src/computer_tool.rs`, `crates/saydo-ui/src/server.rs`): added a warm hidden PowerShell/C# UIA helper with a bounded BFS `TreeWalker` (`IsOffscreen` filtered, `8s` READY handshake, `3s` scan timeout), `controls` spatial layout matrix + element IDs, `click_element`/`type_element` with window-bound cache checks, `wait_settle` pixel-diff polling, and native-resolution JPEG speculative captures (enabling `image = { version = "0.25", default-features = false, features = ["jpeg"] }`).
- **Normalized `0..1000` desktop coordinates** (`crates/saydo-tools/src/computer_tool.rs`): added `normalized: true` support to `move`, `click`/`double_click`/`right_click`, and `drag`, clamped to `0..screen_w-1` × `0..screen_h-1`, plus coordinate scale hints when `max_edge` downscales a capture.
- **Standalone stdio MCP server** (`crates/saydo-tools/src/mcp_server.rs`, `crates/saydo-cli/src/main.rs`): added `saydo mcp serve --dir <cell>` (with `--desktop-observe`, `--desktop-control`, and `--only-app`) and `saydo mcp setup <client>` snippets for Claude Code, Codex, Cursor, Claude Desktop, and VS Code, with fail-closed pre-call ledger checks and `ToolAuthorized` recorded only after Sentinel approval.
- **Doctor & privacy audit** (`crates/saydo-ui/src/doctor.rs`, `crates/saydo-cli/src/main.rs`, `crates/saydo-ui/src/server.rs`, `assets/index.html`, `assets/app.js`): added `saydo doctor [--privacy] [--json]`, `POST /api/doctor`, and the **Check setup and privacy** button under **Settings → Safety** to verify workspace setup, ledger integrity, OS sandbox canary confinement, desktop readiness, local `.saydo/` file sizes (skipping symlinks), and credential-scrubbed endpoints including `base_urls`. Returns a non-zero exit code when any check fails.
- **Expanded desktop loop detection** (`crates/saydo-orchestrator/src/engine.rs`): added A↔B oscillation detection, 3-turn observe-only streak detection, and repeated identical `type_text`/`type_element` detection.
- **Cargo Dependabot config** (`.github/dependabot.yml`): added monthly grouped minor/patch updates for Cargo dependencies.

### Fixed

- **JPEG screenshot serving** (`crates/saydo-ui/src/server.rs`): updated `GET /api/screenshots/{name}` to serve `.jpg` and `.jpeg` with `image/jpeg` alongside `.png`.
- **Saydo browser window protection** (`crates/saydo-sentinel/src/desktop_guard.rs`): kept `"saydo — "` and `"saydo - "` in `DENIED_WINDOW_TOKENS` with tests covering Chrome, Edge, and native `saydo.exe`.

## [0.14.3] - 2026-12-25

### Added

- **Inspector window controls** (`crates/saydo-ui/assets/index.html`, `app.js`, `app.css`): added Minimize, Maximize/Restore (with `Escape` to restore), and Close icon buttons next to the right-hand inspector tab bar.
- **Persistent saved workspaces & removal endpoint** (`crates/saydo-ui/src/state.rs`, `server.rs`): persisted known workspace folders to `workspaces.json` and added `POST /api/cell/remove` to remove a folder from the saved list without deleting files on disk.
- **Windows AppContainer Rust toolchain support** (`crates/saydo-tools/src/shell_tool.rs`, `README.md`): forwarded `USERPROFILE`, `CARGO_HOME`, and `RUSTUP_HOME` and granted read-only access to `RUSTUP_HOME` so `cargo`/`rustc`/`rustup` proxies work inside the Windows AppContainer sandbox.

### Changed

- **Full-width obsidian top bar & fluid Team Room layout** (`crates/saydo-ui/assets/index.html`, `app.css`): moved the global top bar above all columns so all panels start cleanly at `y = 48px`, removed the narrow center-pane gutter cap so messages and the composer align fluidly to `28px` rails, and added ultrawide message-level caps (`min(1160px, 94%)` agent cards, `min(760px, 70%)` user bubbles).
- **Typography, code pills & light-mode polish** (`crates/saydo-ui/assets/app.css`, `app.js`): tuned chat prose to `13.5px` / `400` / `1.65` with airy word spacing, kept short inline commands (`cargo --version`, `Cargo.toml`) unbroken with `white-space: nowrap`, rendered long inline code spans (`> 45` chars) as clean wrapping blocks, flattened the light-mode composer box (`#FFFFFF` / `#E4E4E7`, no drop shadow) over a `#FAFAFB` dock, and separated the scroll area with a `20px` bottom fade overlay.
- **Inspector `Map` & `Activity` polish** (`crates/saydo-ui/assets/index.html`, `app.js`, `app.css`): replaced the cramped KPI strip with responsive `2`-column (`5`-column maximized) metric tiles with `$0.0000` display and 6-decimal `US$` tooltips, switched the "By model" table to fixed-proportion columns with model name + muted provider sub-label, wrapped the topology SVG in an inset card with opaque edge-count pills and wider maximized viewBox, added dashed gridlines and legend spacing to the token bar chart, matched `Check`/`Export`/`Refresh` button styles, stacked swimlane actor headers above trace chips, and added bottom scroll padding.

### Fixed

- **Header clipping & `Jump to latest` overlap** (`crates/saydo-ui/assets/index.html`, `app.css`): tightened inspector tab and window-control spacing so `Activity` never clips, and centered the opaque `Jump to latest` pill directly above the composer dock instead of overlapping message text.
- **WCAG AA agent name colors** (`crates/saydo-ui/assets/app.css`, `app.js`): replaced hardcoded dark-on-dark role colors (`Verifier`, `Coder`) with theme-scoped `--agent-*` CSS variables and added a relative-luminance guard for custom hex colors in both dark and light modes.

## [0.14.2] - 2026-12-25

### Added

- **External ledger tip checkpoint & tamper-limit docs** (`crates/saydo-core/src/ledger.rs`, `README.md`): `EventLedger` now persists an external `{ seq, hash }` checkpoint outside the project folder (`%APPDATA%\saydo\ledger-checkpoints\` on Windows, `~/.config/saydo/ledger-checkpoints/` on Linux/macOS) keyed by the canonical ledger path so `verify_chain()` catches end-truncation and full-chain rewrites inside the project folder; documented the remaining unkeyed/same-profile limit in `README.md`.
- **Santa mode overlay template** (`crates/saydo-ui/src/library.rs`, `roam.rs`): added the `santa-mode` built-in overlay plugin (33rd template) showing string lights, falling snow, and a passing sleigh over the Saydo UI.

### Fixed

- **Recursive/forced `rm` and `Remove-Item` still require Allow once** (`crates/saydo-sentinel/src/policy.rs`): placed `rm -r -f`, `rm -r`, `rm --recursive`, `rm -f`, `rm --force`, and `remove-item`/`ri` `-recurse`/`-force` ahead of bare commands in `DESTRUCTIVE_FORMS`, so allowing `rm` only covers single-file deletion unless the allowlist prefix explicitly names those flags.
- **Accurate plan-mode refusal reasons** (`crates/saydo-sentinel/src/policy.rs`): `authorize_write`, `authorize_exec`, and `authorize_mcp` now return clear read-only/plan-mode `CapabilityDenied` messages when `self.read_only` is set instead of misleading `PathEscape` or empty-allowlist errors.
- **Receipt labels for refused and declined calls** (`crates/saydo-orchestrator/src/engine.rs`): `outcome.tool_events` now formats failures via `summarize_failure()` (`— blocked · not in allowlist`, `— declined by you`, `— blocked · read-only`, `— exit <code>`, etc.) instead of generic `failed`.
- **Held commands no longer show as "Running"** (`crates/saydo-ui/assets/app.js`, `crates/saydo-orchestrator/src/engine.rs`): `foldSteps` removes the provisional `Running …` line when a `consent` step arrives, and `ask_consent` emits `action` only after approval.
- **Chat header single-row layout at 1280 px** (`crates/saydo-ui/assets/app.css`): kept `.stage-title-row` and `.summary-strip` on one line on desktop with role truncation and `flex-shrink: 0` on action buttons, wrapping only below `900px`.
- **Plan Decline button wording** (`crates/saydo-ui/assets/app.js`): renamed the plan action button from `Reject` to `Decline` to match the README and consent cards.
- **Consent card actor name & copy** (`crates/saydo-ui/assets/app.js`): resolved `card.actor` via `agentById()` (showing e.g. `Coder` instead of `coder`) and replaced the repeated command phrase with `"This can delete, replace, or stop something."`
- **Model-facing `vcs` tool descriptions** (`crates/saydo-tools/src/vcs_tool.rs`): removed `jj` from the `vcs` tool descriptor, schema description, and non-repo error message.
- **Git status pill excludes Saydo's own untracked files** (`crates/saydo-tools/src/vcs_tool.rs`): `parse_git_summary` ignores untracked `.saydo/`, `saydo.json`, and `skills/` entries.

## [0.14.1] - 2026-12-24

### Added

- **Active skill removal & per-agent skill selection** (`crates/saydo-tools/src/skill_tool.rs`, `crates/saydo-ui/src/state.rs`, `server.rs`, `assets/`): extended `POST /api/skills/delete` and **Settings → Skills** with a **Remove** button for active skills, and added optional per-agent `skills` selection (**All active**, **Selected only**, or **None**) in the Agent dialog that filters both the agent's `PrefixFrame` and its `skill` tool.
- **Built-in zero-dependency `SKILL.md` security scanner (`saydo skill scan`)** (`crates/saydo-sentinel/src/skill_scan.rs`, `crates/saydo-tools/src/skill_tool.rs`, `templates.rs`, `crates/saydo-ui/src/state.rs`, `server.rs`, `assets/`, `crates/saydo-cli/src/main.rs`): static offline scanner (inspired by NVIDIA SkillSpector) detecting prompt injection, invisible/bidi Unicode smuggling, forged harness tags, pipe-to-shell RCE, destructive commands, host persistence, credential harvesting, exfiltration sinks, raw secret literals, harness/sandbox tampering, and covert MCP tool poisoning; surfaces `0–100` `PASS / WARN / BLOCK` badges, line-level findings, a configurable `skill_block_threshold` (`1..=100`, default `60`), and draft deletion (`POST /api/skills/delete`) in **Settings → Skills**, adds `POST /api/skills/scan`, logs scan verdicts to `.saydo/ledger.jsonl`, hard-blocks `BLOCK` drafts and requires `acknowledge_warn: true` for `WARN` drafts on `POST /api/skills/promote`, and adds `saydo skill scan <path> [--threshold 60] [--json]`.
- **Cross-platform docs & site refresh** (`README.md`, `docs/site/`): updated README and project site to reflect Saydo as a cross-platform safe local AI agent harness (Windows, Linux, macOS) with Windows-only Saydo voice, expanded SEO metadata, and documented v0.14.0–0.14.1 security features.

## [0.14.0] - 2026-12-24

### Added

- **Default-on OS-level child process sandbox & Denial Canary self-test** (`crates/saydo-tools/src/shell_tool.rs`, `canary.rs`, `crates/saydo-ui/src/state.rs`, `server.rs`, `assets/`, `crates/saydo-cli/src/main.rs`): flipped `os_sandbox` (`rightkit-sandbox`: Windows AppContainer + Job Object, Linux Landlock/seccomp, macOS Seatbelt) to default-on on supported OSes with graceful `"os_sandbox": false` opt-out; added `saydo canary --dir <cell>` and `POST /api/canary` + a **Verify Sandbox (Denial Canary)** button in Settings → Safety that actively probes outside-workspace read/write and network egress and logs the result in `.saydo/ledger.jsonl`.
- **Formal verification of `saydo-sentinel` with Kani** (`crates/saydo-sentinel/src/proofs.rs`, `.github/workflows/security.yml`): added 5 `#[kani::proof]` harnesses verifying `SentinelPolicy::read_only()` non-escalation, `command_has_prefix` token boundaries, `host_matches_domain` anti-spoofing, fail-closed `SecretVault` resolution, and overflow-safe `EgressQuota` bounds, wired into Security CI and the README status table.
- **Cryptographic `OrderedCommands`, per-session consent token, & `__privsep-tools` worker** (`crates/saydo-sentinel/src/command_pipe.rs`, `crates/saydo-tools/src/registry.rs`, `crates/saydo-orchestrator/src/engine.rs`, `crates/saydo-ui/src/state.rs`, `server.rs`, `assets/app.js`, `crates/saydo-cli/src/main.rs`, `tests/privsep_tools.rs`): added HMAC-SHA256 monotonic capability binding (`CommandAuthority` / `CommandVerifier` / `ToolRegistry::dispatch_signed`), closed the `127.0.0.1` "Allow once" gap with a per-session zeroizing capability token (`403` without token), and added the hidden `saydo __privsep-tools` async stdin/stdout worker with audit-ledger logging and integration tests.
- **Hard `EgressQuota` & single-endpoint host pinning in `saydo proxy`** (`crates/saydo-ui/src/proxy.rs`, `crates/saydo-cli/src/main.rs`): added `--max-egress-bytes`, `--max-egress-requests`, and `--pin-host` CLI flags, hard `429 egress_quota_exceeded` ceilings charged right before upstream send, and strict single-endpoint host pinning (`403 pinned_host_mismatch`).
- **Memory zeroization in `SecretVault`** (`crates/saydo-sentinel/src/vault.rs`): replaced plain `String` secret storage with safe zero-unsafe `SecretBytes` (`fill(0)` + `black_box` on `Drop`).

### Fixed

- **Proxy, webhook, plugin, & shell security hardening** (`crates/saydo-ui/src/proxy.rs`, `roam.rs`, `routines.rs`, `crates/saydo-tools/src/webhook_tool.rs`, `shell_tool.rs`): rejected `..` traversal segments on `/v1beta/models/{*rest}`, bounded proxy & webhook response buffering with `502` + circuit-breaker failure on read error, disabled HTTP redirects on outbound webhooks, validated all plugin files before writing + HTML-escaped fallback HTML in `save_plugin`, ensured `.saydo/` exists in `routines::update_book`, stripped all 14 provider API keys in `remove_model_keys`, and shared `workspace_sandbox_policy` + `saydo_sentinel::hmac_sha256_hex`.

## [0.13.0] - 2026-12-24

### Added

- **Docked chat Terminal & live `shell.exec` streaming** (`crates/saydo-tools/src/shell_tool.rs`, `crates/saydo-ui/src/live.rs`, `state.rs`, `server.rs`, `assets/`): added a **Terminal** toggle in the chat header opening a docked terminal pane above the composer that live-streams scrubbed stdout/stderr/exit chunks from agent `shell.exec` calls over SSE, runs one-shot local commands via `POST /api/terminal/run` with a selectable timeout (1–60 min, clamped to `10..=3600` s, 256 KB buffered cap, secret-scrubbed, CSRF/host-checked by `guard_access`), and offers **Send to chat** and **Clear**.
- **One-click Safety allowlist presets** (`crates/saydo-ui/assets/index.html`, `app.js`, `app.css`): added **+ Rust checks**, **+ Node checks**, **+ Python checks**, and **+ Git read-only** buttons under **Settings → Safety**.
- **Cursor orb Behaviour controls & 3-size slider** (`crates/saydo-tools/src/cursor_overlay.rs`, `crates/saydo-ui/src/server.rs`, `assets/`): added a **Cursor orb** toggle and **Cursor orb size** slider (`Small`, `Medium`, `Large`) under **Settings → Behaviour**, synced with `localStorage` and the voice bar, backed by `CursorOverlayEvent::Size(u8)` (`SIZE\t<1|2|3>`) and an enlarged `136×136` overlay canvas.
- **API-equivalent cost & cache savings tracking** (`crates/saydo-core/src/domain.rs`, `crates/saydo-ui/src/viz.rs`, `crates/saydo-gemini/src/byoa.rs`): added `api_equivalent_rates()` so subscription CLIs (`agy:`, `claude-code:`, `codex-cli:`, `chatgpt:`) show real API-equivalent cost and cache savings in **By model** while `rates_for_model()` keeps them at `$0.00` for budget enforcement and local hardware servers (`ollama:`, `lmstudio:`, `llama-cpp:`) remain `$0.00`. Normalized `agy`'s separate `cache_read_tokens` into `input_tokens`.
- **Live trace clarity, expandable actions & low-runway steering** (`crates/saydo-orchestrator/src/engine.rs`, `crates/saydo-sentinel/src/policy.rs`, `guard.rs`, `crates/saydo-ui/assets/`): added scrubbed `detail` badges on failed actions (`blocked · not in allowlist`, `not found`, `permission denied`, `timed out`, `exit <code>`), disambiguated turns (`Thinking (turn N)…`) from actions (`Show N earlier actions` expandable button), included granted `ExecPrefix` values in Sentinel denial messages, added an advance `low_runway` warning before tools switch off with explicit wrap-up notices, raised active `Coder` `max_turns` from `12` to `20`, and formatted `fs.search` live summaries with the query.
- **Docs & GDPR readiness** (`README.md`, `docs/site/index.html`, `guide.html`, `imprint.html`): documented the chat Terminal, Safety presets, CRLF-safe `fs.edit`, expandable live trace, Known limits update, and GDPR technical/organizational readiness.

### Fixed

- **Warm `agy` stream session ping-pong & memory usage** (`crates/saydo-gemini/src/byoa.rs`): separated trailing `[SYSTEM_STEERING ...]` messages from logical turns via `split_logical_turns()`, required exact continuation length and matching `tool_calls` hash in `find_delta_start()`, neutralised `[ASSISTANT_TOOL_CALL]` arguments and `"TRUNCATED_HISTORY"` section tags, preserved `tail` when `system_section + tail` exceeds `MAX_CLI_PROMPT_CHARS`, and added a 3-minute idle TTL reaper with a global 3-session LRU pool cap (`MAX_AGY_POOL_TOTAL = 3`) to prevent idle `agy.EXE` processes from accumulating RAM.
- **Windows CRLF `fs.edit` matching** (`crates/saydo-tools/src/fs_tool.rs`): falls back to CRLF-normalized matching when LF `old_text` misses a `\r\n` file and preserves the file's original CRLF line endings.
- **UI avatar spacing & side-panel team avatar sizing** (`crates/saydo-ui/assets/app.js`, `app.css`): tightened avatar-to-name spacing in chat headers/messages and side-panel cards, and matched the side-panel Team Room avatar size to the agent cards.

## [0.12.1] - 2026-12-23

### Added

- **Windows executable icon** (`crates/saydo-cli/build.rs`, `crates/saydo-cli/assets/saydo.ico`): embedded a multi-size Windows icon (16, 24, 32, 48, 64, 128, and 256 px) generated from `crates/saydo-ui/assets/favicon.svg` into `saydo.exe` via `winresource` on Windows builds.

## [0.12.0] - 2026-12-23

### Added

- **Embedded local-only safety, DLP & tool-call proxy (`saydo proxy`)** (`crates/saydo-ui/src/proxy.rs`, `proxy_guard.rs`, `crates/saydo-cli/src/main.rs`): zero-CA loopback reverse proxy (`127.0.0.1:8788`) for external coding CLIs (`ANTHROPIC_BASE_URL`, `OPENAI_BASE_URL`, `GEMINI_API_BASE_URL`) combining outbound DLP secret scanning (Vault leaks, PEM keys, cloud/API tokens, custom `--block-keyword`), inbound JSON & SSE tool-call interception and substitution (`exec.rce_pipe`, `exec.destructive`, `credential.*`, `sandbox.env_probe`, `tamper.audit_or_eval`, `persistence.background_spawn`, workspace `SentinelPolicy`, per-session `--allow-rule` allowances), strict local-only bind and request enforcement (rejecting non-loopback binds, `X-Forwarded-For`/`Forwarded`, and cross-origin requests), and audit logging to `/events`, optional JSONL, and `.saydo/ledger.jsonl`.
- **Opt-in OS-level child process sandbox & Docker Sandboxes kit (`sbx-kit`)** (`crates/saydo-tools/src/shell_tool.rs`, `sbx-kit/`): optional `os_sandbox` (`rightkit-sandbox`: Windows AppContainer + kill-on-close Job Object, Linux Landlock + seccomp, macOS Seatbelt) confining allow-listed commands and interpreters (`python`, `node`, `powershell`) to the workspace folder with `NetworkPolicy::Deny` and full process-tree termination on timeout, plus Docker Sandboxes kit (`sbx-kit/saydo/`).
- **ProxyWatch starter plugin & Library template** (`crates/saydo-ui/src/roam.rs`, `library.rs`): built-in `sidebar` extension showing a live `PASS / WARN / FLAG / BLOCK` verdict histogram and recent call feed read from `/api/ledger` (filterable by `All`, `Proxy`, or `Agents`).
- **Proxy safety & latency benchmark + Security CI job** (`crates/saydo-ui/tests/proxy_benchmark.rs`, `.github/workflows/security.yml`): deterministic 49-case detection suite (32/32 adversarial TPR, 17/17 benign 0% FPR) and p50/p95/p99 latency benchmark wired into Security CI on `windows-latest` with automated README table updates.
- **Docs, diagrams, and safety SEO** (`README.md`, `docs/site/`, `docs/assets/s-shield.webp`): added Mermaid and dark-themed inline SVG proxy architecture diagrams, Saydo Shield mascot avatar, updated Windows x64 footprint (`10.9 MB`, `11,403,264` bytes), and expanded safety/security SEO metadata.

## [0.11.0] - 2026-12-23

### Added

- **Zapier & n8n MCP presets** (`crates/saydo-ui/assets/app.js`, `index.html`): added **Zapier** (`https://mcp.zapier.com/api/v1/connect`, Bearer token) and **n8n** (user-supplied `https://<your-n8n-host>/mcp-server/http` URL via `urlPlaceholder`, Bearer token) to **Settings → Integrations**, with session-only token hints (`#mcp-form-hint`) and empty-URL `isAdded` guarding.
- **Outbound & inbound webhooks** (`crates/saydo-tools/src/webhook_tool.rs`, `saydo-ui`): added the Sentinel-gated `webhook` tool (`list`, `send`) with pure-Rust RFC 2104 HMAC-SHA256 signing (`X-Saydo-Signature-256`), secret scrubbing, read-only blocking, quick-add **Make** / **Zapier** / **n8n** / custom presets, and a `Test` action. Added operator-configured inbound triggers at `POST /api/webhooks/{id}` (fail-closed Bearer / `X-Webhook-Secret` / HMAC-SHA256 auth, 256 KB body limit, unattended `202 Accepted` dispatch).
- **Automation Library templates & mascot avatars** (`crates/saydo-ui/src/library.rs`, `assets/avatars/`): added **`SaydoN8n`** (`s-n8n.webp`, `#EA4B71`), **`SaydoZ`** (`s-zapier.webp`, `#FF4A00`), and **`Lead Team`** (`lead-team.webp`, members: `Coordinator`, `Researcher`, `SaydoN8n`, read-only `Advisor`) under **Automation** (31 built-in templates total), with automatic fallback badges when WebP files are absent.

## [0.10.1] - 2026-12-23

### Added

- **Multi-platform release builds** (`.github/workflows/release.yml`): native GitHub Actions builds for **Windows x64**, **Windows ARM64** (`windows-11-arm`), **Linux x64** (`ubuntu-latest`), and **macOS ARM64** (`macos-latest`), each smoke-tested with `--version` and published with a combined `SHA256SUMS.txt`.
- **Roam `Select` (pointer) tool**: select, drag-move (automatically grouping boxes with labels inside them), multi-select with `Shift`, resize rectangles/circles via corner handle, recolor/re-thicken selected items live, double-click to edit text, delete with `Delete`/`Backspace`, and switch with `V`. Upgraded **Eraser** to use shape/segment hit-testing.
- **Size-optimized release profile** (`Cargo.toml` `[profile.release]`): `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true` (keeping `panic = "unwind"` for Tokio task isolation), reducing the Windows x64 `saydo.exe` from ~15.7 MB to ~10.0 MB (`10,532,864` bytes).

### Fixed

- **Edge/Chromium dark-mode overlay transparency**: matched `.saydo-ext-overlay` and served `mount: "overlay"` HTML to `color-scheme: light` and stripped conflicting `<meta name="color-scheme">` tags so **Snow Overlay** and custom overlays stay genuinely transparent in OS dark mode instead of painting an opaque dark backdrop.
- **Roam board role & attribution fixes**: enforced `sentinel.is_read_only()` on `board.draw` / `board.clear` (keeping `Advisor`, `Researcher`, and `Plan first` strictly read-only), added task-local `with_tool_actor` propagation so Team Room (`@all`) draws attribute to the real agent instead of `"coordinator"`, replaced per-item author label clutter with a single bottom-left `Drawn by:` legend pill, and made the `@all` collaborative draw prompt role-aware.
- **`agy` CLI streaming & timeout resilience**: scaled per-step `agy` timeout from `120s` to `240s` for `Carbon`, `Neon`, and `High`/`Extra` effort, captured a bounded 4 KB UTF-8-safe `stderr` tail on errors/timeouts, and wired `init` / `step_update.text_delta` into `DraftWriter` and `StatusWriter` for live progress.
- Added standard `line-clamp: 2` alongside `-webkit-line-clamp: 2` in `app.css`.

## [0.10.0] - 2026-12-23

### Added

- **Roam — Shared Board, Call Roam & Human Approval** (`crates/saydo-ui/src/roam.rs`, `BoardTool`, `LiveUpdate::Board`): dark dot-grid Scribl-style whiteboard (`Pen`, `Circle`, `Arrow`, `Text`, `Eraser`, 8 colors, 4 thicknesses, Undo/Redo, Zoom, PNG export) synchronized live over SSE (`/api/events`) and persisted in `.saydo/board.json`. Select specific agent(s) or **All** in the active room to draw or build directly; **Call Roam** reuses Saydo's hands-free voice loop with voice approval shortcuts (`"approve"` / `"decline"`).
- **Saydo Plugins & Live UI Extensions** (`PluginsTool`, `PluginManifest`, `TemplateKind::Plugin`): agents work alone or collaborate on plugins in `.saydo/plugins/<id>/` with human-approval gating (`approved: false` on agent edits and imports; `403` until approved) and an **Enable / Disable** toggle (`POST /api/plugins/{id}/enable`). Four real mount targets: `panel` (drawer, new browser tab, or standalone popup window), `sidebar` (docked right-hand panel in `.app-shell` with tabs), `widget` (floating corner card), and `overlay` (transparent pass-through layer over the real Saydo UI).
- **Plugin Library templates & sharing**: added `TemplateKind::Plugin` / `PluginBlueprint` to `Library` (`POST /api/library/from-plugin/{id}`, **Plugins** tab, template editor, secret scrubbing on save/export), plus **Download** (`GET /api/plugins/{id}/export`) and **Upload** (`POST /api/plugins/import`) using the same portable JSON format.
- **Built-in starter plugins**: **CodeBurn** (`mount: "sidebar"`, live itemized AI bill & token tracker reading real `EventLedger` entries from `/api/ledger`, with `Today/7D/30D/Month/6M/Life`, `Agents/Models/Providers` breakdowns, 14-day chart, CSV export, and **Open Full Report**) and **Snow Overlay** (`mount: "overlay"`, real transparent snowfall over the live Saydo UI).
- **Left rail direct Plugins button & instant hover hints**: added a dedicated **Plugins & Extensions** rail item (with pending-approval badge), a **Plugins** card in **Tools**, and instant CSS hover/focus tooltips across the left icon rail.
- Updated `README.md`, `docs/site/`, and `docs/img/` with Roam and Plugins documentation, screenshots, and `roam-demo.gif`.

### Fixed

- Fixed `initRoam()` throwing `ReferenceError: on is not defined` by passing `on` from `wireEvents()`.
- Fixed all Roam agent chips turning green when a team channel ran; green dots now track `working.has(a.id)` and actual step `actor`s in `state.liveProgress`.
- Fixed Chromium rendering a solid opaque white backdrop over the dark Saydo UI on `mount: "overlay"` iframes by applying `color-scheme: normal` across `.saydo-ext-overlay`, `SNOW_OVERLAY_PLUGIN_HTML`, and served overlay HTML.

## [0.9.0] - 2026-12-23

### Added

- **Hermes Agent & OpenClaw CLI providers** (`Provider::Hermes`, `Provider::OpenClaw`, `--byoa hermes|openclaw`): one-shot CLI adapters (`hermes chat -Q [-m] [--reasoning] -q` with `HERMES_HOME/bin`, `%LOCALAPPDATA%\hermes\bin`, and `~/.local/bin` discovery; `openclaw agent --agent main --local --json [--model] [--thinking] --message` with JSON envelope and token usage parsing).
- **Apify MCP integration & Server Actor presets**: added **Apify** to **Settings → Integrations** with pre-loaded Actor tools on `https://mcp.apify.com/?tools=...`, one-click **Connect server** buttons for Standby-enabled Server Actors (`https://solutionssmart--<actor>.apify.actor/mcp`), and 6 built-in **Apify & Scraping** Library templates (`apify-scraper` + 5 schema-pinned Goal templates for Google Maps, Website Content Crawler, YouTube Emails, Threads, and Instagram).

### Fixed

- Raised the MCP `tools/call` timeout from `30s` to `180s` (`CALL_TIMEOUT_SECS`) while keeping `tools/list` / probe discovery at `30s`, preventing premature timeouts and duplicate runs on longer remote MCP calls such as Apify Actors.

## [0.8.0] - 2026-12-22

### Added

- **SaydoClaw** (`AgentKind::SaydoClaw`): OpenClaw-style personal autonomous assistant with custom `s-saydoclaw.webp` / `s-claw.webp` mascots, on-demand `.saydo/IDENTITY.md`, `USER.md`, and `HEARTBEAT.md` context loading, and automatic virtual scheduled routines (`heartbeat-md`, `cron: <5-field expr>` first line or hourly by default) gated by Sentinel.
- **Library** templates (`library.rs`, `library` CLI subcommands, and Library modal): reusable **Agent**, **Team**, **Goal**, and **Workflow** templates with built-in presets, custom/imported templates in `library.json`, team member provisioning, paused bundled schedules, quarantined draft skills, secret scrubbing, and provider-pin stripping.
- **Provider health & loopback proxy** (`saydo-gemini/src/health.rs`, `saydo-ui/src/proxy.rs`): per-provider circuit breaker with HTTP 429/5xx and TTFT-stall detection, optional loopback budget/vault proxy with prefix-cache drift headers, and zero-plaintext `saydo://v1/import` deep-link preview (`GET /api/import/preview`).
- **Team Room custom avatar slot**: renders `team-room.webp` in both the sidebar (`28px`) and chat header (`40px`) when embedded, falling back cleanly to the tinted people-icon badge.
- Refreshed `README.md`, `GLOSSARY.md`, `docs/site/`, and all `docs/img/` screenshots & `demo.gif` in the matte obsidian dark theme (including new `saydoclaw.png` and `library.png`).

### Changed

- **Matte obsidian dark-mode & layout polish**: centered shared `820px` chat/composer column, borderless tonal pills, removed bright red composer focus ring, right-aligned user headers above bubbles, `11px` borderless `Receipt` lines, hover-only subtle `Save as skill`/`Save as workflow` actions on substantive replies, matching `gemini-helium · Low` model display format, uniform `40px` single-line sidebar rows (`28px` avatars, `14px` names), `28px` mark / `16.5px` wordmark lockup, `40px` header mascot with unboxed `13px` role subtitle, `76px` single-agent / `52px` single-row Team Room hero mascots, matching `32×32px` top-right icon buttons, even `Chats | Tools | Cell` track, compact `+ Team` / `+ Agent` pills, toned-down `All` and footer model pills, non-underlined Library secondary links, and wider `Sentinel Firewall` node in the Map call graph.
- Replaced `ZeroClaw` wording with `OpenClaw` across UI, backend, and docs, and removed `jj` coupled next to `git` in user-facing copy and docs.

## [0.7.0] - 2026-12-22

### Added

- Embedded **Coder** agent (`AgentKind::Coder`) with its own `s-coder.webp` mascot avatar, **Code** / **Ask** (read-only) / **Debug** / **Review** (read-only) modes in the composer, left icon rail button, `Ctrl+Alt+C` shortcut, `Ctrl+K` command, **+ Add Coder** sidebar row for existing folders, and **Coder** type in **+ Agent**.
- Targeted `fs.edit` action with unique-match enforcement, `Sentinel` write-policy gating, and SHA-256 + unified-diff receipts.
- Lightweight `vcs` tool (`status`, `diff`, `log`, and single-file `restore`) backed by the installed `git` executable (no extra crates), plus a clickable status pill and inline diff/status/log drawer in Coder's bar (`GET /api/vcs`, `vcs` summary on `GET /api/state`).
- Optional folder-level `.saydo/RULES.md` (or `RULES.md`) loaded into the prompt prefix frame with a `RULES.md` indicator in Coder's bar.
- Loop-break steering (after 3 identical tool calls and outputs) and a single verify-after-edit nudge on `TaskSpec::verify_after_edit` (enabled for Coder in `code`/`debug` modes).
- Live Antigravity CLI (`agy models`) discovery on startup and `/api/models`, grouping effort-suffixed families including **Gemini Helium**, **Orchestrator (Neon)**, **Orchestrator (Carbon)**, **Claude Opus 5.5**, and **Claude Sonnet 5.5**.
- Updated `README.md` (with Coder screenshot, footprint, and SEO topics) and `docs/site/` (`index.html`, `guide.html`) with Coder docs and meta keywords.

### Fixed

- Light-mode stopped and restart screens (`.power-screen`) now re-scope to the obsidian shell tokens so headings, text, and the `Reconnect` button remain legible over `#09090b`.

## [0.6.0] - 2026-12-22

### Added

- Nine new model providers (21 backends total): **OpenCode**, **Kilo Code**, **DeepSeek**, **Mistral**, **xAI**, **Vercel AI Gateway**, **NVIDIA NIM** (loads `NVIDIA_API_KEY` on startup and filters out non-chat models), **LM Studio**, and **llama.cpp**.
- **SSE streaming and live status for OpenAI-compatible providers**: responses stream live drafts, show `Connected` and `Reasoning…` status for reasoning models (`reasoning_content`/`reasoning`), keep reasoning text if a model stops before a final answer, and write secret-free `[openai]` timing lines to `.saydo/saydo.log`.
- **Composer `Stop` and `Send now` controls**: a `Stop` button stays reachable in the composer while a turn runs (restoring any queued message back into the input box instead of auto-sending it), and `Send now` on the queued bar and composer (`Ctrl+Enter`) stops the running turn and sends the next message immediately.
- **Live endpoint `Test` button** (`POST /api/providers/{provider}/test`) in **Settings, Models**: checks `/models` and runs a minimal streaming chat probe on OpenAI-compatible endpoints so rejected keys (`401`/`403`), missing models (`404`), and stalled backends are caught upfront.
- Independent optional-key clearing (**Remove saved key** checkbox), custom local URL reset to default, and an amber **No key** indicator when a remote OpenAI-compatible endpoint has no key loaded.

### Changed

- Unified provider metadata behind `ProviderSpec`, `ProviderUiSpec`, and `ProviderCatalog`, removing duplicated JS/HTML provider maps and consolidating API key storage in `provider_keys`.
- Unified endpoint locality pricing (`EndpointLocality` / `is_local_endpoint`) so loopback and private-LAN endpoints price at `$0.00` while remote HTTPS endpoints use standard rates, and fixed fallback token estimation to use a fixed 1,000-token allowance per screenshot instead of base64 byte length.
- Improved `ProviderError::Http` to report timeout, connection, redirect, and stream errors clearly while stripping URL query strings and credentials.

## [0.5.1] - 2026-12-21

### Added

- Multi-page project site in `docs/site/`, published to GitHub Pages by `.github/workflows/pages.yml` at [hayderhekmat.github.io/saydo](https://hayderhekmat.github.io/saydo/).
- Voluntary funding links in `.github/FUNDING.yml`, the **Support Saydo** section of `README.md`, and the project site (GitHub Sponsors and Polar Early Supporter). Saydo remains free, Apache-2.0, and local-first with no license keys, paywalls, or telemetry.
- Optional Azure Artifact Signing step in `.github/workflows/release.yml` (runs when `SIGNING_ENDPOINT` is configured; builds remain unsigned otherwise).

### Changed

- Added the Saydo license and trademark notice to `NOTICE.md` (bundled in the release zip).
- Removed internal docs, ADRs, and ideation run files from the repository and dropped stale references from `CONTRIBUTING.md`.

No changes to the Rust crates or runtime behaviour since `0.5.0`.

## [0.5.0] - 2026-12-21

### Added

- A team can work in another folder: **Works in** in the team dialog. Files, commands, tool settings, the activity log and attachments use that folder. The chat, the members and the model settings stay in the open folder.
- When another team already works in the same folder or git repository, the team dialog offers **Own git worktree** (`<repository>-saydo-<team>`, branch `saydo/<team>`). Nothing is created unless it is ticked.
- **Browse…** in the Folder dialog and the team dialog: a folder picker that lists subfolders and drives and can make a new folder (`GET`/`POST /api/dirs`).
- **Model for this team**: a provider and model every member uses while working in that team, in place of its own.
- The sidebar shows the folder each team and agent works in, and lists teams from other folders that work in the open one under **From other folders**.

### Changed

- The UI opens at `http://saydo.localhost:8787/`. The server accepts any `*.localhost` name, which browsers send to this machine without DNS; `127.0.0.1` still works.

## [0.4.0] - 2026-12-21

### Added
- **Sign in with OpenRouter.** Settings, Models has a **Sign in** button for OpenRouter. It opens OpenRouter's consent page (OAuth with PKCE) and receives a key for the user's account on a one-shot listener on `127.0.0.1`; the key is held in memory like a pasted key and expires after 30 days unless changed on the consent page. Refused when remote access is on.
- **Sign in with ChatGPT.** A new `chatgpt` provider uses the user's ChatGPT plan through OpenAI's flow for open-source apps: **Continue with ChatGPT** on its row, PKCE with a callback on `127.0.0.1`, registration as `dynamic_agent_client` with the issued client id and a host id saved in `%APPDATA%\saydo\chatgpt.json`, tokens in memory, refreshed under one lock, and revoked on **Disconnect**. Requests go to `POST /v1/responses` (`store: false`, `stream: true`); the model list comes from `/v1/models`. The UI shows the one-time plan notice, "Using ChatGPT plan" with **Manage usage**, and OpenAI's usage-limit wording. Receipts show "your plan" for it.
- The Local CLIs section names the sign-in commands for a Claude plan (`claude auth login`) and a ChatGPT plan (`codex login`).
- **Restart** in the UI starts a fresh server on the same address and Cell. The stopped page shows the logo and avatar, reconnects by itself, and on Windows offers a `saydo://` **Start Saydo** link that starts Saydo again.
- Secrets have their own **Vault** tab in Settings.
- The Antigravity CLI lists the Gemini 4 models.
- `fs` search on a file path searches that file, retries ignoring case and says when nothing matched; `fs` read takes `start_line`/`end_line`.

### Fixed
- Six mascots (cloud, cushion, listener, pill, star, voice-full) had black or dark grey hands, feet or headphones that disappeared on the dark theme. Those parts now use a lighter shade of each mascot's own colour. The helper's dark grey hat is now orange.
- **Quit** and **Restart** tell the browser to drop its cached files for Saydo (`Clear-Site-Data: "cache"`), and mascot images are revalidated on every load (`Cache-Control: no-cache`), so a new build's images show without a hard refresh. A server stopped with Ctrl+C cannot do this.

## [0.3.0] - 2026-12-21

### Added
- **Allow once.** A command of a known destructive form (`rm`, `del`, `Remove-Item`, `git push --force`, `git reset --hard`, `git clean`, `git branch -D`, `git checkout --`, `git restore`, `git stash drop`, `taskkill`, `shutdown`, `format` and the like, a `git -c` or `--exec-path` override, and any of these named in a command line given to `cmd`, `powershell`, `pwsh`, `bash` or `sh`) no longer runs just because its program is on the allow list. In the UI the turn holds it and shows a card under the working row with **Allow once** and **Decline**; nothing an agent says or writes answers it, Stop answers no, and the receipt of an allowed call records `consent: allowed_once` with the form. Allowing `git` covers `git push`, not `git push --force`; a prefix that names the form (`git push --force` itself) still lets it run without asking. On the command line and in Routines, where nobody can answer, the command is refused and the refusal names the prefix to allow under Settings, Safety.

### Changed
- After the wake word, voice mode plays a short tone and waits for the request; repeating the name or a greeting ("Saydo, Saydo", "hey Saydo") is not sent as the request.
- The wake word is matched by sound, not spelling: the recognizer's "say do", "say to", "Saito" or "Seido" wakes voice mode, and so does anything one letter away from the word you set.
- A line in a message, a file or a command's output that reads as one of the prompt's own section tags (`[SYSTEM]`, `[USER]`, `[SAYDO_TOOL_PROTOCOL]`) is escaped before it reaches a local CLI, so a document cannot open a section of its own.
- The `memory` tool refuses to remember a fact that carries a password, key or token (a known key prefix, a private key, `password:` or `token=` with a value, or a secret registered with Saydo).

## [0.2.1] - 2026-12-20

### Added
- `saydo ui --background`, also used when `saydo.exe` is double-clicked: the server runs with no console window and writes its log to `.saydo/saydo.log` in the work folder, and the window it was started from closes once the UI answers. Starting it again while it runs only opens the browser. A failed start keeps the window open and shows the log.
- **Quit Saydo**, a power button at the foot of the icon rail, stops the server.

## [0.2.0] - 2026-12-20

### Changed
- **Renamed to Saydo.** The program is `saydo.exe` (crates `saydo-*`), each work folder keeps its data in `.saydo/` and `saydo.json`, environment variables start with `SAYDO_`, and the tool fence agents write is `saydo_tool`.
- New look: an obsidian shell with floating white cards (dark cards in the dark theme), Signal Red for the brand and a darker red for filled primary buttons, Inter and JetBrains Mono bundled, and the Saydo mark in the page, the favicon and the desktop overlay.
- The sidebar has an icon rail with five views wired to existing panels and a settings button at its foot. The views are Team Room, Plans & Approvals (with a count of plans waiting), Audit Log, MCP Servers and Routing & Costs. A voice row shows the voice session state, and agents are grouped as co-workers and advisors.
- Agent avatars use role mascots ("S" characters, twelve roles matched from the agent role, id and name). The collapsed room activity strip, and an avatar whose image is missing, show a flat "S" badge in the role colour.
- The composer has a flat hairline border, one height for its toolbar chips and one for the mic and Send, check chips with a drawn box, a paperclip on Attach, and mention chips with a dot in each agent's colour. The model name uses the free width and shortens only when the row runs out of space.
- The chat header fits on one row with the audit pill beside the title. Room activity lists the agents in one balanced row, shows a quiet dot for idle agents, says "All idle" when nothing runs, and hides the summary badges while open.
- Thin dark scrollbars on the obsidian shell, dark status tints in the menu, a two-line menu footer, and Jump to latest at the right edge so it no longer covers the last receipt. Plan first and Second opinion are icon toggle pills. The side panel lists use hairline dividers, count co-workers and advisors separately, and show the voice card only while voice is on.
- Quieter shell: plush mascots appear only as agent avatars. Menu rows show the agent name alone, with the role and last message in the tooltip. The tagline is gone, and the voice hint shows only while the wake word is on. Dated Claude model ids show a short name such as "Haiku 4.5" in the model menu and in receipts, with the full id in the tooltip.
- The Map tab uses calm data colours: slate, emerald and blue for the token bars, neutral boxes and edges in Who called what, with red only for the hovered or selected box and for errors. Models show short names in the graph and the By model table, with the full id in the tooltip. Call counts sit on small pills.
- Mascots show in the open room activity and in sub-agent rows; only the collapsed strip keeps flat badges, with the Researcher and Advisor tones moved apart. The Advisor header drops the repeated "Advisor ·" and its starters lose the trailing colon.
- Each agent is told its own name and scope, so an agent no longer calls itself Saydo. The default SOUL.md is a short plain-language style guide, the seeded MEMORY.md and USER.md are neutral, and the default agents have plain role descriptions. The Notes tab names each file with its purpose and its text boxes resize vertically only. Demo-mode replies name the agent instead of echoing the request.
- The icon picker in the agent dialog now offers the mascots. **Auto** keeps the match from the agent role; any other choice pins that mascot. Co-workers with no more specific role match rotate among the alternate mascots.

## [0.1.0] - 2026-12-19

First release, with a prebuilt Windows program.

### Agents and teams
- A team of agents in one folder: co-workers that read, write and run allowed commands, advisors that only read, and a team room where several agents answer one request side by side.
- **Plan first**: agents look around read-only and propose a plan; nothing changes until you approve it. **Second opinion** has an advisor review an answer.
- Agents and teams can be created, edited and removed from the UI, and by the agents themselves through the `agents` and `teams` tools.

### Models
- Eleven backends, mixed per agent: the Gemini API, Anthropic, OpenAI, OpenRouter, Ollama, OpenAI-compatible servers, and the local CLIs `agy`, `gemini`, `claude`, `codex` or a custom one. Model and effort can be pinned per agent.
- Cheapest model first, an advisor consult instead of escalation, a stable prompt prefix for caching, and a spending limit checked before every model call.

### Voice and desktop
- A hands-free voice agent: auto-send after a pause, spoken replies, barge-in, a wake word and a cursor orb.
- Desktop computer use in three steps of trust (Observe, Dry run, Live control), quick commands such as "pause the video", double `Esc` to disarm, and an input lease so several agents never mix their mouse and keyboard input.

### Proof and safety
- A receipt for every reply (model, cost, steps, exit codes, SHA-256 before and after and the exact diff of each file written) and a hash-chained activity log you can verify.
- A path jail around the folder, a command allow list, secrets kept out of the model with `{{SECRET:name}}`, and write protection on the agents' own rules.
- Security CI: `cargo audit` and `gitleaks` on every push and every week, with the results written into the README.

### Integrations
- MCP servers (ready-made apps or your own), ready-made skills and **Save as skill**, routines on a schedule, and the code graph through `codebase-memory-mcp`.

### UI
- The Instrument design, with a menu split into Chats, Tools and Cell views, live steps, Stop, a message queue and an activity map.


