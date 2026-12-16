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

The server listens on the local machine only. Requests from another host or another website are refused. To bind a non-loopback address on purpose, set `VALENCE_UI_ALLOW_REMOTE=1`. There is no login and the host check is off in that mode, so only do that on a network you trust, behind a proxy that adds authentication.

## What you can do

| You want to | Do this |
| :--- | :--- |
| Give one agent a task | Pick it in the sidebar and type |
| See the plan before anything changes | Tick **Plan first**. The agent looks around read-only and proposes steps. Press **Approve and run**, or reply to change the plan |
| Get a second opinion on an answer | Tick **Second opinion**. An advisor reviews the answer; if it asks for changes, the co-worker revises once |
| Ask several agents at once | Open the **Team room** and mention them with `@name`, or `@all` |
| Add, edit or remove an agent | **+ Agent** in the sidebar, or click the agent's name in the top bar. Choose type, model, spending limit and icon |
| Let agents look up code structure | Settings, General, **Code graph** (needs `codebase-memory-mcp` installed on the machine) |
| Give agents a working method | Settings, Skills, **Ready-made skills**: `tdd`, `diagnosing-bugs`, `grilling`, `code-review`, `domain-modeling`, `research` |
| See what happened and what it cost | **Side panel**: Notes, Map (who called what, tokens, cost) and Activity (the tamper-evident log) |

## How it keeps the bill down

- **Cheap model first.** A task starts on Hydrogen, moves to Carbon when it gets stuck or the work is complex, and drops back when things go well again.
- **Advisor instead of escalation.** With the advisor set to automatic (the default for new folders), a stuck agent asks the strongest model one short question and keeps working on the cheap one. Consults are capped per task.
- **Stable prompt prefix.** Rules, skill summaries and tool definitions are identical on every tool turn, so the provider's prefix cache can hit. Only the final answer turn leaves the tools out. Parallel workers share the same prefix.
- **Less tool output in the prompt.** Long tool results are clipped to head and tail, and old tool output is dropped from the conversation once it grows large. The side panel shows roughly how many tokens that kept out.
- **Skills load on demand.** Only a one-line summary per skill is always in the prompt.
- **A final answer is reserved.** Part of each budget is held back, so an agent that runs low stops using tools and answers with what it has instead of failing.
- **Hard limits.** Every agent and every task has a spending limit that is checked before each model call.

## Safety

- Agents work inside one folder. Paths that leave it are refused, including through symlinks.
- Shell commands must start with a prefix on your allow list. Everything else is refused.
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
| `valence.json` | Allowed commands, default spending limit, advisor mode, MCP servers |
| `.valence/agents.json` | The team: name, role, type, model, limit, icon |
| `.valence/chats/<agent>.jsonl` | Chat history per agent, and `crew.jsonl` for the team room |
| `.valence/ledger.jsonl` | The hash-chained activity log |
| `.valence/MEMORY.md`, `USER.md`, `episodes.jsonl` | Shared notes and what agents noted while working |
| `skills/<name>/SKILL.md` | Skills in use. `skills/drafts/` holds drafts |

To use an MCP server other than the built-in code graph, add it to `valence.json` by hand:

```json
{ "mcp_servers": [{ "name": "docs", "command": "my-mcp-server", "args": ["--stdio"] }] }
```

Agents reach it through the `mcp` tool (`servers`, `tools`, `call`). Each server is a separate permission. Keep the server program outside the folder the agents work in: a server file inside it is not started. Add `"read_only_tools": ["..."]` to name the tools that plan mode and advisors may call.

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

## Known limits

- The live Gemini path follows the published Interactions and generateContent request shapes, but it has not been run against the real API in this repository's tests. Demo mode and the scripted adapter are what the tests cover.
- Plan mode and advisors cannot write files or run commands. They can still add a note to the shared memory, and on an MCP server they can call only the tools marked read-only (for the code graph: the query tools, not indexing).
- In the team room, agents answer in parallel without chat memory. Plan first and Second opinion apply to one-to-one chats only.
- The code graph starts one server process per call and has no result paging yet. A folder has to be indexed once before lookups return anything; agents are told to do that through the server's `index_repository` tool, and the index lives in the code-graph server's own store, outside the folder.

## Checks

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The web UI has a browser smoke test that needs Node 22+ and Chrome or Edge, and no npm packages. Start the UI on a fresh folder without an API key, then run it:

```powershell
cargo run -p valence-cli -- ui --port 8791 --dir ./tmp-smoke-cell --no-open
node scripts/ui-smoke.mjs "C:/Program Files/Google/Chrome/Application/chrome.exe" http://127.0.0.1:8791 ./tmp-smoke-out
```
