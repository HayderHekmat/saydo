# Valence

A Rust agent harness for Gemini 4, with a small web UI. You talk to a team of agents that work inside one folder. Each agent is either a **co-worker**, which reads, writes and runs the commands you allow, or an **advisor**, which only reads and gives a second opinion.

The whole workspace is safe Rust (`#![forbid(unsafe_code)]`). The UI is plain HTML, CSS and JavaScript embedded in the binary: no Node, no build step, no network fonts.

## Start

```powershell
# Opens the UI on http://127.0.0.1:8787 and creates ./valence-cell on first run
cargo run -p valence-cli

# Another port or folder, without opening the browser
cargo run -p valence-cli -- ui --port 8787 --dir ./my-cell --no-open
```

Without an API key the UI runs in demo mode with scripted replies, so you can try every screen offline. Add a Gemini key under Settings to go live. The key stays in memory and is never written to disk.

The server listens on the local machine only, without a login. Requests from another host or another website are refused.

To reach it from another machine, bind another address and set three things:

```powershell
$env:VALENCE_UI_ALLOW_REMOTE = "1"
$env:VALENCE_UI_HOSTS = "box.example"          # names or addresses people will type; not needed when --host is one
$env:VALENCE_UI_TOKEN = "at-least-16-characters" # leave unset to get a random token printed at start
cargo run -p valence-cli -- ui --host 0.0.0.0 --port 8787 --dir ./my-cell --no-open
```

Open `http://box.example:8787/?token=...` once, or type the token into the login page; the browser keeps the login in a cookie. In the address, characters such as `+` and `&` have to be percent-encoded; the login page does that itself. Requests without the token, or addressed to a name that is not listed, are refused. The server speaks plain HTTP, so put a TLS proxy in front on a network you do not control.

## What you can do

| You want to | Do this |
| :--- | :--- |
| Give one agent a task | Pick it in the sidebar and type |
| See the plan before anything changes | Tick **Plan first**. The agent looks around read-only and proposes steps. The plan card shows its revision, its owner and whether it still waits. Press **Approve and run**, **Edit plan** (you say what to change and get a new revision) or **Decline** |
| See who is working and what waits for you | **Room activity**, the line under the top bar. A chat with a plan waiting is marked **Needs you** in the sidebar |
| Get a second opinion on an answer | Tick **Second opinion**. An advisor reviews the answer; if it asks for changes, the co-worker revises once |
| Ask several agents at once | Open the **Team room** and mention them with `@name`, or `@all`. They see the earlier room messages. **Plan first** works there too, and **Second opinion** gives one review of the whole round |
| Work in two chats at once | Just switch chats: each chat waits for its own reply, and a dot marks the ones still working |
| Add, edit or remove an agent | **+ Agent** in the sidebar, or click the agent's name in the top bar. Choose type, model, spending limit and icon |
| Let agents look up code structure | Settings, General, **Code graph** (needs `codebase-memory-mcp` installed on the machine). Switching it on indexes the folder; **Index this folder again** refreshes it |
| Give agents a working method | Settings, Skills, **Ready-made skills**: `tdd`, `diagnosing-bugs`, `grilling`, `code-review`, `domain-modeling`, `research` |
| See what happened and what it cost | Open the **Receipt** under a reply: model, cost and each step. A file written with the file tool shows its SHA-256 before and after, a command its exit code, each with the number of the activity-log entry that holds the same receipt. Files changed by a command or by an MCP tool are not hashed. The **Side panel** has Notes, Map (who called what, tokens, cost) and Activity (the tamper-evident log) |
| Reuse the way a task was done | **Save as skill** under the answer fills in the skill form. It is saved as a draft; agents use it after you press **Start using** |
| Remove something an agent noted | Side panel, Notes, **Forget** next to the note |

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

## Command line

```powershell
# One task, with automatic model choice (add --simulate to run offline)
cargo run -p valence-cli -- run "Summarise this folder" --dir ./demo-cell --simulate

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
| `skills/<name>/SKILL.md` | Skills in use. `skills/drafts/` holds drafts |

To use an MCP server other than the built-in code graph, add it to `valence.json` by hand:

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
├── valence-gemini/        # stable prompt prefix, Gemini adapter, scripted mock adapter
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
| Agoragentic Desktop | Ideas read from its README: room activity, a plan card with owner, status and decline, a receipt with file hashes for every change, saving a run as a skill. No code, artwork or colours taken |

## Known limits

- The live Gemini path follows the published Interactions and generateContent request shapes, but the normal test run does not call the real API. Demo mode and the scripted adapter are what it covers. One opt-in test sends the answer-turn request to the real API (see Checks).
- The HTTP transport for MCP servers is tested against a small server inside the test suite, not against a third-party server. It reads a whole reply before parsing it, so a server that keeps its event stream open runs into the 30-second limit.
- Runs in one folder overlap, and nothing stops two agents from editing the same file at the same moment. The activity log stays one valid chain within one running program; do not use the UI and the command line on the same folder at the same time.
- In the team room a Second opinion that says REVISE is shown, and nobody revises automatically. Ask the agents again.
- The code-graph index lives in the code-graph server's own store, outside the folder, under a name the server derives from the folder path. The UI stores that name in `valence.json`. In a folder used only from the command line the agent has to ask for it with one `index_repository` call, which plan mode and advisors cannot make.
- Remote access is a shared token over plain HTTP: one token for everybody, no accounts.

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
