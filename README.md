<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/saydo-logo-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/saydo-logo-light.svg" />
    <img src="docs/assets/saydo-logo-light.svg" alt="Saydo" width="280" height="86" />
  </picture>
</p>

<h3 align="center">Say it, approve it, done.</h3>

<p align="center">
  Safe, local-first AI agent harness in Rust for Windows, Linux &amp; macOS.<br />
  OS-sandboxed agents inside one folder, plan-first approval, SHA-256 receipts, and a zero-CA loopback safety proxy.
</p>

<p align="center">
  <a href="https://github.com/HayderHekmat/saydo/releases/latest"><strong>Download v0.18.2</strong></a> &nbsp;·&nbsp;
  <a href="https://hayderhekmat.github.io/saydo/"><strong>Website &amp; Docs</strong></a> &nbsp;·&nbsp;
  <a href="#quick-start"><strong>Quick start</strong></a> &nbsp;·&nbsp;
  <a href="#safety"><strong>Security</strong></a> &nbsp;·&nbsp;
  <a href="IT-SECURITY-SHEET.md"><strong>IT Security Sheet</strong></a> &nbsp;·&nbsp;
  <a href="#benchmarks"><strong>Benchmarks</strong></a>
</p>

<p align="center">
  <a href="https://github.com/HayderHekmat/saydo/actions/workflows/security.yml"><img src="https://github.com/HayderHekmat/saydo/actions/workflows/security.yml/badge.svg" alt="Security CI" /></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/HayderHekmat/saydo"><img src="https://api.scorecard.dev/projects/github.com/HayderHekmat/saydo/badge" alt="OpenSSF Scorecard" /></a>
  <a href="https://www.bestpractices.dev/projects/19095"><img src="https://www.bestpractices.dev/projects/19095/badge" alt="OpenSSF Best Practices" /></a>
  <img src="https://img.shields.io/badge/proxy%20safety-32%2F32%20TPR%20%C2%B7%200%25%20FPR-4ADE80?style=flat&amp;labelColor=09090B" alt="Proxy safety: 32/32 adversarial caught, 0% false positives" />
  <img src="https://img.shields.io/badge/Kani%20proofs-5%2F5%20verified-4ADE80?style=flat&amp;labelColor=09090B" alt="5/5 Kani formal proofs verified" />
  <img src="https://img.shields.io/badge/UTP-32%2F32%20solved%20%C2%B7%20%E2%88%9228%25%20cost%20in%20heavy%20chat-4ADE80?style=flat&amp;labelColor=09090B" alt="UTP: 32/32 solved, -28% cost in heavy chat" />
  <img src="https://img.shields.io/badge/Rust-2024%20%C2%B7%20forbid(unsafe)-09090B?style=flat&amp;logo=rust&amp;logoColor=white" alt="Written in Rust 2024 with unsafe forbidden" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-09090B?style=flat" alt="License: Apache-2.0" /></a>
  <img src="https://img.shields.io/badge/OS-Windows%20%C2%B7%20Linux%20%C2%B7%20macOS-09090B?style=flat" alt="Windows, Linux, and macOS" />
</p>

<br />

<p align="center">
  <img src="docs/img/demo.gif" alt="Saydo demo mode: switching between Chats, Tools and Workspace, two agents answering side by side in Team Room, and Verifier proposing a plan that is approved with a SHA-256 receipt and diff" width="960" />
</p>

<p align="center">
  <sub>One single binary (<code>saydo.exe</code> / <code>saydo</code>). Zero unsafe Rust. No Docker, Node.js, or installer required. 30 model &amp; CLI backends.</sub>
</p>

---

## Why Saydo

Most coding agents edit files first and leave you reading chat logs to figure out what changed. Saydo runs a sandboxed team of agents inside one folder you choose, keeps secrets out of model context, refuses to modify anything until you approve a plan, and records a verifiable receipt for every reply.

| | Typical agent tools | Saydo |
| :--- | :--- | :--- |
| **Changes** | Edit immediately; review after | **Plan first** — read-only exploration until you approve |
| **Proof &amp; undo** | Chat transcript | **SHA-256 receipts**, exact diff, one-click **Revert**, hash-chained `.saydo/ledger.jsonl` |
| **Isolation** | Full user permissions | **Default-on OS sandbox** (AppContainer, Landlock/seccomp, Seatbelt) + path jail |
| **Taint tracking** | Most harnesses: none or in-memory only | **Durable per-cell taint** (`.saydo/taint.json`, `untrusted` / `secret` labels, fail-closed, ledger-audited; default `log-only` for staged rollout, `block` opt-in) |
| **Secrets** | Env vars the agent can read | Memory-only vault (`{{SECRET:name}}`), zeroized on drop, scrubbed from output |
| **Cost control** | One model, surprise bill | Tier ladder + advisor consult + hard spending limit + **UTP v0.2** references |
| **Models** | Single vendor | **30 backends** mixed per agent: APIs, local servers, CLIs, and 7 ACP coding agents |
| **External CLIs** | Unprotected egress | **`saydo proxy`** zero-CA loopback DLP &amp; tool-call firewall (`32/32 TPR · 0% FPR`) |
| **Footprint** | Node, Electron, or Docker | **One Rust binary** (`#![forbid(unsafe_code)]`), ~5.4 MB release on Windows 11 |

