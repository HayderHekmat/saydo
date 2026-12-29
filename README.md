<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/saydo-logo-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/saydo-logo-light.svg" />
    <img src="docs/assets/saydo-logo-light.svg" alt="Saydo" width="312" height="96" />
  </picture>
</p>

<h1 align="center">Saydo — Local-First AI Coding Agent Harness for Windows, Linux &amp; macOS</h1>

<p align="center">
<a href="https://github.com/HayderHekmat/saydo/actions/workflows/security.yml"><img src="https://github.com/HayderHekmat/saydo/actions/workflows/security.yml/badge.svg" alt="Security checks: cargo audit, gitleaks, Kani formal proofs, and proxy safety benchmark" /></a>
<img src="https://img.shields.io/badge/proxy%20safety-32%2F32%20TPR%20%C2%B7%200%25%20FPR-4ADE80?style=flat&amp;labelColor=09090B" alt="Proxy safety benchmark: 32/32 adversarial caught, 0% false positives" />
<img src="https://img.shields.io/badge/Kani%20proofs-5%2F5%20verified-4ADE80?style=flat&amp;labelColor=09090B" alt="Formally verified saydo-sentinel policy core with Kani" />
<img src="https://img.shields.io/badge/Rust-2024%20edition-09090B?style=flat&amp;logo=rust&amp;logoColor=white" alt="Written in Rust, 2024 edition" />
<img src="https://img.shields.io/badge/unsafe-forbidden-FF2D38?style=flat" alt="No unsafe code: forbid(unsafe_code)" />
<a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-09090B?style=flat" alt="License: Apache-2.0" /></a>
<img src="https://img.shields.io/badge/platforms-Windows%20%C2%B7%20Linux%20%C2%B7%20macOS-09090B?style=flat" alt="Prebuilt binaries for Windows, Linux, and macOS" />
</p>

<h2 align="center">Say it, approve the plan, get a receipt.</h2>

<p align="center">
Run a sandboxed team of AI coding agents inside one folder on your computer. Agents inspect read-only, propose a plan before editing files or running commands, and leave a SHA-256 receipt with one-click revert for every change.
</p>

<p align="center">
One Rust binary with no <code>unsafe</code> code. No Node.js, no Docker required, no installer, no Saydo cloud account. Try it offline in demo mode, or bring your own model across <b>30 backends</b> — cloud APIs, local servers, or CLIs you already pay for.
</p>

<h3 align="center"><a href="#install"><ins>Install</ins></a> &nbsp;·&nbsp; <a href="#quick-start"><ins>Quick start</ins></a> &nbsp;·&nbsp; <a href="#why-saydo"><ins>Why Saydo</ins></a> &nbsp;·&nbsp; <a href="#safety"><ins>Safety</ins></a> &nbsp;·&nbsp; <a href="#supported-models-and-local-clis"><ins>30 Backends</ins></a> &nbsp;·&nbsp; <a href="#known-limits"><ins>Known limits</ins></a></h3>

<p align="center">
<img src="docs/img/demo.gif" alt="Saydo demo: switching Chats, Tools, and Workspace tabs, two agents answering side by side in Team Room, Verifier proposing a plan, approving it, and viewing a SHA-256 receipt with exact diff" width="960" />
</p>

## What is Saydo?

Saydo is a free, open-source (Apache-2.0) **local AI agent harness** written in Rust. Start one executable (double-click on Windows or run it from a terminal), open the browser UI on `saydo.localhost:8787` (`127.0.0.1:8787` also works), pick a project folder, and work with a small team of coding agents inside it:

- **Co-workers** read and edit files and run commands from your allowlist.
- **Advisors** are read-only reviewers that give a second opinion without touching files.
- **Coder** is the built-in coding agent with `Code`, `Ask`, `Debug`, and `Review` modes, targeted edits, inline git diffs, and a live terminal.
- **SaydoClaw** is a workspace assistant with optional `IDENTITY.md`, `USER.md`, and scheduled `HEARTBEAT.md` checks.
- **Team Room** lets you mention multiple agents with `@name` or `@all` so they answer one request side by side.

Everything Saydo stores for a project — chats, notes, skills, plugins, and the activity log — lives as plain files inside that folder (`.saydo/` and `saydo.json`). API keys and secrets stay in memory only.

The left icon rail gives you one-click access to **Team**, **Coder**, **Roam**, **Plans**, **Log**, **Settings**, **Restart**, and **Quit**. Next to it, **Chats** lists teams and agents, **Tools** opens Library, Plugins, Routines, MCP servers, Agents & sub-agents, and the Activity map, and **Workspace** manages your folder, allowed commands, models, shortcuts, and version info.

<p align="center">
<img src="docs/img/team-room.png" alt="Saydo Team Room interface showing the dark obsidian shell, icon rail, Chats/Tools/Workspace tabs, agent roster, and message composer" width="960" />
</p>

## Features

<table>
<tr>
<td width="50%" valign="middle">

### Plan first: nothing changes before you approve

Tick **Plan first** and the agent inspects the folder read-only, then returns a numbered plan card. You can **Approve &amp; run**, **Edit plan**, or **Reject**. Until you approve, it cannot write files or run commands.

