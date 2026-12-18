# Valence

**A team of AI agents that works inside one folder on your computer, asks before it changes anything, and shows you a receipt for everything it did.**

![The team room in Valence: the list of agents, the room's opening question and the message box](docs/img/team-room.png)

## What Valence is

Valence is an agent harness for Gemini 4, written in Rust. You start one program, it opens a page in your browser, and you talk to a small team of agents:

- A **co-worker** reads and writes files and runs the commands you have allowed.
- An **advisor** only reads, and gives a second opinion.
- The **team room** lets several of them answer one request side by side.

The agents work in one folder that you choose, for example a code repository. Everything Valence stores about that folder (chats, notes, skills, the activity log) is a plain file inside it.

Valence is a local program with a browser UI. It is not a hosted service, and it is not a desktop app with an installer: you build it from source and it serves the UI on `127.0.0.1`.

## Why choose Valence

- **Nothing changes before you agree.** With **Plan first** the agent looks around read-only and proposes steps. You approve, edit or decline the plan. Until then it cannot write a file or run a command.
- **You can check what happened.** Every reply has a receipt: the model used, the cost, each step, the exit code of each command, and for each file written its SHA-256 before and after with the exact diff. The same records go into a hash-chained log that you can verify.
- **The bill stays small and bounded.** A task starts on the cheapest model and moves up only when it is stuck. A stuck agent can ask the strongest model one short question instead of moving the whole task there. Every agent and every task has a spending limit that is checked before each model call.
- **Safe defaults.** Agents cannot leave their folder, can only run commands whose prefix you allowed, never see your secrets, and cannot edit their own rules. The server answers the local machine only unless you set up remote access.
- **You stay in control while it runs.** **Stop** ends a running reply and keeps what was already done. A reload of the page does not interrupt a run.
- **Small and inspectable.** One Rust binary with the UI inside it. No Node, no Docker, no database, no unsafe code (`#![forbid(unsafe_code)]`).
- **Try it without an account, or use your local subscription CLI.** Without an API key or local CLI the UI runs in demo mode with scripted replies. If you have Antigravity (`agy`), `gemini`, `claude`, or `codex` installed locally (e.g., on a Google AI Pro plan), Valence auto-detects it as a Bring-Your-Own-Agent (BYOA) CLI backend.

### When it is not the right choice

- You need direct cloud APIs for providers other than Gemini without going through a local BYOA CLI. Valence talks directly to Gemini 4 APIs, or invokes a local BYOA CLI (`agy`, `gemini`, `claude`, `codex`, or custom).
- You want a desktop or mobile app with an installer. Valence runs in the browser and is built from source.
- You want ready-made connections to mail, calendars or chat tools. Valence has files, commands and MCP servers that you list in a config file.
- Several people need their own accounts. Remote access is one shared token.

The limits are listed in full under [Known limits](#known-limits).

## Install

You need:

- **Git** and a current stable **Rust** toolchain from [rustup.rs](https://rustup.rs). Valence is built and tested with Rust 1.98 and uses the 2024 edition.
- A **Gemini API key** *or* a local BYOA agent CLI (`agy` for Google AI Pro, `gemini`, `claude`, `codex`) for live answers. Demo mode works without either.
- Optional: `codebase-memory-mcp` installed on the machine if you want the **Code graph** switch.

Valence is developed and tested on Windows 11. Linux and macOS are untested.

```powershell
git clone https://github.com/HayderHekmat/valence
cd valence
cargo build --release -p valence-cli
```

The program is then at `target\release\valence-cli.exe`. There is nothing else to install.

## First use

1. **Start it** and name the folder the agents should work in. The folder is created if it does not exist.

   ```powershell
   .\target\release\valence-cli.exe ui --dir C:\path\to\your-project
   ```

   The UI opens at `http://127.0.0.1:8787`. Leave the terminal open; Ctrl+C stops Valence. Use `--port` for another port and `--no-open` to keep the browser closed. From a source checkout, `cargo run -p valence-cli` does the same with a `valence-cell` folder.

2. **Look around in demo mode.** Pick **Verifier** in the sidebar, tick **Plan first**, type a request and press **Send**. You get a plan card.

   ![A plan card that waits for approval, with Approve and run, Edit plan and Decline](docs/img/plan.png)

3. **Approve the plan**, then open **Receipt** under the reply.

   ![A receipt with file hashes, the exact diff and a command's exit code](docs/img/receipt.png)

   *The receipt in this picture shows sample data. The demo agent writes no file.*

4. **Connect live execution** under **Settings**, General: either paste a Gemini API key (kept in memory only, or set `GEMINI_API_KEY` before starting Valence), or pick **BYOA CLI (local subscription)** if `agy`, `gemini`, `claude`, or `codex` is installed on your machine. In **Auto** mode, Valence uses your API key if set, else your configured local BYOA CLI (such as `agy` on Google AI Pro), else Demo mode.

5. **Allow the commands** your agents may run under **Settings**, Safety. A command is refused unless it starts with a prefix on that list.

6. **Give real work.** Type a request to one agent, or open the **Team room** and mention several with `@name`. While an agent works you can press **Stop**. **Attach** copies files into the folder for the agents to read.

## What you can do

| You want to | Do this |
| :--- | :--- |
| Give one agent a task | Pick it in the sidebar and type |
| See the plan before anything changes | Tick **Plan first**. The agent looks around read-only and proposes steps. The plan card shows its revision, its owner and whether it still waits. Press **Approve and run**, **Edit plan** (you say what to change and get a new revision) or **Decline** |
| See who is working and what waits for you | **Room activity**, the line under the top bar. A chat with a plan waiting is marked **Needs you** in the sidebar |
| Get a second opinion on an answer | Tick **Second opinion**. An advisor reviews the answer; if it asks for changes, the co-worker revises once |
| Ask several agents at once | Open the **Team room** and mention them with `@name`, or `@all`. They see the earlier room messages. **Plan first** works there too, and **Second opinion** gives one review of the whole round |
| Work in two chats at once | Just switch chats: each chat waits for its own reply, and a dot marks the ones still working |
| Add, edit or remove an agent | **+ Agent** in the sidebar, or click the agent's name in the top bar. Choose type, tier, spending limit and icon |
| Give an agent its own provider, model or effort | In the same dialog: **Provider** (Gemini API or one of the local CLIs), **Model id** and **Effort**. Each one left on automatic follows the chat's engine and the tier. See [Provider, model and effort per agent](#provider-model-and-effort-per-agent) |
| Let agents work in other programs | Settings, General, **Screen agent (Freefall)** (needs Freefall installed). Co-workers can then hand a task to Freefall, which sees the screen and clicks and types. See [Screen agent](#screen-agent-freefall) |
| Let agents look up code structure | Settings, General, **Code graph** (needs `codebase-memory-mcp` installed on the machine). Switching it on indexes the folder; **Index this folder again** refreshes it |
| Give agents a working method | Settings, Skills, **Ready-made skills**: `tdd`, `diagnosing-bugs`, `grilling`, `code-review`, `domain-modeling`, `research` |
| See what happened and what it cost | Open the **Receipt** under a reply: model, cost and each step. A file written with the file tool shows its SHA-256 before and after and the exact diff, a command its exit code, each with the number of the activity-log entry that holds the same receipt. Files changed by a command or by an MCP tool are not hashed and have no diff. The **Side panel** has Notes, Map (who called what, tokens, cost) and Activity (the tamper-evident log) |
| Reuse the way a task was done | **Save as skill** under the answer fills in the skill form. It is saved as a draft; agents use it after you press **Start using** |
| Remove something an agent noted | Side panel, Notes, **Forget** next to the note |
| Stop an agent that is working | **Stop** in the working row. The model call in flight is cut off; a tool call that has started finishes first and stays in the log. What ran before the stop is kept and shown in the receipt |
| Give agents a file | **Attach** under the message box, or drop or paste files there. They are copied into `uploads/` in the folder and the message names their paths. Up to 8 files of 5 MB each. Agents read text files up to 1 MB with the file tool; images and PDFs are stored but agents cannot read them |
| Reuse or copy a message | Hover a message: **Copy**, and **Edit as new** on your own messages |
| Find a chat | **Filter chats** in the sidebar. Each chat shows its last message |

## Use it from another machine

The server listens on the local machine only, without a login. Requests from another host or another website are refused.

To reach it from another machine, bind another address and set three things:

```powershell
$env:VALENCE_UI_ALLOW_REMOTE = "1"
$env:VALENCE_UI_HOSTS = "box.example"          # names or addresses people will type; not needed when --host is one
$env:VALENCE_UI_TOKEN = "at-least-16-characters" # leave unset to get a random token printed at start
cargo run -p valence-cli -- ui --host 0.0.0.0 --port 8787 --dir ./my-cell --no-open
```

Open `http://box.example:8787/?token=...` once, or type the token into the login page; the browser keeps the login in a cookie. In the address, characters such as `+` and `&` have to be percent-encoded; the login page does that itself. Requests without the token, or addressed to a name that is not listed, are refused. The server speaks plain HTTP, so put a TLS proxy in front on a network you do not control.

## How it keeps the bill down

- **Cheap model first.** A task starts on Hydrogen, moves to Carbon when it gets stuck or the work is complex, and drops back when things go well again.
- **Advisor instead of escalation.** With the advisor set to automatic (the default for new folders), a stuck agent asks the strongest model one short question and keeps working on the cheap one. Consults are capped per task.
- **Stable prompt prefix.** Rules, skill summaries and tool definitions are identical on every turn, so the provider's prefix cache can hit. The final answer turn keeps the tool definitions and switches tool calling off. Parallel workers, and the agents in the team room, share the same prefix.
- **Less tool output in the prompt.** Long tool results are clipped to head and tail, and old tool output is dropped from the conversation once it grows large. The side panel shows roughly how many tokens that kept out.
- **Skills load on demand.** Only a one-line summary per skill is always in the prompt.
- **A final answer is reserved.** Part of each budget, in dollars and in tokens, is held back, so an agent that runs low stops using tools and answers with what it has instead of failing. The reserve grows when single turns are expensive.
- **Hard limits.** Every agent and every task has a spending limit that is checked before each model call.

## Safety

- Agents work inside one folder. Paths that leave it are refused, including through symlinks.
- Shell commands must start with a prefix on your allow list. Everything else is refused.
- Plan mode and advisors are read-only: no file writes, no commands, no changes to the shared memory, and on an MCP server only the tools marked read-only.
- Agents cannot edit their own rules: `valence.json`, `.valence/`, `.git` and installed skills are write-protected. New skills drafted by agents wait as drafts until you press **Start using**.
- Secrets never reach the model. Agents write `{{SECRET:name}}`; the real value is filled in only for the tool and command you allowed, and is scrubbed from the output.
- Every model call, tool call and refusal goes into a hash-chained log (`.valence/ledger.jsonl`) that you can verify and export.

## Provider, model and effort per agent

Every agent can pin three things. Whatever is left on automatic behaves as before.

| Setting | Automatic | Pinned |
| :--- | :--- | :--- |
| Provider | The chat's engine: the Gemini API with a key, else the folder's BYOA CLI | `gemini-api`, `agy`, `gemini-cli`, `claude-code`, `codex-cli` or `custom`. It wins over the chat's engine, except in demo mode |
| Model id | The tier's Gemini 4 model, which changes when the tier steps up | Sent as given. It stays in place when the tier steps up; the tier still drives the steering notes and the advisor |
| Effort | Follows the tier: low, medium, high | `low`, `medium`, `high` or `extra` on every turn |

- An agent with its own provider needs neither a Gemini key nor the folder's CLI, so a team can mix backends: one agent on Claude Code, one on the Gemini API.
- What each CLI receives: `claude` gets `--model` and `--effort`; `codex` gets `--model` and `-c model_reasoning_effort=`; `gemini` gets `--model` only, it has no effort flag. They get these only when the agent pins them; unpinned, each CLI runs on its own defaults. `agy` always gets a model id, built from tier and effort unless one is pinned.
- An advisor consult runs on the agent's provider with the advisor tier's model, not the agent's pinned model. A second opinion uses the reviewing agent's own settings.
- Cost and the spending limit are counted at the tier's Gemini price. With another provider or a pinned model that figure is an estimate, and a CLI that reports no token counts is counted as zero.
- Agents can set `model` and `effort` on other agents through the `agents` tool. Only you can set a provider: it decides which program runs on your machine.
- A model id may hold letters, digits and `. _ : / @ - [ ]`. Anything else is refused, since the id becomes a command-line argument.

## Screen agent (Freefall)

[Freefall](https://github.com/walidboulanouar/freefall) (MIT) is an open-source voice and screen agent that presents itself as an alternative to OpenAI Skydive. Valence does not copy it. It talks to an installed Freefall through Freefall's own MCP server (`freefall mcp`), the same way it talks to the code graph.

With the switch on, co-workers can call `freefall_run_task` (hand over a task in plain words), `freefall_task_status` and `freefall_tasks` (follow it), `freefall_decide` (ask a question about what is on screen), `freefall_act` and `freefall_point` (single steps), `freefall_stop` and `freefall_set_mode`. Advisors and plan mode can call only the four that look and report: `freefall_observe`, `freefall_task_status`, `freefall_tasks` and `freefall_decide`.

Read this before switching it on:

- Freefall works on your real desktop, outside the folder. The path jail, the command allow list and the secret vault do not cover what it does there, and the activity log records the call and its text reply, not the clicks.
- How far it may go is set in Freefall, not in Valence. Without the Freefall app a task is a dry run. With the app it runs in the app's current mode, and only the app can grant the mode that takes over the pointer.
- Freefall uses its own model and keys. That spend is not in the receipt and not under the spending limit.
- Valence passes text only, so agents do not see the screenshot. They ask Freefall about the screen instead.
- Voice, the on-screen companion and the menu-bar app stay Freefall's. Valence adds no microphone or screen capture of its own.
- Install Freefall yourself from its repository. It is built for macOS; its Windows and Linux builds are previews, and its Windows launcher says of itself that it plans a task and does not click or type yet.
- Where Valence looks for it: on Windows the MSI's bundled Python (`%ProgramFiles%\Freefall\brain\python\python.exe -I -B -m freefall.cli mcp`, the way Freefall's own launcher starts it, since the MSI installs no `freefall` command); otherwise `freefall mcp` on `PATH` or in `~/.local/bin`. For any other install, write the entry into `valence.json` yourself under the name `freefall`; the switch leaves an existing entry as it is.

```json
{
  "name": "freefall",
  "command": "/path/to/freefall",
  "args": ["mcp"],
  "read_only_tools": ["freefall_observe", "freefall_task_status", "freefall_tasks", "freefall_decide"]
}
```

## Command line

```powershell
# One task, with automatic model choice (add --simulate to run offline, or --byoa agy for local BYOA CLI)
cargo run -p valence-cli -- run "Summarise this folder" --dir ./demo-cell --simulate
cargo run -p valence-cli -- run "Summarise this folder" --dir ./demo-cell --byoa agy --tier hydrogen

# Pin the model and the effort for one run (here on the Claude Code CLI)
cargo run -p valence-cli -- run "Review src/lib.rs" --dir ./demo-cell --byoa claude-code --model opus --effort high

# Several workers in parallel on one shared prompt prefix
cargo run -p valence-cli -- fork "Analyse module A" "Analyse module B" --dir ./demo-cell --simulate

# List the ready-made skills, or install one into a folder
cargo run -p valence-cli -- template
cargo run -p valence-cli -- template tdd --dir ./demo-cell

# Verify the log, export it as ShareGPT conversations
cargo run -p valence-cli -- ledger verify --dir ./demo-cell
cargo run -p valence-cli -- ledger export-sharegpt --dir ./demo-cell --out trajectory.jsonl

# Fold repeated notes into long-term memory and draft skills from them (no model call)
cargo run -p valence-cli -- dream --dir ./demo-cell

# Export a schedule file for an external scheduler (never enabled automatically)
cargo run -p valence-cli -- heartbeat --export-sidecar daily-check --tz Europe/Berlin --cron "0 9 * * *" --prompt "Verify the log and tidy the notes"
```

## Files in a folder

| Path | What it holds |
| :--- | :--- |
| `valence.json` | Allowed commands, default spending limit, advisor mode, MCP servers, the code-graph project name |
| `.valence/agents.json` | The team: name, role, type, model, limit, icon |
| `.valence/chats/<agent>.jsonl` | Chat history per agent, and `crew.jsonl` for the team room |
| `.valence/ledger.jsonl` | The hash-chained activity log |
| `.valence/MEMORY.md`, `USER.md`, `episodes.jsonl` | Shared notes and what agents noted while working |
| `uploads/` | Files you attached to messages |
| `skills/<name>/SKILL.md` | Skills in use. `skills/drafts/` holds drafts |

To use an MCP server other than the two built-in ones (code graph and Freefall), add it to `valence.json` by hand:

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

Agents reach a server through the `mcp` tool (`servers`, `tools`, `call`). Each server is a separate permission.

- A local server (`command`) is started once and kept running between calls. Keep the program outside the folder the agents work in: a server file inside it is not started.
- A remote server (`url`) is reached over Streamable HTTP. A header may name a secret; add that secret under Settings, Safety with the tool `http` and the server's host as its target.
- `read_only_tools` names the tools that plan mode and advisors may call.

## Crates

```text
crates/
├── valence-core/          # tiers, budgets, the hash-chained ledger
├── valence-sentinel/      # permissions, path jail, secret vault, output scrubbing
├── valence-gemini/        # stable prompt prefix, Gemini API & BYOA CLI adapters, scripted mock adapter
├── valence-tools/         # fs, shell, memory, skill, mcp tools; skill templates
├── valence-orchestrator/  # the agent loop: routing, advisor, review, compaction, parallel workers
├── valence-ui/            # axum server and the embedded web UI
└── valence-cli/           # the `valence-cli` binary
```

More detail: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), [`GLOSSARY.md`](GLOSSARY.md), decisions in [`docs/adr/`](docs/adr/), brand and UI rules in [`docs/brand-guidelines.md`](docs/brand-guidelines.md), and the feature ideation run in [`docs/ideation/`](docs/ideation/).

## Where the ideas come from

| Source | What Valence takes from it |
| :--- | :--- |
| Agent Zero | A few general tools (`fs`, `shell`, `memory`, `skill`) instead of many narrow ones; subagents |
| Hermes Agent | `SKILL.md`, `MEMORY.md` and `USER.md` files, offline memory consolidation, ShareGPT export |
| Block Buzz | An append-only, hash-chained event stream |
| Block Goose | A Rust workspace with a provider-neutral adapter, and MCP as the extension point |
| Rakazo, OpenMausBot | Agent profiles and scheduled tasks |
| Paperclip | Mission, goal and task lineage; budgets per agent |
| Meta Muse | A host-side guard that keeps real credentials away from the model |
| xAI GrokBot | A crew of agents on one shared workspace with model routing |
| zerostack, agoragentic-rust-framework, GitButler | READMEs and file layout read as references for loop, permission and Rust workspace design; no code taken |
| mattpocock/skills | The ready-made skill templates (MIT, see [`NOTICE.md`](NOTICE.md)) |
| codebase-memory-mcp | The code graph behind the **Code graph** switch |
| Freefall | The screen agent behind the **Screen agent** switch, used through its MCP server; no code taken |
| Agoragentic Desktop | Ideas taken after reading its README and UI source (v0.19.26) and looking at the running app: room activity, a plan card with owner, status and decline, a receipt with hashes and the exact diff, saving a run as a skill, stopping a reply, attaching files, copy and edit-as-new on messages, the opening question in an empty chat. Everything is written anew for Valence; no code, artwork, name or colours taken |

## Known limits

- The live Gemini path follows the published Interactions and generateContent request shapes, but the normal test run does not call the real API. Demo mode and the scripted adapter are what it covers. One opt-in test sends the answer-turn request to the real API (see Checks).
- The HTTP transport for MCP servers is tested against a small server inside the test suite, not against a third-party server. It reads a whole reply before parsing it, so a server that keeps its event stream open runs into the 30-second limit.
- Runs in one folder overlap, and nothing stops two agents from editing the same file at the same moment. The activity log stays one valid chain within one running program; do not use the UI and the command line on the same folder at the same time.
- In the team room a Second opinion that says REVISE is shown, and nobody revises automatically. Ask the agents again.
- The code-graph index lives in the code-graph server's own store, outside the folder, under a name the server derives from the folder path. The UI stores that name in `valence.json`. In a folder used only from the command line the agent has to ask for it with one `index_repository` call, which plan mode and advisors cannot make.
- Remote access is a shared token over plain HTTP: one token for everybody, no accounts.
- Stop does not cut off a tool call that has started, an advisor consult or a second-opinion review: it takes effect when that one step ends. A model call cut off by Stop may still be billed by the provider, and its cost is not in the receipt.
- The diff in a receipt is one block from the first changed line to the last, at most 200 lines. Two edits far apart in one write show the lines between them as removed and added again.
- Attached files stay in `uploads/` until you delete them; removing a file from a message does not delete it. Names are reduced to ASCII letters, digits, `.`, `-` and `_`.

- The model and effort flags for `claude` were read from its `--help`. Those for `codex` and `gemini` are the documented ones and were not run here, and no pinned call was sent to any real provider by the tests.
- The Freefall preset was written against Freefall v0.3.0 and tested with the permission checks only. The test that lists the real server's tools runs when `freefall` is installed and is skipped otherwise.
- `fork` on the command line has no `--model` or `--effort`; workers there follow the tier.
- A command run by the shell tool is read to the end before its output is trimmed, and a timeout stops the command itself but not programs it started. Keep long-running or very chatty commands off the allow-list.
- The shell tool tells git to ignore a repository laid out in the working folder itself (`safe.bareRepository=explicit`). Git older than 2.38 does not know that setting; do not allow git commands with such a git.
- Changes to agents and teams are serialized inside one running program. Two Valence programs on the same folder can still overwrite each other's change.
- A worker that crashes during `fork` fails the whole fork. The other workers' spend and activity are kept, their answers are not returned, and what the crashed worker spent is not counted.

## Checks

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Three checks are opt-in because they need something outside the repository:

```powershell
# Real code-graph round trip (needs codebase-memory-mcp; writes one project to its store and deletes it)
$env:VALENCE_MCP_E2E = "1"; cargo test -p valence-tools real_code_graph -- --nocapture

# Real Gemini call with the answer-turn request (needs a key, spends a few tokens)
$env:GEMINI_API_KEY = "..."; $env:VALENCE_GEMINI_E2E = "1"
cargo test -p valence-orchestrator live_gemini -- --nocapture
```

The web UI has a browser smoke test that needs Node 22+ and Chrome or Edge, and no npm packages. Start the UI on a fresh folder without an API key, then run it:

```powershell
cargo run -p valence-cli -- ui --port 8791 --dir ./tmp-smoke-cell --no-open
node scripts/ui-smoke.mjs "C:/Program Files/Google/Chrome/Application/chrome.exe" http://127.0.0.1:8791 ./tmp-smoke-out
```

Stop needs a reply that takes time. `VALENCE_DEMO_DELAY_MS` makes every demo answer wait that long, which also lets you try Stop without an API key. Start a second UI with it on another fresh folder and pass `stop` to run only the Stop checks:

```powershell
$env:VALENCE_DEMO_DELAY_MS = "6000"
cargo run -p valence-cli -- ui --port 8792 --dir ./tmp-stop-cell --no-open
node scripts/ui-smoke.mjs "C:/Program Files/Google/Chrome/Application/chrome.exe" http://127.0.0.1:8792 ./tmp-stop-out stop
```

On GitHub, `.github/workflows/security.yml` runs on every push and pull request and once a week: `cargo audit` checks `Cargo.lock` against the RustSec advisory database, and gitleaks scans the whole history for committed secrets. To run the first one locally:

```powershell
cargo install cargo-audit --locked
cargo audit
```

## License

The crates declare `Apache-2.0` in `Cargo.toml`. The ready-made skill templates come from mattpocock/skills under the MIT license; see [`NOTICE.md`](NOTICE.md).