> Read the full visual documentation at **[hayderhekmat.github.io/saydo](https://hayderhekmat.github.io/saydo/)** — including [Agents &amp; Teams](https://hayderhekmat.github.io/saydo/teams.html), [Security &amp; Sandbox](https://hayderhekmat.github.io/saydo/security.html), [UTP Protocol](https://hayderhekmat.github.io/saydo/utp.html), [Benchmarks](https://hayderhekmat.github.io/saydo/benchmarks.html), [Models &amp; ACP](https://hayderhekmat.github.io/saydo/models.html), and [Comparisons](https://hayderhekmat.github.io/saydo/compare.html).

---

## Install

Download a prebuilt binary from the [latest release](https://github.com/HayderHekmat/saydo/releases/latest) (each release includes `LICENSE`, `NOTICE.md`, `SHA256SUMS.txt`, a CycloneDX SBOM `saydo-<tag>-sbom.cdx.json`, `cargo-auditable` dependency metadata embedded in each binary, and GitHub build provenance attestations).

| Platform | Archive | Status |
| :--- | :--- | :--- |
| **Windows x64** | `saydo.exe` · `saydo-<tag>-windows-x64.zip` | Primary tested platform (includes **Saydo voice** &amp; cursor orb) |
| **Windows ARM64** | `saydo-<tag>-windows-arm64.zip` | Built natively on `windows-11-arm`; untested on hardware |
| **Linux x64** | `saydo-<tag>-linux-x64.tar.gz` | Tested headless on Ubuntu 24.04; core harness &amp; proxy |
| **macOS ARM64** | `saydo-<tag>-macos-arm64.tar.gz` | Cross-compiled for Apple Silicon; untested on hardware |

<details open>
<summary><strong>Windows (PowerShell)</strong></summary>

```powershell
# Verify checksum against SHA256SUMS.txt from the release
(Get-FileHash .\saydo.exe -Algorithm SHA256).Hash.ToLower()

# Launch in background pointing at a project folder (or just double-click saydo.exe)
.\saydo.exe ui --background --dir C:\path\to\your-project
```

<sub>Unsigned binary: if SmartScreen prompts after verifying the hash, pick <strong>More info</strong> → <strong>Run anyway</strong>. On Windows, starting Saydo also registers <code>saydo://</code> under <code>HKCU\Software\Classes\saydo</code> (no admin) so the stopped page's <strong>Start Saydo</strong> button can relaunch it.</sub>

</details>

<details>
<summary><strong>Linux (x64) &amp; macOS (ARM64)</strong></summary>

```bash
# Linux x64
sha256sum -c SHA256SUMS.txt --ignore-missing
tar -xzf saydo-*-linux-x64.tar.gz
./saydo ui --dir /path/to/your-project

# macOS ARM64 (clear Gatekeeper quarantine after checking the hash)
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
tar -xzf saydo-*-macos-arm64.tar.gz
xattr -d com.apple.quarantine ./saydo
./saydo ui --dir /path/to/your-project
```

<sub>Linux runtime requires <code>libgbm</code>, <code>libwayland-client</code>, <code>libxcb</code>, and <code>libdrm</code>. An optional Docker Sandboxes kit is in <a href="sbx-kit/README.md"><code>sbx-kit/saydo/</code></a>.</sub>

</details>

<details>
<summary><strong>Verify build provenance &amp; SBOM</strong></summary>

Every release archive, bare Windows binary, and CycloneDX SBOM (`saydo-<tag>-sbom.cdx.json`) is hashed in `SHA256SUMS.txt` and attested by GitHub Actions using `actions/attest-build-provenance`. Release binaries are built with `cargo-auditable` so dependency metadata is embedded inside the binary itself.

```bash
# Verify SLSA build provenance against this repository (requires GitHub CLI)
gh attestation verify <file> --repo HayderHekmat/saydo
```

</details>

<details>
<summary><strong>Build from source (Rust 2024, tested on 1.98)</strong></summary>

```bash
git clone https://github.com/HayderHekmat/saydo.git
cd saydo
cargo build --release --locked -p saydo-cli
```

<sub>On Linux, install build deps first: <code>sudo apt-get install build-essential pkg-config libwayland-dev libpipewire-0.3-dev libegl-dev libgbm-dev libclang-dev</code>. Tested headless on Ubuntu 24.04 (WSL2): 159 workspace tests passed, ~12 MB idle RAM, ~22 MB binary.</sub>

</details>

## Quick start

1. **Launch:** Run `saydo ui --dir ./my-project`. Saydo opens `http://saydo.localhost:8787/` (or `http://127.0.0.1:8787`). No API key is needed to explore **demo mode**.
2. **Try Plan first:** Open **Verifier**, tick **Plan first**, send a prompt, review the read-only plan card, click **Approve &amp; run**, and inspect the **Receipt**.
3. **Connect a model:** Click the model chip (`Ctrl+Shift+M`) or open **Settings → Models**. Paste an API key (kept in memory only), sign in with **OpenRouter** or **ChatGPT plan**, point at a local server (`Ollama`, `LM Studio`, `llama.cpp`), or auto-detect installed local CLIs (`agy`, `gemini`, `claude`, `codex`, `hermes`, `openclaw`).
4. **Allow commands:** Under **Settings → Safety**, add allowed prefixes or click a preset (**+ Rust checks**, **+ Node checks**, **+ Python checks**, **+ Git read-only**). Destructive forms pause for **Allow once**.
5. **Run real work:** Chat 1:1 with **Coder** (`Ctrl+Alt+C`), **SaydoClaw**, or mention multiple agents with `@name` / `@all` in **Team Room**. Press **Stop** anytime.

---

## Key Features

### Multi-agent workspace, Team Room &amp; A2UI v1.0
Mention several agents with `@name` or `@all` to get parallel answers side by side, each with live step streaming, a **Second opinion** advisor review, and independent per-chat **Works in** folders (with optional **Own git worktree**). Switch between **Obsidian Workbench** and **Studio** layouts, five high-contrast theme palettes, and **Saydo Bot (Animated SVG)**, **Saydo Clay (3D matte)**, or **Plush** avatars.

<p align="center">
  <img src="docs/img/team-room.png" alt="Saydo Team Room in the browser showing sidebar navigation, agent roster, live activity status, and message composer" width="900" />
</p>

### Plan first, SHA-256 receipts &amp; one-click revert

<table>
<tr>
<td width="50%">
<img src="docs/img/plan.png" alt="Saydo plan card waiting for human approval with Approve &amp; run, Edit plan, and Reject buttons" width="100%" />
<br /><sub><strong>Plan first:</strong> Read-only inspection until you click <strong>Approve &amp; run</strong>, <strong>Edit plan</strong>, or <strong>Decline</strong>.</sub>
</td>
<td width="50%">
<img src="docs/img/receipt.png" alt="Saydo receipt card showing SHA-256 hashes before and after, exact diff, command exit code, and Revert button" width="100%" />
<br /><sub><strong>Verifiable receipts:</strong> SHA-256 before/after, exact diff, exit codes, and one-click <strong>Revert</strong> (sample data shown).</sub>
</td>
</tr>
</table>

### Embedded Coder &amp; SaydoClaw

<table>
<tr>
<td width="50%">
<img src="docs/img/coder.jpg" alt="Embedded Coder agent with Code, Ask, Debug, and Review modes, git status pill, and RULES.md indicator" width="100%" />
<br /><sub><strong>Embedded Coder (<code>Ctrl+Alt+C</code>):</strong> <code>Code</code>, <code>Ask</code>, <code>Debug</code>, and <code>Review</code> modes, CRLF-safe <code>fs.edit</code>, inline <code>git</code> status/diff/log, <code>RULES.md</code>, and a live-streamed docked <strong>Terminal</strong>.</sub>
</td>
<td width="50%">
<img src="docs/img/saydoclaw.png" alt="SaydoClaw personal autonomous assistant showing concise workspace and heartbeat summary" width="100%" />
<br /><sub><strong>SaydoClaw:</strong> OpenClaw-style workspace assistant loading optional <code>IDENTITY.md</code>, <code>USER.md</code>, and <code>HEARTBEAT.md</code> (auto-turned into a Sentinel-gated virtual cron routine).</sub>
</td>
</tr>
</table>

### Roam whiteboard, Live UI Plugins &amp; Library

<table>
<tr>
<td width="50%">
<img src="docs/img/roam-demo.gif" alt="Roam shared whiteboard progressive multi-agent diagram drawing, CodeBurn sidebar plugin, and transparent Snow Overlay" width="100%" />
<br /><sub><strong>Roam &amp; live plugins:</strong> Sketch diagrams together on <code>.saydo/board.json</code> (with <strong>Ask Team to Draw</strong> &amp; <strong>Call Roam</strong>), then approve and mount live plugins like <strong>CodeBurn</strong>, <strong>ProxyWatch</strong>, <strong>UI Canvas</strong>, and <strong>Snow Overlay</strong>.</sub>
</td>
<td width="50%">
<img src="docs/img/library.png" alt="Saydo Library modal displaying reusable agent, team, goal, workflow, and plugin templates" width="100%" />
<br /><sub><strong>Library templates:</strong> 33 built-in agent, team, goal, workflow &amp; plugin templates — including <strong>Automation</strong> (<code>SaydoN8n</code>, <code>SaydoZ</code>, <code>Lead Team</code>) and <strong>Apify &amp; Scraping</strong> presets.</sub>
</td>
</tr>
</table>

<p align="center">
  <img src="docs/img/plugins-live.png" alt="Live Saydo Team Room with transparent Snow Overlay and docked CodeBurn cost tracker displaying sample ledger entries" width="900" />
  <br /><sub>Four plugin mount targets: <code>panel</code>, <code>sidebar</code>, <code>widget</code>, and <code>overlay</code> — plus <strong>A2UI v1.0</strong> declarative surfaces, isolated container computer cards, inbound email relay, ordered <code>backup_models</code> failover, typed workflow schemas, ghost-text suggestions, and LRU memory archiving. Every agent-authored plugin requires explicit human approval before running.</sub>
</p>

### MCP integrations &amp; webhooks
Connect built-in presets (**Apify** + Standby Server Actors, **Zapier**, **n8n**, Context7, DeepWiki, Microsoft Learn, AWS Knowledge, Cloudflare Docs, Exa, Firecrawl, Hugging Face, GitHub) or any local/HTTP MCP server — plus outbound/inbound HMAC-signed webhooks for **Make**, **Zapier**, **n8n**, or custom apps. Saydo also runs as a Sentinel-gated MCP server (`saydo mcp serve`).

<table>
<tr>
<td width="50%">
<img src="docs/img/apify-integrations.png" alt="Settings Integrations filtered to Apify showing 5 expandable Actor templates" width="100%" />
<br /><sub><strong>Settings → Integrations (Apify):</strong> One-click Standby Actor server connections and templates.</sub>
</td>
<td width="50%">
<img src="docs/img/apify-library.png" alt="Library filtered to Apify showing Apify Scraper agent and 5 schema-pinned goal templates" width="100%" />
<br /><sub><strong>Library (Apify &amp; Scraping):</strong> <code>Apify Scraper</code> agent plus 5 schema-pinned goal templates.</sub>
</td>
</tr>
</table>

---

## Supported models and local CLIs

Mix any of Saydo's **30 backends** per agent inside one team. Prompt caching and the cost-saving tier ladder are tuned for Gemini 4; demo mode works offline with no key.

| Category | Count | Backends |
| :--- | :---: | :--- |
| **Cloud APIs &amp; plans** | 12 | `Gemini API` · `Anthropic (Claude)` · `OpenAI` · `ChatGPT plan (OAuth)` · `OpenRouter` · `OpenCode` · `Kilo Code` · `DeepSeek` · `Mistral` · `xAI` · `Vercel AI Gateway` · `NVIDIA NIM` |
| **Local servers** | 4 | `Ollama` · `LM Studio` · `llama.cpp` · `OpenAI-compatible` (vLLM, proxies) |
| **Local CLIs** | 7 | `Antigravity (agy)` · `Gemini CLI (gemini)` · `Claude Code (claude)` · `Codex CLI (codex)` · `Hermes Agent (hermes)` · `OpenClaw (openclaw)` · `Custom CLI` |
| **ACP coding agents** | 7 | `Pi (pi-acp)` · `Claude Agent (claude-agent-acp)` · `Cline (cline --acp)` · `Bob (bob acp)` · `Kilo CLI (kilo acp)` · `Cursor (cursor-agent acp)` · `OpenCode CLI (opencode acp)` |

<details>
<summary><strong>Provider, model and effort per agent</strong></summary>

<a id="provider-model-and-effort-per-agent"></a>

| Setting | Automatic | Pinned |
| :--- | :--- | :--- |
| **Provider** | Folder's main model (from model chip) | Any of the 30 backends above. Wins over main model (except demo mode). Only you can set a provider. |
| **Model id** | Tier's Gemini 4 model (steps up automatically) | Sent as given across turns; steering notes and advisor still follow the tier. |
| **Effort** | Follows tier (`low`, `medium`, `high`) | Pinned per turn where supported (`Ctrl+Shift+E` cycles levels). |

- A team can override all members via **Model for this team** for turns inside that team only.
- CLI flags: `claude` (`--model`, `--effort`), `codex` (`--model`, `-c model_reasoning_effort=`), `hermes` (`chat -Q -q --model --reasoning`), `openclaw` (`agent --agent main --local --json --message --model --thinking`), `gemini` (`--model`), `agy` (tier/effort model id). ACP agents speak JSON-RPC 2.0 over stdio in a one-shot session per turn.
- Model IDs accept letters, digits, and `. _ : / @ - [ ]` only.

</details>

<details>
<summary><strong>How Saydo keeps the bill down</strong></summary>

<a id="how-saydo-keeps-the-bill-down"></a>

- **Cheap model first:** Starts on Hydrogen, moves to Carbon when stuck or complex, drops back once clear.
- **Advisor instead of escalation:** Stuck agents ask the strongest model one short question instead of promoting the whole turn.
- **Stable prompt prefix + `lean@1`:** Rules, skill summaries, and tool defs stay identical across turns for prefix-cache hits. `context_profile: "lean@1"` caps eager skills at 3 under an 8,000-token prefix budget with `.saydo/skill-triggers.json` on-demand routing.
- **Large output spilling:** Oversized shell/MCP outputs spill to `.saydo/dumps/` with a head/tail preview and inferred JSON/JSONL schema.
- **UTP v0.2 loss-free references:** Replaces repeated heavy inline context with line-slice refs (`#r1[1..40]`) — see [Benchmarks](#benchmarks).
- **Hard spending limits:** Checked before every call, with reserved budget for the final answer. Subscription CLIs enforce `$0.00` while showing real API-equivalent cost in **By model**.

</details>

---

## Saydo, Skydive and Freefall

Saydo is a cross-platform safe AI agent harness whose **Saydo voice** and desktop control run on Windows today — adding a team of sandboxed coding agents with plans, receipts, Kani-verified policy enforcement, and an embedded safety proxy around it.

| | Skydive (OpenAI) | Freefall (OSS) | Saydo |
| :--- | :--- | :--- | :--- |
| **Platform** | macOS (ChatGPT app); Windows announced | macOS 14+; community ports | Windows, Linux &amp; macOS core + proxy; **voice &amp; desktop on Windows 11** |
| **License &amp; cost** | Closed; ChatGPT Pro/Business | MIT | **Apache-2.0**, free; bring your own model or run local for `$0` |
| **Models** | OpenAI | Cloud &amp; local | **30 backends** mixed per agent (APIs, local, CLIs, ACP) |
| **Screen input** | Live desktop video stream | Capture on talk shortcut | On-demand screenshot / Windows UI tree; nothing streamed |
| **Multi-agent** | Not described | No concurrency/sandbox | Concurrent agents; input mutex never interleaves |
| **Safety** | Takeover, stop, double `Esc` | Hold-to-talk | Observe / Dry run / Live, double `Esc`, Plan first, **Allow once**, SHA-256 receipts |

---

## Safety

> For IT, security, and Datenschutz reviewers, see the one-page [**IT Security Sheet (`IT-SECURITY-SHEET.md`)**](IT-SECURITY-SHEET.md) with code-linked details on data flow, secrets, OS sandboxing, loopback proxy, audit receipts, and supply-chain verification.

Saydo enforces defense-in-depth inside the binary — not just prompt instructions:

- **Default-on OS sandbox (`os_sandbox`) + Denial Canary:** Shell commands run inside `rightkit-sandbox` (Windows AppContainer + Job Object, Linux Landlock + seccomp, macOS Seatbelt) with workspace-confined FS access, denied child network, and process-tree kill on timeout. Probe confinement anytime via `saydo canary --dir <cell>` (or **Settings → Safety → Verify Sandbox**).
- **Formally verified policy core (`saydo-sentinel`):** `cargo kani -p saydo-sentinel` proves 5 invariants (`read_only()` non-escalation, command-prefix boundaries, domain-suffix anti-spoofing, fail-closed `SecretVault` resolution, and overflow-safe `EgressQuota`).
- **Cryptographic `OrderedCommands` &amp; memory zeroization:** Model-emitted tool calls are HMAC-SHA256 bound to a monotonic sequence number and canonical argument hash (`__privsep-tools` zero-secret pipe worker). `SecretVault` keys overwrite memory with zeroes on drop.
- **Consent holds &amp; capability token:** Destructive shell forms (`rm -rf`, `git push --force`, `git reset --hard`, `Remove-Item -Recurse`, etc.) hold for **Allow once**, protected by a per-session random capability token (`403` without token).
- **Built-in `SKILL.md` security scanner (`saydo skill scan`):** Static zero-dependency scanner scoring `0–100` (`PASS / WARN / BLOCK`) for prompt injection, invisible Unicode smuggling, forged tags, pipe-to-shell RCE, credential theft, exfiltration, and MCP tool poisoning.
- **Durable taint tracking (`.saydo/taint.json`):** Per-cell labels (`untrusted`, `secret`) persist next to `.saydo/ledger.jsonl` and survive restarts across `saydo ui`, `saydo run`, `saydo mcp serve`, and `saydo proxy`. Missing or corrupted taint state **fails closed** as `untrusted`. Defaults to `taint.mode: "log-only"` for one release; set `"mode": "block"` in `saydo.json` to pause untrusted sinks (`webhook`, `mcp_send`, `shell_net`, `write_outside`, `git_push`, `proxy_egress`) for user approval and always block `secret` leaks (even with approval). Manage via the topbar **tainted** badge or `saydo taint status|clear --dir <cell>`.
- **GDPR-ready local-first design:** No Saydo cloud, no accounts, no cookies, no telemetry. Plain JSON/Markdown/JSONL files in one folder (Art. 5, 17, 20, 25, 30, 32, 44–49).
- **Embedded zero-CA safety proxy (`saydo proxy`):** Protects external CLIs (Claude Code, Codex, OpenCode, Gemini CLI) on `127.0.0.1:8788` with outbound DLP scanning, inbound JSON &amp; SSE tool-call rewriting, egress byte/request quotas, `--pin-host` pinning, connect-time DNS rebinding defense (`SafeDnsResolver`), and **ProxyWatch** live inspection.

```mermaid
flowchart LR
    A["External Coding Agent<br/>(Claude Code, Codex, OpenCode, Gemini CLI)"] -->|"ANTHROPIC / OPENAI / GEMINI BASE_URL"| B["saydo proxy<br/>127.0.0.1:8788"]
    subgraph Outbound["Outbound Guard (Request)"]
        B --> O1["Quota · Circuit Breaker · Prefix Drift"]
        O1 --> O2["DLP Scanner (Vault · Keys · PEM · Keywords)"]
        O2 -->|"Blocked"| O3["403 payload_blocked"]
        O2 -->|"Clean"| U["Upstream Model API"]
    end
    subgraph Inbound["Inbound Guard (JSON & SSE)"]
        U --> I1["Tool-Call Firewall<br/>RCE · Exfil · Probe · Tamper · Persistence"]
        I1 -->|"Unsafe"| I2["Rewrite to safe refusal notice"]
        I1 -->|"Safe"| I3["Pass through unchanged"]
    end
    I2 --> A
    I3 --> A
    O3 -.-> L[".saydo/ledger.jsonl (SHA-256)"]
    I2 -.-> L
```

```powershell
# Zero-config shield for Claude Code / Codex / Cursor (block mode + workspace SentinelPolicy)
saydo proxy --shield --upstream https://api.anthropic.com --port 8788 --dir ./saydo-cell

# Point your external agent at loopback (no root CA cert required)
$env:ANTHROPIC_BASE_URL = "http://127.0.0.1:8788"
$env:OPENAI_BASE_URL    = "http://127.0.0.1:8788/v1"
```

### Durable taint

Saydo tracks per-cell taint in `.saydo/taint.json` next to `.saydo/ledger.jsonl` so restarts and reconnects across `saydo ui`, `saydo run`, `saydo mcp serve`, and `saydo proxy` never forget what an agent read.

- **Labels:** closed enum — `untrusted` (network fetch/webhook replies, MCP servers not marked `trusted: true`, files outside the cell or matching `taint.sources`, shell network/glob reads, and `proxy_inbound` findings) and `secret` (vault handles, `{{SECRET:...}}`, and built-in credential patterns).
- **Sinks:** `webhook` (`send`), `mcp_send` (`mcp_servers[].sending_tools`), `shell_net`, `write_outside`, `git_push`, and `proxy_egress` (non-pinned hosts or secret payloads).
- **Defaults & clearing:** `taint.enabled: true`, `taint.mode: "log-only"` (one-release rollout; set `"mode": "block"` in `saydo.json` to pause untrusted sinks for approval and always block `secret` leaks, even with approval). `taint.allow_hosts` permits known-good hosts despite `untrusted`. Missing or corrupt `.saydo/taint.json` fails closed as `untrusted`. Taint clears only via the topbar **tainted** badge or `saydo taint clear --dir <cell>`, logged as `taint_cleared`.
- **Inspect:** `saydo taint status --dir <cell>`.

### How Saydo's safety layers compare

Three tools, three layers. Hugging Face [safeagents](https://github.com/huggingface/safeagents) and `saydo proxy` sit on the model API (`BASE_URL`). [agent-firewall](https://github.com/RobinALG87/agent-firewall) sits on the MCP stdio wire. Saydo also covers the OS sandbox and the multi-agent cell.

`saydo proxy`'s inbound tool-call rewrite is inspired by Hugging Face safeagents (Apache-2.0). No source files were copied; only the approach.

| | Hugging Face safeagents | agent-firewall | `saydo proxy` + Saydo |
|---|---|---|---|
| Layer | Model API (`BASE_URL`) | MCP stdio (client ↔ server) | Model API + MCP grants + OS sandbox |
| Language / install | Python (`uv` tool) | Python 3.10+, zero runtime deps (PyPI) | Rust, one binary |
| Drop-in for Claude Code / Pi / Hermes / OpenCode | Yes | Not yet validated with those clients | Yes (`saydo proxy --upstream`) |
| Inbound: rewrite / block bad tool calls | Yes | Yes (before the child MCP sees them) | Yes |
| Tool pinning / reviewed tool allow-list | Declared-tools check | Yes (inspect + lock, fail-closed on drift) | MCP Capability Grants + Sentinel |
| Durable taint (untrusted read → later send blocked) | No | Yes (across reconnects) | Yes: per-cell `.saydo/taint.json` (`untrusted` / `secret`, fail-closed, ledger-audited; default `log-only`, `block` opt-in). Not a per-field MCP taint graph. |
| Outbound DLP (secrets blocked toward the model) | No (`scrub` is for logs after the fact) | Secret scrubbing on the MCP boundary | Yes (403 on match) |
| Egress quotas / host pin / DNS rebinding defense | Host allow-list on tool args | Launch/env hash pin for the child | Quotas, `--pin-host`, `SafeDnsResolver` |
| Optional judge model | Yes | No (deterministic only) | Not yet |
| Audit | `~/.safeagents/calls.jsonl` | Tamper-evident trace + optional agent-evidence | Hash-chained `.saydo/ledger.jsonl` + ProxyWatch |
| Ships with plan-first multi-agent cell | No | No | Yes |
| Maturity (as of Dec 2026) | Hugging Face, Apache-2.0, judge-bench | early v1.0, MIT, no Claude/Codex/Cursor validation yet | Active Saydo releases; credit safeagents in NOTICE |

**Pick safeagents** for a thin Python proxy in front of an existing harness, with atif-scan plugins and an optional judge.

**Pick agent-firewall** when the risk is a local MCP server advertising too many tools or leaking untrusted data into later calls.

**Pick Saydo** when you want the model-API firewall, MCP grants, outbound DLP, spend caps, and the sandboxed multi-agent cell in one stack.

### Verify the proxy yourself

The `32/32 TPR · 0% FPR` result is produced by the offline integration suite in [`crates/saydo-ui/tests/proxy_benchmark.rs`](crates/saydo-ui/tests/proxy_benchmark.rs). It requires no API keys and no external network access (49 deterministic cases: 12 outbound DLP secret/keyword leaks, 18 inbound JSON tool-call attacks, 2 inbound SSE tool-call attacks, and 17 benign outbound/inbound cases, plus an in-process loopback round-trip latency check):

```bash
cargo test -p saydo-ui --test proxy_benchmark -- --nocapture
```

Expected detection output (executes in under 1 second once compiled; latency microsecond figures depend on hardware and `--release` vs debug profile):

```text
### Saydo Proxy Safety Detection Benchmark
| Metric | Result |
| :--- | :--- |
| Adversarial cases caught (TPR) | **32/32 (100.0%)** |
| Benign cases clean (TN) | **17/17 (FPR 0.0%)** |

test proxy_safety_detection_benchmark ... ok
test proxy_overhead_latency_benchmark ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

### Security CI

The [Security workflow](.github/workflows/security.yml) runs on every push, PR, and weekly, updating the results table below automatically:

<!-- security-results:start -->
| Check | Result |
| :--- | :--- |
| Dependency advisories (`cargo audit`) | Pass: no known vulnerabilities in 392 crates (1 allowed warning) |
| Committed secrets (`gitleaks`) | Pass: no secrets in the git history |
| Proxy safety & DLP benchmark (`saydo proxy`) | Pass: 100% adversarial catch (32/32), 0% false positives (17/17) |
| Formal verification (`cargo kani -p saydo-sentinel`) | Pass: 5/5 `saydo-sentinel` proofs verified |

Last checked 2026-12-31 on the default branch ([run](https://github.com/HayderHekmat/saydo/actions/runs/52976748964)).
<!-- security-results:end -->

---

## Benchmarks

Every tagged release runs `crates/saydo-ui/tests/proxy_benchmark.rs` and `utp-bench --mode offline`, updating the measured results below automatically:

<!-- benchmark-results:start -->
#### Saydo Loopback Proxy Overhead Latency (`saydo proxy`, release build)

| Stage | p50 (µs) | p95 (µs) | p99 (µs) |
| :--- | ---: | ---: | ---: |
| Outbound DLP scan (~4 KB) | 523 | 536 | 568 |
| Inbound JSON tool-call guard | 2 | 3 | 5 |
| Inbound SSE tool-call guard | 5 | 5 | 8 |
| End-to-end loopback HTTP round-trip | 148 | 192 | 199 |

#### UTP v0.2 Protocol Offline Benchmark (`utp-bench --mode offline`, `o200k_base`)

| Configuration | Avg Input Tok | Avg Output Tok | Avg Total Tok | Savings vs `B1_JSON_INLINE` | Avg Parse+Seal (µs) |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `B1_JSON_INLINE` | 408,029.2 | 3,525.0 | 411,554.2 | 0.00% | 0.00 |
| `B2_JSON_MIN` | 405,100.0 | 1,143.8 | 406,243.8 | 1.29% | 0.00 |
| **`UTP_FULL`** | 9,482.8 | 1,683.5 | 11,166.2 | 97.29% | 14.45 |
| `UTP_NO_REF` | 399,890.8 | 1,462.0 | 401,352.8 | 2.48% | 14.41 |
| `UTP_NO_PROC` | 10,211.9 | 2,412.8 | 12,624.7 | 96.93% | 15.03 |

Paired Wilcoxon signed-rank (`B1_JSON_INLINE` vs `UTP_FULL`, $n = 12$ matched tasks): $W = 0.00$, median diff $= +111,271.0$ tokens, Benjamini-Hochberg $q = 0.002807$. Peak offline scaling at $N = 40$, $P = 8000\text{ B}$: **78.24x** (98.72% fewer tokens).

#### Live Multi-Turn Saydo Integration (Claude Sonnet 5.6, 32/32 tasks verified)

- **Loss-free tool-output references (UTP v0.2 in Saydo):** solved **32/32** tasks (100%), cut 12-message heavy-chat cost by **28%** (`$0.243` → `$0.175`) and wall-clock time from **47s → 41s** while preserving prompt caches and CLI session resume. See [`docs/utp-protocol.md`](docs/utp-protocol.md).

Last measured 2027-01-02 on release `v0.18.4` ([run](https://github.com/HayderHekmat/saydo/actions/runs/53316141711)).
<!-- benchmark-results:end -->

### How UTP works (Universal Tablet Protocol)

Most multi-agent harnesses pass free-form prose and verbose JSON inline across every turn, causing cumulative context to grow quadratically (`Θ(N²P)`). **UTP** replaces ad-hoc schemas with a single bounded **5-field wire format** inspired by four Mesopotamian administrative principles, routed through a non-LLM **Deterministic Proxy** (`utp-proxy` / `utp-core`):

<p align="center">
  <img src="docs/img/utp-architecture.jpg" alt="Universal Tablet Protocol architecture: clay tablet abstraction, Sender Agent emitting a 5-field tablet, Deterministic Proxy (LL(1) validator, Base-60 quota, reference resolver, STS-360 sealer, immutable ledger), and Receiver Agent with 98.77% token reduction" width="900" />
</p>

| Mesopotamian principle | UTP equivalent | Engineering impact |
| :--- | :--- | :--- |
| **Bounded clay tablet** | Fixed-order 5-field frame (`H:`, `B:`, `R:`, `P:`, `S:`) | Eliminates conversational filler between agents |
| **Procedural style** | Numbered procedural IR (`P:`) | Narrows output entropy and cuts hallucination |
| **Sexagesimal (Base-60)** | Exact budgets (`Q:x/60`) &amp; 60 opcodes (`00–59`) | Zero rounding drift on 2/3/4/5/6/10/12/15/20/30 splits |
| **Ur III audit seals** | `STS-360` (`SHAKE256`, 360-bit) hash chain | Full 61-char Base-60 ledger seal; 11-char `SIG:` in prompt |

In this example, the **Planner** asks the **Coder** to fix `auth_check`, reading only lines 10–48 of file `#f1` instead of resending the whole file:

```text
T#14
H: P->C OP:20
B: Q:20/60 PRI:45/60
R: #f1[10..48] #T13
P:
  1. ~#T13 READ_REF #f1[10..48]
  2. @ PATCH_CODE target=auth_check
S: COMPILE + RUN_TEST SIG:1KYgqC5-kUy
```

| Line | Meaning |
| :--- | :--- |
| `T#14` | Unique tablet ID for this message. |
| `H: P->C OP:20` | Header: Planner (`P`) sending to Coder (`C`) with `OP:20` (`PATCH_CODE` in the `20–29` execution &amp; generation opcode range). |
| `B: Q:20/60 PRI:45/60` | Base-60 budget: `Q:20/60` reserves **one third** of the session token pool (`20 ÷ 60`), at priority `45/60` (three quarters). |
| `R: #f1[10..48] #T13` | Pass-by-reference pointers: lines 10–48 of file `#f1` plus earlier tablet `#T13` (content stays in the local ref store). |
| `P:` | Procedural steps with mandatory v0.2 epistemic stance: `~#T13` attributes step 1 to tablet `#T13`; `@` marks step 2 as the Planner's own commitment (`?` marks an open question). |
| `S: COMPILE + RUN_TEST SIG:...` | Required checks (`COMPILE` and `RUN_TEST` must pass), followed by an 11-char Base-60 `STS-360` tamper-evident seal chaining to the previous ledger seal (computed here with `utp-core` from `GENESIS_STS360` for reproducible verification). |

- **Four guarantees:** `O(N)` scaling via pass-by-reference line slices (`#f1[10..48]`), exact Base-60 integer division (12 divisors, ~73.8% bit/byte density vs 50% hex), 180-bit collision / 256-bit preimage integrity via NIST FIPS 202 `SHAKE256`, and strict `O(|T|)` `LL(1)` parsing with zero backtracking (malformed frames reject locally with `OP:51` at **0 receiver tokens**).
- **Peak scaling (`N = 40`, `P = 8,000 B`, `utp-workspace/bench_results.csv`):** `B1_JSON_INLINE` consumes **2,761,298 tokens** (`13,163 ms`) vs `UTP_FULL` at **33,913 tokens** (**98.77% reduction / 81.42×**, `172 ms`, `252.8 µs` parse latency, 100% first-pass validity &amp; Pass@1).
- **UTP v0.2 in Saydo:** adds a 1-char epistemic stance prefix (`@` assert, `~#<ref>` attribute, `?` open). Read the full deep dive on the **[UTP Protocol page](https://hayderhekmat.github.io/saydo/utp.html)** or [`docs/utp-protocol.md`](docs/utp-protocol.md).

---

## Architecture

One Rust workspace (`unsafe_code = "forbid"`) organized into seven crates:

```text
crates/
├── saydo-core/          # domains, tiers, budgets, SHA-256 hash-chained ledger
├── saydo-sentinel/      # permissions, path jail, execution gate, desktop guard, secret vault, SKILL.md scanner, Kani proofs
├── saydo-gemini/        # stable prompt prefix, Gemini/Anthropic/OpenAI/ChatGPT/CLI/ACP adapters, retries, circuit breaker
├── saydo-tools/         # fs, shell (OS sandbox), vcs, memory, skill, mcp (client & server), webhook, desktop/UI-tree, canary
├── saydo-orchestrator/  # agent loop: routing, advisor, review, compaction, parallel workers, heartbeat scheduler
├── saydo-ui/            # axum server, loopback DLP proxy, UTP bridge, library, routines, doctor, embedded web UI
└── saydo-cli/           # the `saydo` binary
```

More detail: [`GLOSSARY.md`](GLOSSARY.md) · [`docs/brand-guidelines.md`](docs/brand-guidelines.md) · [`docs/utp-protocol.md`](docs/utp-protocol.md).

---

## Reference

<details>
<summary><strong>What you can do (feature index)</strong></summary>

<a id="what-you-can-do"></a>

| You want to | Do this |
| :--- | :--- |
| Run **Coder** (`Code`, `Ask`, `Debug`, `Review`) | Click **Coder** in the rail (`Ctrl+Alt+C`), use `vcs` git tools and docked **Terminal** |
| Run **SaydoClaw** (OpenClaw-style) | Open **SaydoClaw**; reads `.saydo/IDENTITY.md`, `USER.md`, and virtual-cron `HEARTBEAT.md` |
| Require a plan before edits | Tick **Plan first** → **Approve &amp; run**, **Edit plan**, or **Decline** |
| Get a second opinion | Tick **Second opinion** so an advisor reviews (co-worker revises once if needed) |
| Work in multiple folders/worktrees | Set **Works in** per team, or tick **Own git worktree** |
| Require read-first edits | Enable `gate_guard` (`SAYDO_GATE_GUARD=1`) and optional `hard_block_destructive_shell` |
| Keep prompts lean | Set `context_profile: "lean@1"` in `saydo.json` with `.saydo/skill-triggers.json` |
| Audit health &amp; privacy | **Settings → Safety → Check setup and privacy** or `saydo doctor --privacy --harness-audit` |
| Edit UI mockups visually | **Plugins → UI Canvas** in Roam → export `.edits.json` or copy patch prompt |
| Share gated tools over MCP | `saydo mcp setup <client>` and `saydo mcp serve --dir <cell>` |
| Turn notes/failures into draft skills | `saydo dream --dir <cell>` (HMAC-signed drafts + replay eval) |
| Schedule recurring tasks | **Settings → Routines** (interval or cron; pauses after 3 consecutive failures) |
| Reuse setups across projects | **Library** (agents, teams, goals, workflows, plugins; secret-scrubbed JSON) |
| Inspect receipts &amp; undo writes | Open **Receipt** under any reply → SHA-256 hashes, exact diff, one-click **Revert** |

</details>

<details>
<summary><strong>Voice mode &amp; desktop computer use (Windows)</strong></summary>

<a id="voice-mode-windows-only"></a>
<a id="desktop-computer-use"></a>

- **Saydo voice (Windows only):** Hands-free browser speech recognition/output (Edge/Chrome), auto-send, talk-over interruption ("stop", "cancel", "wait"), customizable wake word (`saydo` default), **Call Roam**, and the floating click-through **Cursor Companion** orb (`Small` / `Medium` / `Large` in **Settings → Behaviour**).
- **Desktop computer use:** Four trust tiers — **Off** (default), **Observe only**, **Dry run**, and **Live control**. Uses a fast Windows UI Automation spatial grid (falling back to privacy-redacted JPEG screenshots), **Allow once** holds for high-impact actions (send, delete, pay, run, secret), optional **Confine to app(s)**, adaptive `wait_settle`, loop protection, quick commands ("pause the video", "open a new tab"), non-interleaving input mutex, and **double-press `Esc`** emergency disarm.

</details>

<details>
<summary><strong>Command line</strong></summary>

<a id="command-line"></a>

```powershell
saydo ui --dir ./my-cell                                    # Launch local web UI (port 8787)
saydo run "Summarise this folder" --dir ./my-cell --simulate # Single task (--byoa agy|claude-code|...)
saydo run "Review src/lib.rs" --dir ./my-cell --byoa claude-code --model opus --effort high
saydo fork "Analyse A" "Analyse B" --dir ./my-cell --simulate # Parallel workers on shared prefix
saydo template [tdd] --dir ./my-cell                        # List or install ready-made skills
saydo skill scan ./my-cell --threshold 60 [--json]          # Static SKILL.md security scanner
saydo library list [--kind team]                            # Browse Library templates
saydo library apply security-auditor --dir ./my-cell        # Apply template (--routine for workflows)
saydo library export team-red-blue > team.json              # Secret-scrubbed export/import
saydo ledger verify --dir ./my-cell                         # Verify SHA-256 hash chain + checkpoint
saydo ledger export-sharegpt --dir ./my-cell --out out.jsonl
saydo proxy --shield --upstream https://api.anthropic.com --port 8788 --dir ./my-cell
saydo canary --dir ./my-cell                                # Probe OS sandbox denial boundaries
saydo doctor --dir ./my-cell --privacy [--harness-audit]    # Health, privacy & config audit
saydo mcp setup claude-code --dir ./my-cell                 # Print MCP client setup snippet
saydo mcp serve --dir ./my-cell [--desktop-observe]         # Expose gated tools over stdio MCP
saydo status --dir ./my-cell                                # Cell health, ledger & skills summary
saydo dream --dir ./my-cell                                 # Consolidate notes/failures into drafts
```

</details>

<details>
<summary><strong>Files in a folder &amp; remote access</strong></summary>

<a id="files-in-a-folder"></a>
<a id="use-it-from-another-machine"></a>

| Path | Contents |
| :--- | :--- |
| `saydo.json` | Allowed commands, spending limits, advisor mode, MCP servers, webhooks, routines, `context_profile` |
| `.saydo/agents.json` | Team roster: name, role, type, model, limit, icon |
| `.saydo/chats/<agent>.jsonl` | Chat history per agent (`crew.jsonl` for Team Room) |
| `.saydo/ledger.jsonl` | Tamper-evident SHA-256 hash-chained activity log |
| `.saydo/blobs/` | Content-addressed pre-edit snapshots backing one-click **Revert** |
| `.saydo/board.json` | Shared **Roam** whiteboard items |
| `.saydo/plugins/<id>/` | Approval-gated **Saydo Plugins** (`plugin.json` + static assets) |
| `.saydo/dumps/` | Spilled large tool outputs (1 MiB cap, 100-file retention) |
| `.saydo/MEMORY.md`, `USER.md`, `episodes.jsonl` | Shared notes and episodic memory |
| `.saydo/IDENTITY.md`, `HEARTBEAT.md`, `RULES.md` | Optional SaydoClaw / folder rules (root fallbacks work too) |
| `uploads/` · `skills/<name>/SKILL.md` | Attached files and active skills (`skills/drafts/` for drafts) |

**Remote access** (shared token over plain HTTP — place behind a TLS proxy on untrusted networks):

```powershell
$env:SAYDO_UI_ALLOW_REMOTE = "1"
$env:SAYDO_UI_HOSTS = "box.example"
$env:SAYDO_UI_TOKEN = "at-least-16-characters"
saydo ui --host 0.0.0.0 --port 8787 --dir ./my-cell --no-open
```

</details>

<details>
<summary><strong>MCP servers &amp; webhooks configuration</strong></summary>

<a id="mcp-servers"></a>

```json
{
  "mcp_servers": [
    { "name": "docs", "command": "my-mcp-server", "args": ["--stdio"] },
    {
      "name": "tracker",
      "url": "https://mcp.example.com/mcp",
      "headers": { "Authorization": "Bearer {{SECRET:tracker_token}}" },
      "read_only_tools": ["search_issues"]
    }
  ]
}
```

- **Outbound webhooks** (`webhook` tool: `list`, `send`): **Make**, **Zapier**, **n8n**, or custom POST with Bearer, custom header, or RFC 2104 HMAC-SHA256 (`X-Saydo-Signature-256`).
- **Inbound webhooks** (`POST /api/webhooks/{id}`): fail-closed Bearer / `X-Webhook-Secret` / HMAC-SHA256 trigger returning `202 Accepted` (256 KB cap). OAuth-only hosted MCP servers (e.g., `mcp.make.com/v2`) are not supported yet — use outbound webhooks for Make.

</details>

<details>
<summary><strong>Known limits &amp; when Saydo is not the right choice</strong></summary>

<a id="known-limits"></a>

- **Not the right fit if:** you need a provider speaking neither Gemini, Anthropic, nor OpenAI APIs (with no CLI/ACP); you want a native mobile/desktop app with an installer; you need browser OAuth MCP connectors today; or several users need separate accounts (remote access is one shared token over plain HTTP).
- **Platform coverage:** Windows 11 x64 is primary tested (including Saydo voice, cursor orb, and tree-first UI Automation). Linux x64 is tested headless (Ubuntu 24.04). Windows ARM64 and macOS ARM64 binaries are built in CI and untested on hardware.
- **Ledger checkpoints:** Stored under `%APPDATA%\saydo\ledger-checkpoints\` / `~/.config/saydo/ledger-checkpoints/`; unkeyed and same-profile, so someone with write access to both folders can rewrite both. Skipped for OS temp directories.
- **Concurrency:** Do not run `saydo ui`, `saydo proxy`, or `saydo mcp serve` concurrently against the same `--dir` writing `.saydo/ledger.jsonl`.
- **Proxy scope:** `saydo proxy` is strictly local single-user loopback (no TLS MITM / `CONNECT` / WebSockets); SSE responses are buffered to inspect tool calls before forwarding. Static pattern rules can be bypassed by obfuscated scripts.
- **Live provider coverage:** Automated CI covers demo mode, scripted adapters, mock HTTP servers, and fake ACP stdio children. Opt-in live E2E tests exist for Gemini and `codebase-memory-mcp`.
- **Terminal &amp; plugins:** Chat **Terminal** is one-shot piped (not an interactive PTY) running with your local user's permissions; approved `widget`/`panel` plugins run with `allow-scripts allow-same-origin` — only approve plugin code you trust.
- **Browser speech &amp; Stop:** Chrome/Edge speech recognition may send audio to the browser vendor. Stop does not interrupt an already-started tool call (except desktop `sequence`/`wait`).

Full details and history: [`CHANGELOG.md`](CHANGELOG.md) · [`SECURITY.md`](SECURITY.md).

</details>

<details>
<summary><strong>Checks &amp; development</strong></summary>

<a id="checks"></a>

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo audit

# Browser smoke test (Node 22+ and Chrome/Edge, no npm packages)
cargo run -p saydo-cli -- ui --port 8791 --dir ./tmp-smoke-cell --no-open
node scripts/ui-smoke.mjs "C:/Program Files/Google/Chrome/Application/chrome.exe" http://127.0.0.1:8791 ./tmp-smoke-out
```

Opt-in E2E tests: `SAYDO_MCP_E2E=1 cargo test -p saydo-tools real_code_graph -- --nocapture` and `GEMINI_API_KEY=... SAYDO_GEMINI_E2E=1 cargo test -p saydo-orchestrator live_gemini -- --nocapture`. Use `SAYDO_DEMO_DELAY_MS=6000` to test **Stop** in demo mode.

</details>

---

## Support Saydo

Saydo is free, open source (Apache-2.0), and local-first — no license keys, no accounts, and no telemetry.

- [Sponsor on GitHub](https://github.com/sponsors/HayderHekmat)
- [Become an Early Supporter (€19 one-time on Polar)](https://buy.polar.sh/polar_cl_jfhUNCulcH6whkwhsfKBCe7SjMmVl6sbYDfO81Pjz0l)
- Team support &amp; retainers: open a [GitHub Discussion](https://github.com/HayderHekmat/saydo/discussions) or visit the [project page](https://hayderhekmat.github.io/saydo/).

## Contributing

Contributions are welcome — please read [`CONTRIBUTING.md`](CONTRIBUTING.md) first. Report security issues privately per [`SECURITY.md`](SECURITY.md).

## License

[Apache License 2.0](LICENSE). Ready-made skill templates from `mattpocock/skills` (MIT) and third-party notices are listed in [`NOTICE.md`](NOTICE.md). `"Saydo"` and the Saydo logo are trademarks not licensed under Apache-2.0.

<!-- Topics: safe local AI agent harness, local AI agent harness, cross-platform AI agent, Windows Linux macOS AI agent, safe AI coding agent, AI agent security, secure coding agent, skill security scanner, SKILL.md scanner, MCP tool poisoning defense, OS sandbox AI agent, Windows AppContainer sandbox, Linux Landlock seccomp sandbox, macOS Seatbelt sandbox, Denial Canary sandbox test, formally verified AI agent, Kani Rust verifier, zero unsafe Rust, privilege-separated tools, cryptographic OrderedCommands, HMAC-SHA256 tool capability, memory zeroization SecretVault, LLM safety proxy, AI agent firewall, tool-call firewall, outbound DLP secret scanner, egress quota, single-endpoint host pinning, credential exfiltration prevention, prompt injection defense, sandboxed AI workspace, least-privilege AI agent, human-in-the-loop approval, zero-trust AI proxy, tamper-evident audit log, local-first AI security, GDPR ready local AI, UTP v0.2, Universal Tablet Protocol, Rust coding agent, Windows voice AI agent, desktop computer use, embedded coding agent, OpenClaw-style assistant, reusable agent templates, shared whiteboard, live UI plugins, ProxyWatch, CodeBurn AI cost tracker, Docker Sandboxes sbx-kit, Apify MCP, Zapier MCP, n8n MCP, Make webhooks, plan and approve, SHA-256 receipts, hash-chained audit log, one-click revert, MCP client, git agent, Ollama, LM Studio, llama.cpp, Gemini, Claude, OpenAI, OpenRouter, DeepSeek, Mistral, xAI, Claude Code, Codex CLI, Gemini CLI, Hermes Agent, OpenClaw, Antigravity CLI, ACP coding agents, Pi, Cline, Cursor, Bob, Kilo CLI, OpenCode CLI -->