[How plans work →](#working-with-saydo)

</td>
<td width="50%">
<img src="docs/img/plan.png" alt="Saydo plan card waiting for approval with Approve and run, Edit plan, and Reject buttons" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Verifiable receipts and one-click revert

Every reply includes a receipt: model used, cost, cache hit rate, command exit codes, and for each edited file its SHA-256 hash before and after with the exact diff. Press **Revert** (or **Delete created file**) to restore the snapshot — Saydo checks the current hash first so it never overwrites newer edits, and logs the revert.

*Sample receipt data is shown in this screenshot; demo mode writes no files.*

[Safety &amp; audit log →](#safety)

</td>
<td width="50%">
<img src="docs/img/receipt.png" alt="Expanded Saydo receipt showing SHA-256 hashes before and after, exact line diff, Revert button, and command exit code" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Built-in Coder: edits, terminal, and git

Open **Coder** from the rail (`Ctrl+Alt+C`) and switch between **Code**, **Ask** (read-only), **Debug**, and **Review** (read-only). Targeted `fs.edit` changes (CRLF-safe on Windows) produce SHA-256 receipts, optional `RULES.md` loads into the prompt prefix, and the git status pill opens working-tree status, diff, and log. Open **Terminal** in the header to watch live command output or run commands yourself.

[Coding workflows →](#working-with-saydo)

</td>
<td width="50%">
<img src="docs/img/coder.jpg" alt="Coder agent view showing Code, Ask, Debug, and Review modes, git status pill, RULES.md indicator, and inline working-tree diff" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### SaydoClaw: personal workspace assistant

A direct, low-filler assistant for daily workspace tasks. Reads optional `.saydo/IDENTITY.md`, `USER.md`, and `HEARTBEAT.md` (root fallbacks work too). Adding `HEARTBEAT.md` turns it into a scheduled routine (`cron: <5-field expr>` on line 1, or hourly by default), while every tool call stays gated by Saydo's policy rules.

*Sample output is shown in this screenshot.*

[Working with Saydo →](#working-with-saydo)

</td>
<td width="50%">
<img src="docs/img/saydoclaw.png" alt="SaydoClaw personal assistant view showing a concise workspace and heartbeat summary" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Library: reusable agents, teams, goals, workflows &amp; plugins

Open **Library** from Tools or an empty chat to add ready-made templates — including **Automation** (`SaydoN8n`, `SaydoZ`, `Lead Team`), **Apify &amp; Scraping** presets, and **Extensions** — or save your own. Team templates bring their member agents into new folders. Bundled schedules start paused, custom skills land as drafts, custom plugins wait for approval, and exported JSON strips secrets and provider pins.

[CLI library commands →](#command-line)

</td>
<td width="50%">
<img src="docs/img/library.png" alt="Saydo Library modal showing reusable agent, team, goal, workflow, and plugin templates" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Roam: shared whiteboard &amp; live call

Click **Roam** on the left rail to sketch diagrams with your agents on a shared canvas (`.saydo/board.json`). Use freehand pen, circles, rectangles, arrows, text, select/multi-select, resize, undo/redo, zoom, and PNG export. Click **Ask Team to Draw** to have agents sketch together with author labels, or **Call Roam** to talk live with the team on Windows.

[Working with Saydo →](#working-with-saydo)

</td>
<td width="50%">
<img src="docs/img/roam-demo.gif" alt="Roam demo: multi-agent safety diagram drawing live on the shared board, opening the Plugins drawer with CodeBurn, and returning to Team Room with the CodeBurn sidebar docked live" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Live UI plugins (human-approved)

Build or enable workspace plugins (`.saydo/plugins/<id>/`) backed by Saydo's local APIs (`/api/ledger`, `/api/state`, `/api/agents`, `/api/models`, `/api/board`). Every agent-authored plugin requires your approval before running; revoking disables it immediately. Four mount targets are supported: **panel**, **sidebar**, **widget**, and **overlay**. Starter plugins included: **CodeBurn** (cost and token tracker with CSV export), **ProxyWatch** (safety-proxy verdict histogram), **UI Canvas** (HTML mockup editor for Coder), and **Snow Overlay**.

*CodeBurn figures in this screenshot come from a demo-mode ledger.*

[Workspace files →](#files-in-a-workspace-folder)

</td>
<td width="50%">
<img src="docs/img/plugins-live.png" alt="Team Room with Coordinator and Researcher replying side by side and the CodeBurn cost and token tracker plugin docked in the right-hand sidebar" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="top">

### Desktop control &amp; isolated container computer

Choose between host desktop computer use (`Observe`, `Dry run`, `Live control`) or an optional **isolated Linux container computer** (`sbx-kit/computer/`) right inside the chat header's **Computer** panel — complete with Chromium, xterm Terminal, `pcmanfm` file manager, persistent workspace volume, optional `none`/`ro`/`rw` mount, and noVNC live view.

[Computer use details →](#desktop-computer-use-and-isolated-container-desktop)

</td>
<td width="50%" valign="top">

### Hands-free voice mode (Windows)

Press **Voice mode** on Windows to talk instead of typing. Speak naturally, interrupt mid-reply, say "stop" to cancel running work, use a wake word ("Hey Saydo"), or track status with the floating click-through cursor orb while working in another window.

[Voice mode details →](#voice-mode-windows-only)

</td>
</tr>
</table>

**More built in:**

- **Themes and avatars:** switch between **Obsidian Workbench** and **Studio**, five color palettes (**Obsidian**, **Orange**, **Emerald**, **Cobalt**, **Amber**), and offline animated SVG, sculpted matte clay, or plush avatars (respecting `prefers-reduced-motion`).
- **Turn rail and search:** navigate long chats with the vertical turn rail and search turns inside the conversation without losing your place.
- **Message queue:** keep typing or speaking while an agent works; queued messages run next, or press **Send now** to interrupt.
- **Live progress and Stop:** see thoughts and tool calls as they happen. Reloading the page keeps running turns intact, and **Stop** halts the active run while preserving completed work.
- **Code graph integration:** toggle `codebase-memory-mcp` in Settings so agents query symbol graphs and caller impact instead of reading whole files.
- **Skills and Dream consolidation:** ready-made skills (`tdd`, `diagnosing-bugs`, `grilling`, `code-review`, `domain-modeling`, `research`), automatic `SKILL.md` security scanning, and offline consolidation (`saydo dream`) into quarantined drafts.

## Why Saydo

Most AI coding tools edit files first and hand you a chat transcript to double-check. Saydo gives you a fast, inspectable harness with guardrails built into the runtime:

| | Typical AI agent tools | Saydo |
| :--- | :--- | :--- |
| **Changes** | Edit files as they go; review after | **Plan first**: read-only inspection and explicit approval before any write or command |
| **Proof of work** | Chat transcript | Per-reply receipt with SHA-256 before/after, exact diff, exit codes, one-click **Revert**, and hash-chained log (`ledger verify`) |
| **Cost control** | One model per session; bill comes later | Cheapest tier first, one-question advisor consults, prefix caching, and hard dollar/token limits before every call |
| **Model choice** | Single vendor or single session model | **30 backends**, mixable per agent: cloud APIs, local servers, local CLIs, and ACP coding agents |
| **Team workflow** | Single chat thread | Co-workers, read-only advisors, Team Room (`@name` / `@all`), and second-opinion review |
| **Credentials** | Raw env vars exposed to agents | Memory-only vault with `{{SECRET:name}}` placeholders injected only for authorized tools and scrubbed from output |
| **Runtime footprint** | Node.js, Electron, or Docker | One ~5.9 MB (5.65 MiB) Rust binary with plain files in your project folder |

## Saydo vs Skydive and Freefall

[Skydive](https://www.theneuron.ai/news/openai-skydive-real-time-computer-control/) (OpenAI, ChatGPT desktop app) and [Freefall](https://github.com/walidboulanouar/freefall) (open source) focus on voice-driven computer control. Saydo covers voice and desktop control on Windows too, while adding a cross-platform multi-agent coding harness with OS sandboxing, plan approval, verifiable receipts, and a loopback safety proxy.

| | Skydive | Freefall | Saydo |
| :--- | :--- | :--- | :--- |
| **Platform** | macOS; Windows announced | macOS 14+; community forks for Windows/Linux | Windows, Linux &amp; macOS (core harness &amp; proxy); **Saydo voice** &amp; host desktop UI tree on Windows 11; optional container desktop |
| **License &amp; cost** | Closed; ChatGPT Pro/Business | MIT | Apache-2.0, free; pay only your model provider (or nothing locally) |
| **Models** | OpenAI | Several cloud and local providers | **30 backends**, mixable per agent |
| **Screen input** | Live video stream | Capture while holding hotkey | On-demand UI tree or screenshot; nothing streamed continuously |
| **Concurrency** | Not described | Single agent, no sandbox | Multiple agents share the desktop safely (serialized input lease) or run isolated container desktops |
| **Control &amp; safety** | Take over with input or double `Esc` | Hold-to-talk | `Observe` / `Dry run` / `Live control`, double-press `Esc` disarm, **Plan first**, destructive-command holds, and receipts |

**Measured footprint:** `target/release/saydo.exe` on Windows 11 is `5,924,352` bytes (~5.9 MB decimal / 5.65 MiB binary) with the full web UI and fonts embedded. Idle memory was previously measured at ~13 MB working set on Windows 11 (~12 MB on Linux) with no Python, Node.js, or Electron runtime required.

## Supported models and local CLIs

Connect what you already use — API keys, local inference servers, or signed-in CLI subscriptions. Saydo's prompt caching and automatic tier ladder (`Hydrogen` → `Carbon` → `Neon`, meaning fast/cheap → balanced → strongest) are tuned for Gemini 4. Demo mode runs offline with no account, API key, or file writes.

| Category | Supported backends (30 total) |
| :--- | :--- |
| **Cloud APIs** | Gemini API · Claude (Anthropic) · OpenAI · ChatGPT plan (Sign in with ChatGPT) · OpenRouter (key or browser sign-in) · OpenCode · Kilo Code · DeepSeek · Mistral · xAI · Vercel AI Gateway · NVIDIA NIM |
| **Local &amp; custom servers** | Ollama · LM Studio · `llama.cpp` · Any OpenAI-compatible endpoint (vLLM, proxies) |
| **Local CLIs** | Antigravity (`agy`) · Gemini CLI (`gemini`) · Claude Code (`claude`) · Codex CLI (`codex`) · Hermes Agent (`hermes`) · OpenClaw (`openclaw`) · Custom CLI |
| **ACP coding agents** | Pi (`pi-acp`) · Claude Agent (`claude-agent-acp`) · Cline (`cline --acp`) · Bob (`bob acp`) · Kilo CLI (`kilo acp`) · Cursor (`cursor-agent acp`) · OpenCode CLI (`opencode acp`) |

### When Saydo is not the right choice

- You need a provider that speaks none of the Gemini, Anthropic, or OpenAI APIs and has no local CLI.
- You want a native mobile app or a multi-user SaaS platform with accounts (remote access uses one shared token).
- You need browser-OAuth MCP integrations (such as hosted Make, Linear, Notion, or Sentry MCP); token-based MCP and outbound webhooks work today.

See [Known limits](#known-limits) for full details.

## Install

Every tagged release publishes prebuilt binaries via the [Release workflow](.github/workflows/release.yml) along with `SHA256SUMS.txt`.

| Platform | Release archive | Status |
| :--- | :--- | :--- |
| **Windows x64** | `saydo.exe`, `saydo-<tag>-windows-x64.zip` | Primary tested platform (includes Saydo voice &amp; cursor orb) |
| **Windows ARM64** | `saydo-<tag>-windows-arm64.zip` | Built natively on `windows-11-arm`; untested on hardware |
| **Linux x64** | `saydo-<tag>-linux-x64.tar.gz` | Tested headless on Ubuntu 24.04; core harness &amp; proxy |
| **macOS ARM64** | `saydo-<tag>-macos-arm64.tar.gz` | Cross-compiled for Apple Silicon; untested on hardware |

### Prebuilt binaries

**Windows (x64 &amp; ARM64):**

1. Download `saydo.exe` or the matching zip from the [latest release](https://github.com/HayderHekmat/saydo/releases/latest).
2. Optional: verify the SHA-256 hash against `SHA256SUMS.txt`:

   ```powershell
   (Get-FileHash .\saydo.exe -Algorithm SHA256).Hash.ToLower()
   ```

3. **Start Saydo** by double-clicking `saydo.exe`. It runs in the background with no console window, creates a `saydo-cell` folder next to it (logs go to `saydo-cell\.saydo\saydo.log`), and opens your browser. You can switch to any project folder inside the UI under **Workspace → Folder**.

   If you prefer to start directly in a specific folder from a terminal, pass `--dir`:

   ```powershell
   .\saydo.exe ui --background --dir C:\path\to\your-project
   ```

> **Windows notes:** Binaries are not code-signed yet — on SmartScreen, choose **More info → Run anyway** after verifying the hash. Restarting or clicking **Start Saydo** from the stopped page uses a local `saydo://` link (`HKCU\Software\Classes\saydo`, no admin required); delete that key to remove it.

**Linux (x64) &amp; macOS (ARM64):**

1. Download the matching `.tar.gz` from the [latest release](https://github.com/HayderHekmat/saydo/releases/latest).
2. Optional: verify the SHA-256 hash against `SHA256SUMS.txt` (`sha256sum -c SHA256SUMS.txt` on Linux, or `shasum -a 256 -c SHA256SUMS.txt` on macOS).
3. Extract with `tar -xzf <archive>.tar.gz`.
4. On macOS, remove the quarantine flag after verifying the hash:

   ```bash
   xattr -d com.apple.quarantine ./saydo
   ```

5. Run `./saydo ui --dir /path/to/your-project` (add `--background` to run detached).

### Build from source

Requires Git and a stable Rust toolchain ([rustup.rs](https://rustup.rs), Rust 1.98+, 2024 edition).

```powershell
git clone https://github.com/HayderHekmat/saydo
cd saydo
cargo build --release -p saydo-cli
```

The binary is written to `target/release/saydo.exe` (or `target/release/saydo` on Linux/macOS).

### Linux notes

Tested on Ubuntu 24.04 (WSL2, x86_64, Rust 1.98, headless):

```bash
sudo apt-get install build-essential pkg-config libwayland-dev libpipewire-0.3-dev libegl-dev libgbm-dev libclang-dev
cargo build --release --locked -p saydo-cli
```

- **Verified:** UI server (~12 MB idle), remote-access token, demo mode, `ledger verify`, custom CLI turn with Sentinel enforcement, and `cargo test --workspace` (159 tests passed; 5 Windows-only skipped).
- **Not yet tested on Linux:** desktop computer use, live network model calls, MCP servers, code graph, and Routines.

### Docker Sandboxes kit

Optional workload kits run Saydo itself ([`sbx-kit/saydo/`](sbx-kit/README.md)) or an isolated agent desktop ([`sbx-kit/computer/`](sbx-kit/computer/README.md)) inside Docker containers with token auth and loopback-only ports. Release history lives in [`CHANGELOG.md`](CHANGELOG.md).

## Quick start

1. **Launch Saydo** — choose whichever feels easier:

   - **Double-click `saydo.exe` (Windows, no terminal needed):** starts in the background, creates a `saydo-cell` folder next to it (logs go to `saydo-cell\.saydo\saydo.log`), and opens your browser. Running it again while Saydo is already up simply re-opens the tab. To work in an existing project, switch folders inside the app under **Workspace → Folder**.
   - **Or launch directly in a project folder (Windows, Linux &amp; macOS):** the folder is created automatically if missing.

     ```powershell
     # Windows (PowerShell)
     .\saydo.exe ui --dir C:\path\to\your-project
     ```

     ```bash
     # Linux / macOS
     ./saydo ui --dir /path/to/your-project
     ```

     Useful flags: `--background` (run without a console window; logs go to `.saydo/saydo.log`) and `--no-open` (skip opening the browser).

   Saydo opens `http://saydo.localhost:8787/` — `http://127.0.0.1:8787` also works (both point straight to your computer). Stop it anytime with **Quit** on the left rail, or `Ctrl+C` if running in a terminal.

2. **Try demo mode.** No API key needed and no files are modified. Select **Verifier**, tick **Plan first**, send a prompt, and review the plan card.

3. **Approve and inspect.** Click **Approve &amp; run**, then open **Receipt** under the reply to see the simulated diff and audit record.

4. **Connect a model.** Click the model chip under the message box (`Ctrl+Shift+M`) or open **Settings → Models**. Pick one option:
   - Paste an API key (Gemini, Anthropic, OpenAI, OpenRouter, DeepSeek, Mistral, xAI, and more),
   - Use **Sign in** for OpenRouter or **Continue with ChatGPT** for a ChatGPT plan,
   - Point at a local server (Ollama, LM Studio, `llama.cpp`, or any OpenAI-compatible URL), or
   - Choose an installed local CLI (`agy`, `claude`, `codex`, `gemini`, `hermes`, `openclaw`).

   Keys stay in memory only. Environment variables are also supported (`GEMINI_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `OPENCODE_API_KEY`, `KILO_API_KEY`, `DEEPSEEK_API_KEY`, `MISTRAL_API_KEY`, `XAI_API_KEY`, `VERCEL_AI_GATEWAY_API_KEY`, `NVIDIA_API_KEY`, `LMSTUDIO_API_KEY`, `LLAMACPP_API_KEY`).

5. **Allow commands.** Open **Settings → Safety** and use quick presets (**+ Rust checks**, **+ Node checks**, **+ Python checks**, **+ Git read-only**) or add custom prefixes. Anything outside the allowlist is refused; destructive forms pause for **Allow once**.

## Working with Saydo

### Agents, teams, and reviews

- **Single agent or Team Room:** pick an agent in the sidebar, or open **Team Room** and mention `@name` or `@all`. Teams can work in a separate folder (**Works in**) or their own git worktree (`<repo>-saydo-<team>` on branch `saydo/<team>`), and can pin a **Model for this team**.
- **Plan first &amp; Second opinion:** tick **Plan first** for read-only planning with revision tracking (`Approve &amp; run`, `Edit plan`, `Reject`). Tick **Second opinion** so an advisor reviews the answer; if it asks for changes, a co-worker revises once.
- **Room activity &amp; live steps:** expand **Room activity** under the header to check running chats and pending **Needs you** plans. Each turn shows live steps, tool durations, and failure reasons; **Stop** cancels cleanly and keeps finished work.
- **Routines:** schedule recurring tasks under **Settings → Routines** (local time, interval or custom cron). Runs skipped while closed are marked **Missed**; three consecutive failures or the emergency stop pause the routine.
- **Attachments &amp; notes:** drop or attach up to 8 files (5 MB each) into `uploads/`. Agents read text files up to 1 MB. Manage or forget shared notes in the right-hand **Panel**.

### Coding, terminal, and templates

- **Coder (`Ctrl+Alt+C`):** switch between **Code**, **Ask**, **Debug**, and **Review**. Uses CRLF-safe `fs.edit` writes, optional `.saydo/RULES.md` (or `RULES.md`), and the `vcs` tool (`status`, `diff`, `log`, single-file `restore`).
- **Live Terminal:** click **Terminal** in the chat header to stream agent `shell.exec` output live, run commands with a 1–60 minute timeout, scrub Vault secrets automatically, and click **Send to chat**.
- **Library &amp; skills:** save any agent, team, routine, plugin, or message to **Library** for secret-scrubbed JSON import/export. Save any answer as a draft skill with **Save as skill**, or run `saydo dream --dir <cell>` to turn recurring notes and failures into HMAC-signed draft `SKILL.md` / `RULES.md` candidates.
- **UI Canvas:** open **Plugins → UI Canvas** in Roam to edit sanitized HTML mockups across desktop and mobile (`393×852`) viewports and export `.edits.json` patches for Coder.

### Optional power-user settings and companion tools

- **Lean context &amp; stack detection:** set `"context_profile": "lean@1"` in `saydo.json` to cap the cached prefix at 8,000 tokens (up to 3 eager skills, with `.saydo/skill-triggers.json` routing deferred skills as `[ROUTED_SKILLS]`). `GET /api/state` also returns `detected_stack` for Rust, TypeScript/Next.js/Node.js, Python, Go, and PHP/Symfony.
- **Large tool output spilling:** oversized shell or MCP outputs are scrubbed, saved to `.saydo/dumps/` (capped at 1 MiB, last 100 kept), and summarized in the prompt with a head/tail preview and inferred JSON/JSONL schema.
- **GateGuard (`gate_guard`):** enable `"gate_guard": true` (or `SAYDO_GATE_GUARD=1`) so `ExecutionGate` requires a prior search — or code-graph caller check for public symbols — before first-touch edits, and blocks conflicting parallel edits in the same batch.
- **Destructive shell hard block:** set `"hard_block_destructive_shell": true` (or `SAYDO_HARD_BLOCK_DESTRUCTIVE_SHELL=1`) to refuse destructive shell commands even under allowed prefixes.
- **Workspace &amp; harness audit:** click **Check setup and privacy** in **Settings → Safety** or run `saydo doctor --dir <cell> --privacy --harness-audit` to inspect sandbox confinement, ledger health, local file sizes, configured endpoints, and external harness configs (`.claude/`, `.cursor/`, `.mcp.json`, skills, hooks).
- **Zero-config shield:** run `saydo proxy --shield` to put a loopback DLP and destructive-shell firewall in front of Claude Code, Codex, or Cursor.
- **Saydo as an MCP server:** run `saydo mcp setup <client>` (`claude-code`, `codex`, `cursor`, `claude-desktop`, `vscode`, with `--shell posix|powershell|cmd`) and `saydo mcp serve --dir <cell>` (optional `--desktop-observe`, `--desktop-control`, `--only-app <app>`).

## Provider, model, and effort per agent

Each agent can override three settings independently; anything left automatic follows the folder's main model and Element Tier (`Hydrogen` → `Carbon` → `Neon`).

| Setting | Automatic | Pinned |
| :--- | :--- | :--- |
| **Provider** | Folder's main model | Any of the 30 backends (wins over main model, except in demo mode). Only you can change a provider. |
| **Model id** | Tier's Gemini 4 model | Sent verbatim and stays fixed across tier escalations. Allowed characters: letters, digits, `. _ : / @ - [ ]`. |
| **Effort** | Follows tier (`low`, `medium`, `high`) | Model-supported levels only (`extra` supported on Gemini API, `agy`, `claude`, `codex`, `hermes`, `openclaw`, custom CLI; Claude 4.6 stops at `high`; OpenAI reasoning &amp; OpenRouter support `low`–`high`). |

- **Team override:** **Model for this team** applies to every member during turns in that team (external reviewers keep their own settings).
- **CLI flags passed:** `claude` (`--model`, `--effort`), `codex` (`--model`, `-c model_reasoning_effort=`), `hermes` (`chat -Q -q --model --reasoning`), `openclaw` (`agent --agent main --local --json --message --model --thinking`), `gemini` (`--model` only). `agy` always receives a resolved model id.
- **ACP agents** (`pi`, `claude-agent`, `cline`, `bob`, `kilo-cli`, `cursor`, `opencode-cli`) speak JSON-RPC 2.0 over stdio in a one-shot session per turn, streaming `agent_message_chunk` output and rejecting/canceling permission requests.
- **Cost accounting:** advisor consults run on the agent's provider with the advisor tier's model. Costs for non-Gemini providers or pinned models are estimated at Gemini tier rates; CLIs without token counts report `$0.00`.

## Desktop computer use and isolated container desktop

Saydo includes two ways for agents to see and operate a desktop — no separate desktop app needed:

1. **Host desktop computer use** (**Settings → Desktop**, off by default):
   - **Observe:** read monitors, window list, live UI controls, or privacy-redacted screenshots.
   - **Dry run:** validate simulated clicks, drags, typing, and hotkeys without moving the real cursor.
   - **Live control:** full mouse/keyboard control with an **Input Lease** so concurrent agents never interleave input (`input_wait_ms` is recorded in receipts).
   - **Windows tree-first mapping:** maps active controls into a compact 2D spatial grid (`click_element`, `type_element`) so most steps skip screenshots entirely.
   - **Safety guards:** password managers, OS security prompts, and Saydo's own windows are masked and blocked from input; high-impact actions (send, delete, pay, run, secret fields) pause for **Allow once**; optional app confinement (`desktop_only_apps`); **double-press `Esc`** (or click **Screen: Control**) to disarm instantly.
   - **Quick commands:** simple requests like "pause the video", "open a new tab", or "maximize the window" run immediately without a full agent turn (obeying Stop and disarm).

2. **Isolated Linux container computer** (`sbx-kit/computer/`):
   - Click **Computer** in the chat header to start or attach a local Linux desktop container (auto-detects Kiri `docker.exe` or Docker Desktop on Windows) with **Chromium**, **xterm Terminal**, **`pcmanfm` file manager**, and a scaled **noVNC** viewer.
   - Runs on loopback ports only with a persistent workspace volume, optional host workspace mount (`none`, `ro`, or `rw`), and a jailed file browser/upload/download panel (`/api/computer/files*`).
   - Fails closed when container mode is selected without a control URL or token, and routes fast-path desktop actions to the container instead of taking host snapshots.

## Voice mode (Windows only)

Press **Voice mode** to keep the microphone live until you press **Stop**. Needs a browser with Web Speech API support (Microsoft Edge or Google Chrome).

- **Hands-free conversation:** **Auto-send** submits after a short pause; **Speak** reads replies aloud in your chosen language and voice.
- **Interrupt and steer:** speak over the reply to change direction, say "stop" / "cancel" / "wait" to end active work, or queue the next prompt automatically while an agent runs.
- **Wake word:** filter input to follow a wake word (`saydo` by default; phonetic matches like "say do", "Saito", and 1-edit typos also trigger).
- **Cursor orb:** optional floating, click-through indicator next to your mouse (`Small`, `Medium`, `Large` under **Settings → Behaviour**).
- **Fast first reply:** warms up an `agy` worker on voice start when `agy` is the main model.

## How Saydo keeps costs down

- **Tier ladder:** starts on the cheapest model (`Hydrogen`), escalates to `Carbon` only when stuck or complex, and drops back when progress resumes.
- **Advisor consults:** asks the strongest model (`Neon`) one capped short question instead of escalating the entire task.
- **Stable prompt prefix:** rules, skill summaries, and tool definitions stay identical across turns and parallel workers to maximize provider KV-cache hits (prefix-drift warnings appear in receipts if changed).
- **Output trimming &amp; spilling:** clips large outputs, drops old tool outputs when context grows, and spills oversized non-`fs` outputs to `.saydo/dumps/`.
- **Reserved final answer &amp; hard limits:** holds back budget for a final summary turn with tools disabled, and checks dollar/token caps before every model call. Subscription CLIs (`agy`, `claude-code`, `codex-cli`, `chatgpt`) count as `$0.00` against budgets while displaying API-equivalent estimates in **By model**; local servers remain `$0.00`.

## Safety

- **Folder jail:** agents cannot access paths outside the active folder, including through symlinks.
- **Default-on OS sandbox + Denial Canary:** on Windows 11, Linux, and macOS, allowed shell commands run inside `rightkit-sandbox` (AppContainer + kill-on-close Job Object on Windows, Landlock + seccomp on Linux, Seatbelt on macOS), confining filesystem access and blocking network egress. Opt out with `"os_sandbox": false` in `saydo.json`. Run `saydo canary --dir <cell>` (or **Verify Sandbox** in Settings → Safety) to test outside read/write and network denial and record the result in `.saydo/ledger.jsonl`.
- **Formally verified policy core (`saydo-sentinel`):** 5 Kani proofs in `crates/saydo-sentinel/src/proofs.rs` verify `read_only()` non-escalation, command-prefix token boundaries, domain-suffix anti-spoofing, fail-closed `SecretVault` target checks, and overflow-safe `EgressQuota` bounds.
- **Signed tool calls &amp; zeroized secrets:** model-emitted tool calls are HMAC-SHA256 bound to a monotonic sequence number and canonical argument hash (`CommandAuthority` / `CommandVerifier`, with the hidden zero-secret `saydo __privsep-tools` pipe worker). Vault secrets and session keys zeroize on drop.
- **Allowlist &amp; destructive command holds:** only allowlisted prefixes execute. Known destructive forms (`rm`, `del`, `Remove-Item`, `git push --force`, `git reset --hard`, `git clean`, `git branch -D`, `git restore`, `find -exec`/`-delete`, `taskkill`, `shutdown`, `format`, `git -c` overrides, or wrappers via `cmd`/`powershell`/`bash`/`sh`) pause for **Allow once** using a per-session random capability token (unauthenticated `127.0.0.1` POSTs receive `403`). Unattended routines and CLI runs deny them automatically.
- **Write-protected rules &amp; prompt-tag escaping:** `saydo.json`, `.saydo/`, `.git`, and active skills are read-only to agents. Forged section tags are escaped before reaching local CLIs, and `memory` refuses to store credentials.
- **Offline `SKILL.md` scanner (`saydo skill scan`):** checks drafts and active skills with zero external dependencies for prompt injection, invisible/bidi Unicode, forged tags, pipe-to-shell RCE, credential harvesting, exfiltration sinks, tampering, and covert MCP tool poisoning. Scores `0–100` (`PASS` / `WARN` / `BLOCK`; default block threshold `60`).
- **Hash-chained ledger:** every model call, tool call, approval, revert, and refusal is appended to `.saydo/ledger.jsonl` and checked against an external tip checkpoint (`%APPDATA%\saydo\ledger-checkpoints\` on Windows, `~/.config/saydo/ledger-checkpoints/` on Linux/macOS).

### Privacy and GDPR readiness

Saydo helps support key technical measures under the EU GDPR (compliance always depends on your legal basis and chosen model provider):

- **Privacy by design (Art. 5, 25):** no Saydo cloud, no accounts, no cookies, no telemetry; keys and Vault secrets stay in memory.
- **Local-only option (Art. 44–49):** pair with Ollama, LM Studio, or `llama.cpp` to keep all prompts and files on your machine. Cloud providers receive data directly under your own agreement.
- **Security &amp; DLP (Art. 32):** `saydo proxy` blocks leaked secrets and custom `--block-keyword` terms before requests leave `127.0.0.1`.
- **Erasure &amp; portability (Art. 17, 20):** everything is plain files in one folder — forget individual notes in the Panel or delete `.saydo/` anytime.
- **Accountability (Art. 5(2), 30):** offline-verifiable SHA-256 hash-chained log (`saydo ledger verify`).

### Loopback safety proxy (`saydo proxy`)

<table>
<tr>
<td width="96" align="center" valign="middle">
<img src="docs/assets/clay-shield.webp" alt="Saydo Shield safety proxy avatar" width="84" height="84" />
</td>
<td valign="middle">
Protect external coding agents (Claude Code, Codex, OpenCode, Gemini CLI) without a root CA certificate or MITM proxy. <code>saydo proxy</code> runs on <code>127.0.0.1:8788</code> between your agent and the model API with outbound DLP scanning, inbound tool-call interception (JSON and SSE), egress quotas, host pinning, and audit logging.
</td>
</tr>
</table>

```mermaid
flowchart LR
    A["External Coding Agent<br/>(Claude Code, Codex, OpenCode, Gemini CLI)"] -->|"1. Request<br/>ANTHROPIC / OPENAI / GEMINI BASE_URL"| B["Saydo Loopback Proxy<br/>127.0.0.1:8788"]

    subgraph Outbound["Outbound Guard (Request)"]
        B --> O1["Budget &amp; Circuit Breaker<br/>+ Prefix-Drift Check"]
        O1 --> O2["DLP Secret Scanner<br/>Vault leaks · API keys · PEM · keywords"]
        O2 -->|"Flagged (block mode)"| O3["403 payload_blocked"]
        O2 -->|"Clean + Vault {{SECRET:...}}"| U["Upstream Model API<br/>Anthropic · OpenAI · Gemini"]
    end

    subgraph Inbound["Inbound Guard (JSON &amp; SSE Response)"]
        U -->|"2. Model reply / tool calls"| I1["Tool-Call Safety Guard<br/>RCE · Exfil · Sandbox probe ·<br/>Tamper · Persistence · SentinelPolicy"]
        I1 -->|"Unsafe tool call (block mode)"| I2["Swap tool_use / tool_calls<br/>for safe text refusal notice"]
        I1 -->|"Safe"| I3["Pass through unchanged"]
    end

    I2 --> A
    I3 --> A
    O3 -.-> L["Audit Trail<br/>/events · JSONL · .saydo/ledger.jsonl"]
    I2 -.-> L
```

- **Outbound DLP:** catches raw Vault secrets, PEM keys, Anthropic/OpenAI/GitHub/AWS/Google/Slack/Stripe/Hugging Face tokens, and custom `--block-keyword` matches (`403 payload_blocked` in `block` mode, alerts in `log` mode).
- **Inbound tool-call firewall:** inspects `tool_use` (Anthropic), `tool_calls` (OpenAI), and `functionCall` (Gemini) across JSON and SSE responses for RCE pipes, destructive commands, credential access/exfiltration, metadata probes, audit/eval tampering, detached persistence, and workspace policy violations.
- **Egress quotas &amp; DNS rebinding defense:** enforces `--max-egress-bytes` (default 32 MiB) and `--max-egress-requests` (default 1,024), optional `--pin-host`, fail-closed loopback `Host`/`Origin` checks, and connect-time `SafeDnsResolver`.
- **Observability:** check `/health` and `/events`, enable the **ProxyWatch** plugin for a live verdict histogram, write `--log-jsonl`, or pass `--dir <cell>` to chain events into `.saydo/ledger.jsonl`.

```powershell
# Block mode chained to a workspace ledger and policy:
saydo proxy --upstream https://api.anthropic.com --port 8788 --dir ./saydo-cell

# Log-only mode with JSONL output and a rule allowance:
saydo proxy --upstream https://api.openai.com --mode log --log-jsonl proxy.jsonl --allow-rule persistence.background_spawn

# Point your external agent at the proxy:
$env:ANTHROPIC_BASE_URL = "http://127.0.0.1:8788"
$env:OPENAI_BASE_URL    = "http://127.0.0.1:8788/v1"
```

### Security CI

The [Security workflow](.github/workflows/security.yml) runs on every push, pull request, weekly Monday schedule, and manual dispatch:

- `cargo audit` checks `Cargo.lock` against RustSec.
- `gitleaks` scans the full git history for committed secrets.
- `proxy_benchmark.rs` verifies 32/32 adversarial catch rate, 0% false positives, and sub-millisecond scan latency.
- `cargo kani -p saydo-sentinel` checks all 5 formal proofs in `crates/saydo-sentinel/src/proofs.rs`.

<!-- security-results:start -->
| Check | Result |
| :--- | :--- |
| Dependency advisories (`cargo audit`) | Pass: no known vulnerabilities in 345 crates (1 allowed warning) |
| Committed secrets (`gitleaks`) | Pass: no secrets in the git history |
| Proxy safety & DLP benchmark (`saydo proxy`) | Pass: 100% adversarial catch (32/32), 0% false positives (17/17) |
| Formal verification (`cargo kani -p saydo-sentinel`) | Pass: 5/5 `saydo-sentinel` proofs verified |

Last checked 2026-12-28 on the default branch ([run](https://github.com/HayderHekmat/saydo/actions/runs/52389756364)).
<!-- security-results:end -->

### Proxy speed and UTP v0.2 benchmarks

Every tagged release runs the [Release workflow](.github/workflows/release.yml) benchmark suite and updates the table below automatically.

<!-- benchmark-results:start -->
#### Saydo Loopback Proxy Overhead Latency (`saydo proxy`, release build)

| Stage | p50 (µs) | p95 (µs) | p99 (µs) |
| :--- | ---: | ---: | ---: |
| Outbound DLP scan (~4 KB) | 9 | 14 | 19 |
| Inbound JSON tool-call guard | 1 | 2 | 3 |
| Inbound SSE tool-call guard | 2 | 4 | 4 |
| End-to-end loopback HTTP round-trip | 42 | 57 | 74 |

#### UTP v0.2 Protocol Offline Benchmark (`utp-bench --mode offline`, `o200k_base`)

| Configuration | Avg Input Tok | Avg Output Tok | Avg Total Tok | Savings vs `B1_JSON_INLINE` | Avg Parse+Seal (µs) |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `B1_JSON_INLINE` | 408,029.2 | 3,525.0 | 411,554.2 | 0.00% | 0.00 |
| `B2_JSON_MIN` | 405,100.0 | 1,143.8 | 406,243.8 | 1.29% | 0.00 |
| **`UTP_FULL`** | 9,482.8 | 1,683.5 | 11,166.2 | 97.29% | 10.79 |
| `UTP_NO_REF` | 399,890.8 | 1,462.0 | 401,352.8 | 2.48% | 10.47 |
| `UTP_NO_PROC` | 10,211.9 | 2,412.8 | 12,624.7 | 96.93% | 11.10 |

Paired Wilcoxon signed-rank (`B1_JSON_INLINE` vs `UTP_FULL`, $n = 12$ matched tasks): $W = 0.00$, median diff $= +111,271.0$ tokens, Benjamini-Hochberg $q = 0.002807$. Peak offline scaling at $N = 40$, $P = 8000\text{ B}$: **78.24x** (98.72% fewer tokens).

#### Live Multi-Turn Saydo Integration (Claude Sonnet 5.6, 32/32 tasks verified)

- **Loss-free tool-output references (UTP v0.2 in Saydo):** solved **32/32** tasks (100%), cut 12-message heavy-chat cost by **28%** (`$0.243` → `$0.175`) and wall-clock time from **47s → 41s** while preserving prompt caches and CLI session resume. See [`docs/utp-protocol.md`](docs/utp-protocol.md).

Last measured 2026-12-28 on release `v0.16.2` ([run](https://github.com/HayderHekmat/saydo/actions/runs/52410527585)).
<!-- benchmark-results:end -->

## Remote access

By default Saydo binds `127.0.0.1` with no login and rejects cross-origin requests. To reach it from another machine:

```powershell
# Windows (PowerShell)
$env:SAYDO_UI_ALLOW_REMOTE = "1"
$env:SAYDO_UI_HOSTS = "box.example"
$env:SAYDO_UI_TOKEN = "at-least-16-characters" # omit to print a random token on start
saydo ui --host 0.0.0.0 --port 8787 --dir ./my-cell --no-open
```

```bash
# Linux / macOS
SAYDO_UI_ALLOW_REMOTE=1 SAYDO_UI_HOSTS=box.example SAYDO_UI_TOKEN=at-least-16-characters \
  ./saydo ui --host 0.0.0.0 --port 8787 --dir ./my-cell --no-open
```

Open `http://box.example:8787/?token=...` once (or enter the token on the login screen). Saydo speaks plain HTTP, so place a TLS reverse proxy in front on untrusted networks.

## Command line

```powershell
# Run one task (add --simulate for offline demo, or --byoa for a local CLI)
saydo run "Summarize this folder" --dir ./demo-cell --simulate
saydo run "Review src/lib.rs" --dir ./demo-cell --byoa claude-code --model opus --effort high

# Fork parallel workers on one shared prompt prefix
saydo fork "Analyze module A" "Analyze module B" --dir ./demo-cell --simulate

# Skills & offline security scanner
saydo template
saydo template tdd --dir ./demo-cell
saydo skill scan ./demo-cell
saydo skill scan ./demo-cell/skills/drafts/my-skill/SKILL.md --threshold 30 --json

# Library templates (agents, teams, goals, workflows, plugins)
saydo library list --kind team
saydo library apply security-auditor --dir ./demo-cell
saydo library export team-red-blue > team-red-blue.json
saydo library import team-red-blue.json

# Verify or export the hash-chained activity log
saydo ledger verify --dir ./demo-cell
saydo ledger reset-checkpoint --dir ./demo-cell
saydo ledger export-sharegpt --dir ./demo-cell --out trajectory.jsonl

# Safety proxy, sandbox canary, and workspace diagnostics
saydo proxy --shield
saydo proxy --upstream https://api.anthropic.com --port 8788 --dir ./demo-cell --pin-host api.anthropic.com
saydo canary --dir ./demo-cell
saydo doctor --dir ./demo-cell --privacy --harness-audit

# Expose Saydo's gated tools over stdio MCP
saydo mcp setup claude-code --dir ./demo-cell --shell powershell
saydo mcp serve --dir ./demo-cell --desktop-observe

# Workspace status, version info, and offline Dream consolidation
saydo status --dir ./demo-cell
saydo about
saydo dream --dir ./demo-cell
```

## Files in a workspace folder

| Path | Contents |
| :--- | :--- |
| `saydo.json` | Allowed commands, spending limits, advisor mode, sandbox toggle, MCP servers, webhooks, routines, code-graph project, UTP &amp; context profile |
| `.saydo/agents.json` | Agent roster: name, role, kind, model overrides, budget, allowed write paths, avatar |
| `.saydo/chats/<id>.jsonl` | Chat history per agent (and `crew.jsonl` for Team Room) |
| `.saydo/ledger.jsonl` | Hash-chained activity log |
| `.saydo/blobs/` | Content-addressed pre-edit snapshots for one-click **Revert** |
| `.saydo/dumps/` | Scrubbed, spilled large tool outputs (up to 1 MiB each, last 100 kept) |
| `.saydo/board.json` | Shared whiteboard items for **Roam** (last 2,000 items) |
| `.saydo/plugins/<id>/` | Plugin manifests (`plugin.json`) and static assets |
| `.saydo/routine-runs.json` | Recent run history for scheduled routines |
| `.saydo/MEMORY.md`, `USER.md`, `episodes.jsonl` | Shared notes and episodic observations |
| `.saydo/IDENTITY.md`, `HEARTBEAT.md`, `RULES.md` | Optional SaydoClaw identity/schedule and folder rules (root fallbacks work too) |
| `uploads/` | Files attached to chat messages |
| `skills/<name>/SKILL.md` | Active skills (`skills/drafts/` holds unapproved drafts) |

## MCP servers and webhooks

Configure integrations under **Settings → Integrations**.

### MCP servers

Ready-made presets include Context7, DeepWiki, Microsoft Learn, AWS Knowledge, Cloudflare Docs, Exa, Firecrawl, Hugging Face, GitHub, **Apify** (API token + Standby Server Actors + 5 scraping templates), **Zapier**, and **n8n** — or add any stdio or Streamable HTTP MCP server. Tokens stay in memory only (shown as **Token needed** after restart). Browser-OAuth-only MCP servers (such as hosted `mcp.make.com/v2`, Linear, Notion, or Sentry) are not supported yet.

<table>
<tr>
<td width="50%">
<img src="docs/img/apify-integrations.png" alt="Settings Integrations filtered to Apify showing 5 scraping templates with Use template and Connect server buttons" width="100%" />
<br /><sub><strong>Settings → Integrations (Apify):</strong> preset card with 5 example templates and one-click connection buttons.</sub>
</td>
<td width="50%">
<img src="docs/img/apify-library.png" alt="Library filtered to Apify showing the Apify Scraper agent and 5 goal templates" width="100%" />
<br /><sub><strong>Library (Apify &amp; Scraping):</strong> <code>Apify Scraper</code> agent plus 5 schema-pinned goal templates.</sub>
</td>
</tr>
</table>

You can also define servers directly in `saydo.json`:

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

Local stdio servers must live outside the project folder; HTTP headers resolve `{{SECRET:...}}` from the Vault for that host; `read_only_tools` restricts what Plan mode and advisors may call.

### Webhooks (Make, Zapier, n8n, custom)

- **Outbound (`webhook` tool: `list`, `send`):** presets for Make, Zapier, n8n, or any HTTP POST URL with optional Bearer token, custom header, or HMAC-SHA256 signing (`X-Saydo-Signature-256`). Blocked in read-only mode.
- **Inbound (`POST /api/webhooks/{id}`):** triggers an agent or team from an external workflow using `{{payload}}`. Fails closed without an enabled secret (12+ chars) and matching Bearer, `X-Webhook-Secret`, or HMAC signature. Returns `202 Accepted` (256 KB body limit). Cloud callers need a tunnel (Cloudflare Tunnel, Tailscale Funnel, ngrok).

### Automation templates

Open **Library → Automation** for **`SaydoN8n`** (n8n workflows), **`SaydoZ`** (Zapier), and **`Lead Team`** (`Coordinator`, `Researcher`, `SaydoN8n`, and read-only `Advisor`).

## Architecture

One Rust workspace (`unsafe_code = "forbid"`) with seven crates, plus optional `utp-workspace/` and `sbx-kit/`:

```text
crates/
├── saydo-core/          # domains, tiers, budgets, SHA-256 hash-chained ledger
├── saydo-sentinel/      # permissions, path jail, ExecutionGate, desktop guard, SecretVault, SKILL.md scanner, Kani proofs
├── saydo-gemini/        # stable prompt prefix, 30 provider/CLI/ACP adapters, catalog, retries, drift guard
├── saydo-tools/         # fs, shell, vcs, memory, skill, MCP client/server, webhooks, desktop/UI tree, canary, templates
├── saydo-orchestrator/  # agent loop, tier routing, advisor, review, compaction, fork, heartbeat scheduler
├── saydo-ui/            # axum server, loopback DLP proxy, library, routines, doctor, Roam, embedded web UI
└── saydo-cli/           # the `saydo` binary
```

See [`GLOSSARY.md`](GLOSSARY.md) for canonical terms and [`docs/brand-guidelines.md`](docs/brand-guidelines.md) for UI rules.

## Design principles

- **Small core toolset, extensible via MCP:** agents use `fs`, `shell`, `vcs`, `memory`, `skill`, `mcp`, and `webhook` rather than dozens of brittle single-purpose tools.
- **Layered safety by default:** memory-only secrets, folder jail, OS-level sandboxing, formally verified policy invariants, offline `SKILL.md` scanning, and a loopback DLP/tool-call proxy.
- **Human authority:** plan-first approval, destructive-command holds, one-click hash-checked revert, and plugin approval before execution.
- **Plain files, zero lock-in:** readable JSON/Markdown/JSONL files in your folder that work cleanly with Git and switch across 30 model backends.

Third-party assets and adapted MIT skill templates are credited in [`NOTICE.md`](NOTICE.md).

## Known limits

**Models, sign-in &amp; streaming**
- Automated tests use demo mode and local mock servers; live Gemini, Anthropic, OpenAI-compatible (`opencode`, `kilo-code`, `deepseek`, `mistral`, `xai`, `vercel-ai-gateway`, `lmstudio`, `llama-cpp`), and ACP coding-agent calls are not exercised in CI.
- Browser sign-in works for OpenRouter (keys expire per consent, usually 30 days; reload cancels a pending 5-minute wait) and ChatGPT plans (follows OpenAI's open-source flow; ID token is not verified; answers arrive whole rather than streamed). Claude.ai browser sign-in is not offered — use the `claude` CLI instead.
- Replies arrive whole rather than word by word. ACP presets open a fresh one-shot session per turn.
- Model/effort flags for `codex` and `gemini` follow published docs; `fork` on the CLI has no `--model` or `--effort`.

**Safety, sandbox &amp; proxy**
- Destructive-command holds match known command forms and do not parse scripts; keep `"os_sandbox": true` (default) so allowed interpreters stay jailed without network access.
- `saydo proxy` is single-user loopback only (no TLS MITM or WebSocket inspection; clients must override base URL). SSE responses are buffered to inspect tool calls before forwarding. DLP and tool-call rules use deterministic patterns (no judge LLM).
- External ledger checkpoints (`ledger-checkpoints/`) and Dream HMAC keys (`dream-provenance.key`) live under your user profile folder, so a process with write access to both the workspace and profile could rewrite both. Scratch folders inside `std::env::temp_dir()` skip external checkpoints; use `saydo ledger reset-checkpoint` if you intentionally delete `.saydo/`.
- Dream replay evaluation (`LearningPipeline::evaluate_candidate`) detects explicit tool-ban directives (`deny_tool:`, `never call <tool>`, etc.), not indirect prose. Quarantined `RULES.md` drafts must be copied manually.
- Approved `widget`, `sidebar`, and `panel` plugins run with `allow-scripts allow-same-origin` to call local Saydo APIs — only approve plugin code you trust. `overlay` iframes use `allow-scripts` only with `pointer-events: none`.

**Desktop, voice &amp; UI**
- Voice mode requires browser speech recognition (Edge or Chrome; not Firefox), which may send audio to the browser vendor's speech service. **Saydo voice** and the cursor orb are Windows-only.
- Tree-first UI control inspection (`controls`, `click_element`, `type_element`) is Windows-only; Linux and macOS fall back to screenshots. Quick desktop shortcuts are not covered by headless tests.
- Live SSE updates keep one connection per open tab; browsers limit plain HTTP connections to ~6 per origin.
- The chat **Terminal** is one-shot piped execution (not an interactive PTY) with a 256 KB buffer and runs with your local user permissions (protected by CSRF/DNS-rebinding checks and `--token` when remote).

**Concurrency, files &amp; MCP**
- Do not run `saydo ui`, `saydo proxy`, or `saydo mcp serve` concurrently against the same `--dir` if both write to `.saydo/ledger.jsonl`.
- Unattended `saydo mcp serve --desktop-control` sessions refuse actions that require an interactive **Allow once** card.
- In Team Room, a **Second opinion** `REVISE` verdict is displayed without auto-revising.
- Receipt diffs show one block from first to last changed line (max 200 lines). Files modified indirectly by shell or MCP tools are not hashed.
- Attached files remain in `uploads/` until deleted manually; images and PDFs are stored but agents only read text files up to 1 MB.
- `vcs` is tested against `git 2.40.0`; git older than 2.38 lacks `safe.bareRepository=explicit`.
- Team **Works in** discovery only searches folders opened in the current session, and removing a team leaves its git worktree/branch intact.
- **Stop** cannot cut off an in-flight shell command, advisor consult, or second opinion (desktop `sequence`/`wait` stops before the next step). Stopped provider requests may still be billed.
- Remote access uses one shared token over plain HTTP. `Roam` keeps the latest 2,000 board items. `.saydo/dumps/` caps files at 1 MiB (pruned to 100).

## Checks

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Opt-in integration checks:

```powershell
# Real code-graph round trip (requires codebase-memory-mcp)
$env:SAYDO_MCP_E2E = "1"; cargo test -p saydo-tools real_code_graph -- --nocapture

# Live Gemini API call (requires key, spends a few tokens)
$env:GEMINI_API_KEY = "..."; $env:SAYDO_GEMINI_E2E = "1"
cargo test -p saydo-orchestrator live_gemini -- --nocapture
```

Browser smoke test (Node 22+ and Chrome or Edge, zero npm packages):

```powershell
cargo run -p saydo-cli -- ui --port 8791 --dir ./tmp-smoke-cell --no-open
node scripts/ui-smoke.mjs "C:/Program Files/Google/Chrome/Application/chrome.exe" http://127.0.0.1:8791 ./tmp-smoke-out
```

For Stop/queue checks, run with `$env:SAYDO_DEMO_DELAY_MS = "6000"` and pass `stop` as the fourth argument. For dependency advisories, run `cargo audit`.

## Support Saydo

Saydo is free and Apache-2.0 open source — no license keys, no account, no telemetry. If it helps your work:

- [Sponsor on GitHub](https://github.com/sponsors/HayderHekmat)
- [Become an Early Supporter (€19 one-time on Polar)](https://buy.polar.sh/polar_cl_jfhUNCulcH6whkwhsfKBCe7SjMmVl6sbYDfO81Pjz0l)

For team support or retainers, open a [discussion](https://github.com/HayderHekmat/saydo/discussions) or visit the [project page](https://hayderhekmat.github.io/saydo/).

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request. Report security vulnerabilities via [SECURITY.md](SECURITY.md), not a public issue.

## License

Saydo is licensed under the [Apache License 2.0](LICENSE). Adapted MIT skill templates are credited in [`NOTICE.md`](NOTICE.md).
