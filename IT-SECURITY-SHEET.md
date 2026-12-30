# Saydo IT & Datenschutz Security Sheet

One-page technical summary for IT security, compliance, and Datenschutz reviewers evaluating **Saydo** (Apache-2.0, single Rust binary, no cloud backend). Every statement below links to the implementing source file or repository policy.

---

## 1. Network & data flow

- **Zero telemetry, accounts, or cookies:** Saydo has no telemetry, analytics, crash reporting, login server, or remote license check ([`crates/saydo-ui/src/doctor.rs`](crates/saydo-ui/src/doctor.rs), `TELEMETRY_STATEMENT` / `saydo doctor --privacy`). Web UI fonts are bundled and served locally ([`crates/saydo-ui/assets/fonts/`](crates/saydo-ui/assets/fonts/), [`NOTICE.md`](NOTICE.md)).
- **Default local-only UI listener:** `saydo ui` binds to `127.0.0.1:8787` and enforces fail-closed `Host`/`Origin` checks in [`guard_access`](crates/saydo-ui/src/server.rs). Non-loopback binding is refused unless `SAYDO_UI_ALLOW_REMOTE=1`, `SAYDO_UI_HOSTS`, and a `SAYDO_UI_TOKEN` (minimum 16 characters) are explicitly set ([`crates/saydo-ui/src/server.rs`](crates/saydo-ui/src/server.rs)); remote mode is plain HTTP and should sit behind a TLS proxy ([`README.md#known-limits`](README.md#known-limits)).
- **When external endpoints are contacted:** Only on explicit user action or operator configuration:
  - **Model providers:** Cloud APIs (`Gemini`, `Anthropic`, `OpenAI`, etc.) are contacted only when configured by the user ([`crates/saydo-gemini/src/catalog.rs`](crates/saydo-gemini/src/catalog.rs), [`adapter.rs`](crates/saydo-gemini/src/adapter.rs), [`anthropic.rs`](crates/saydo-gemini/src/anthropic.rs), [`openai.rs`](crates/saydo-gemini/src/openai.rs)). Local servers (`Ollama`, `LM Studio`, `llama.cpp`), local CLIs/ACP agents ([`crates/saydo-gemini/src/byoa.rs`](crates/saydo-gemini/src/byoa.rs)), and demo mode make zero external provider calls.
  - **Optional integrations:** Operator-configured HTTP MCP servers ([`crates/saydo-tools/src/mcp_tool.rs`](crates/saydo-tools/src/mcp_tool.rs)) and outbound webhooks ([`crates/saydo-tools/src/webhook_tool.rs`](crates/saydo-tools/src/webhook_tool.rs)). Run `saydo doctor --privacy --dir <folder>` to list all configured endpoint origins and local `.saydo/` files ([`crates/saydo-ui/src/doctor.rs`](crates/saydo-ui/src/doctor.rs)).
  - **Browser voice mode (Windows):** Uses the browser's speech API (Edge/Chrome), which may send speech audio to the browser vendor ([`SECURITY.md`](SECURITY.md), [`README.md#known-limits`](README.md#known-limits)).
- **DNS rebinding defense:** Outbound provider probes, proxy forwarding, HTTP MCP, and webhooks use connect-time `SafeDnsResolver` and `validate_endpoint_host` to block link-local/metadata/unspecified targets and public-domain rebinds to private/loopback IPs ([`crates/saydo-gemini/src/catalog.rs`](crates/saydo-gemini/src/catalog.rs)).

---

## 2. Secrets handling

- **Memory-only surrogate vault:** API keys and secrets are kept in memory in [`SecretVault`](crates/saydo-sentinel/src/vault.rs) and exposed to models only as `{{SECRET:<handle>}}` placeholders. Resolution is fail-closed per `(tool, target)` — an empty target list denies all resolution (`resolve_placeholders`, formally proven in [`crates/saydo-sentinel/src/proofs.rs`](crates/saydo-sentinel/src/proofs.rs)).
- **Zeroization on drop:** Stored secret buffers use [`SecretBytes`](crates/saydo-sentinel/src/vault.rs), which overwrites every byte with zeroes and calls `std::hint::black_box` on `Drop` (zero `unsafe` code) and prints `[REDACTED]` in `Debug` output.
- **Output scrubbing:** Registered secret values are scrubbed from tool outputs, receipts, chat logs, and ledger payloads via [`SecretVault::scrub`](crates/saydo-sentinel/src/vault.rs) and [`Sentinel::scrub_observation`](crates/saydo-sentinel/src/guard.rs).
- **Privilege separation:** Tool calls use HMAC-SHA256 sequence-bound `OrderedCommands` ([`crates/saydo-sentinel/src/command_pipe.rs`](crates/saydo-sentinel/src/command_pipe.rs)) and the zero-secret `saydo __privsep-tools` worker ([`crates/saydo-cli/tests/privsep_tools.rs`](crates/saydo-cli/tests/privsep_tools.rs)).

---

## 3. Sandboxing per OS & known limits

- **Workspace path jail:** [`SentinelPolicy`](crates/saydo-sentinel/src/policy.rs) enforces deny-by-default canonicalized path checks, blocking `..` traversal, symlinks escaping the folder, and agent writes to protected paths (`saydo.json`, `.saydo/`, `.git/`, installed `skills/`).
- **Default-on OS sandbox (`rightkit-sandbox`):** [`ShellTool`](crates/saydo-tools/src/shell_tool.rs) confines allowlisted child commands to the workspace folder with `NetworkPolicy::Deny`, optional per-agent `allowed_write_globs`, and process-tree kill on timeout (`workspace_sandbox_policy`):
  - **Windows:** AppContainer + kill-on-close Job Object (primary tested on Windows 11 x64).
  - **Linux:** Landlock filesystem rules + `SeccompMode::NetworkOnly` (tested headless on Ubuntu 24.04).
  - **macOS:** Seatbelt profile (cross-compiled in CI; untested on hardware).
- **Live confinement check:** `saydo canary --dir <folder>` runs three active escape probes (outside-workspace read, outside-workspace write, outbound network egress) inside the real sandbox policy ([`crates/saydo-tools/src/canary.rs`](crates/saydo-tools/src/canary.rs)).
- **Known limits** ([`README.md#known-limits`](README.md#known-limits), [`SECURITY.md`](SECURITY.md)):
  - OS sandboxing can be disabled per folder (`"os_sandbox": false` in `saydo.json`).
  - Windows ARM64 and macOS ARM64 binaries are built in CI and untested on hardware.
  - Allowlisting a general shell or interpreter prefix (e.g., `powershell`, `python`) permits arbitrary actions within the workspace sandbox; the interactive chat **Terminal** runs one-shot commands with your local user permissions.
  - Approved `widget`/`panel` UI plugins run with `allow-scripts allow-same-origin`; only approve trusted plugin code.
  - Saydo does not defend against an attacker who already controls your OS user account.

---

## 4. Loopback safety proxy (`saydo proxy`)

- **Strictly loopback-only:** [`serve_proxy`](crates/saydo-ui/src/proxy.rs) rejects non-loopback bind hosts (`is_loopback_host`). Every route passes through [`verify_local_request`](crates/saydo-ui/src/proxy.rs), rejecting `X-Forwarded-For`/`Forwarded`, non-loopback `Origin`, and missing or non-loopback `Host` headers (`403 local_only`).
- **No root CA certificate required:** External coding CLIs point `ANTHROPIC_BASE_URL`, `OPENAI_BASE_URL`, or `GEMINI_API_BASE_URL` at `http://127.0.0.1:8788`. Saydo never installs a root CA, performs TLS MITM, or proxies HTTP `CONNECT` / WebSockets ([`crates/saydo-ui/src/proxy.rs`](crates/saydo-ui/src/proxy.rs), [`README.md#known-limits`](README.md#known-limits)).
- **Guards & offline verification:** Outbound DLP scanning (`scan_outbound_payload`), inbound JSON/SSE tool-call inspection (`inspect_json_response`, `inspect_sse_response` in [`crates/saydo-ui/src/proxy_guard.rs`](crates/saydo-ui/src/proxy_guard.rs)), hard byte/request `EgressQuota`, and `--pin-host` upstream pinning. Reproducible offline without API keys via `cargo test -p saydo-ui --test proxy_benchmark -- --nocapture` ([`crates/saydo-ui/tests/proxy_benchmark.rs`](crates/saydo-ui/tests/proxy_benchmark.rs)). Static rules can be bypassed by obfuscated scripts ([`README.md#known-limits`](README.md#known-limits)).

---

## 5. Audit & undo

- **Hash-chained ledger:** Every agent action, denial, and proxy block is appended to `.saydo/ledger.jsonl` with monotonic `seq`, `prev_hash`, and SHA-256 `hash`, verifiable with `saydo ledger verify --dir <folder>` ([`crates/saydo-core/src/ledger.rs`](crates/saydo-core/src/ledger.rs)).
- **External tip checkpoint:** `EventLedger` saves `{ seq, hash }` outside the workspace under `%APPDATA%\saydo\ledger-checkpoints\` (Windows) or `~/.config/saydo/ledger-checkpoints/` (Linux/macOS) to detect end-truncation or chain rewrites (`default_checkpoint_dir` in [`crates/saydo-core/src/ledger.rs`](crates/saydo-core/src/ledger.rs)). Limit: checkpoints are unkeyed under the same user profile, skipped for OS temp directories, and concurrent writers to the same `--dir` are unsupported ([`README.md#known-limits`](README.md#known-limits)).
- **SHA-256 receipts & revert:** File writes record `before_sha256` and `after_sha256` and save pre-edit content under `.saydo/blobs/<before_sha256>` ([`crates/saydo-tools/src/fs_tool.rs`](crates/saydo-tools/src/fs_tool.rs)). [`post_receipt_revert`](crates/saydo-ui/src/server.rs) verifies the current file still matches `after_sha256` (`409 Conflict` otherwise), restores the blob or deletes newly created files, and logs `receipt.revert`.

---

## 6. Supply chain

- **Memory safety & formal checks:** Workspace-wide `unsafe_code = "forbid"` ([`Cargo.toml`](Cargo.toml)), 5 Kani formal proofs on `saydo-sentinel` ([`crates/saydo-sentinel/src/proofs.rs`](crates/saydo-sentinel/src/proofs.rs)), and CodeQL static analysis ([`.github/workflows/codeql.yml`](.github/workflows/codeql.yml)).
- **Dependency & secret hygiene:** `cargo audit` (RustSec), `cargo deny check` enforcing advisories, permissive licenses, duplicate warnings, and crates.io-only sources ([`deny.toml`](deny.toml)), `gitleaks` full-history secret scanning ([`.github/workflows/security.yml`](.github/workflows/security.yml)), OpenSSF Scorecard ([`.github/workflows/scorecard.yml`](.github/workflows/scorecard.yml)), and weekly Dependabot updates for `cargo` and `github-actions` ([`.github/dependabot.yml`](.github/dependabot.yml)).
- **Release build transparency:** Tagged releases are built exclusively on GitHub Actions runners with `cargo-auditable` (embedding dependency metadata inside each binary), a CycloneDX 1.5 JSON SBOM (`saydo-<tag>-sbom.cdx.json`), combined `SHA256SUMS.txt`, and SLSA build provenance attestations via `actions/attest-build-provenance` ([`.github/workflows/release.yml`](.github/workflows/release.yml)).

---

## 7. Unsigned binary note & verification

Prebuilt binaries are currently **not code-signed** (Windows SmartScreen and macOS Gatekeeper may warn on first run; Authenticode signing hooks in [`.github/workflows/release.yml`](.github/workflows/release.yml) remain inactive until signing credentials are configured). Before running a downloaded release artifact, verify both its SHA-256 digest and its GitHub Actions build provenance:

```bash
# 1. Verify SHA-256 checksum against SHA256SUMS.txt from the GitHub release
sha256sum -c SHA256SUMS.txt --ignore-missing        # Linux (PowerShell: Get-FileHash; macOS: shasum -a 256 -c)

# 2. Verify SLSA build provenance attestation (requires GitHub CLI)
gh attestation verify <file> --repo HayderHekmat/saydo
```

---

## 8. Reporting vulnerabilities

Do **not** open a public issue or pull request for security bugs. Report privately via [GitHub Security Advisories](https://github.com/HayderHekmat/saydo/security/advisories/new). Target initial acknowledgment is within **3 business days** (no later than **14 calendar days**). Full scope, out-of-scope limits, and coordinated disclosure policy are in [`SECURITY.md`](SECURITY.md).
