# Contributing to Valence

Thank you for helping. This guide says how to set up, what a change has to pass, and the rules the code and the interface follow.

For security vulnerabilities, do not open an issue or a pull request. Follow [SECURITY.md](SECURITY.md) instead.

## Before you start

- For a bug, open an issue with the steps to reproduce it, what you expected and what happened. Add the receipt or the matching lines of `.valence/ledger.jsonl` when they help, after removing anything private.
- For a new feature or a larger change, open an issue first so we can agree on the approach before you write code.
- A decision that changes how Valence is built (a new boundary, a new storage format, a new way agents run) gets an architecture decision record in [`docs/adr/`](docs/adr/). Take the next free number and follow the shape of the existing records.

## Set up

You need Git and a current stable Rust toolchain from [rustup.rs](https://rustup.rs). Valence is built and tested with Rust 1.98 and the 2024 edition, on Windows 11. Linux and macOS are untested; reports from those systems are welcome.

```powershell
git clone https://github.com/HayderHekmat/valence
cd valence
cargo build -p valence-cli
cargo run -p valence-cli -- ui --dir ./tmp-dev-cell
```

No API key is needed: without one the UI runs in demo mode with scripted replies.

## Checks every change must pass

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- A change to the web UI (`crates/valence-ui/assets/`) also runs the browser smoke test. See [Checks in the README](README.md#checks) for how to start it, including the Stop checks.
- A change that touches the code graph or the live Gemini path can run the opt-in checks described in the same section.
- `.github/workflows/security.yml` runs `cargo audit` and gitleaks on every push and pull request. A new dependency with a known advisory, or a committed secret, fails the pull request.

## Rules for the code

- **No unsafe code.** Every crate has `#![forbid(unsafe_code)]`. Do not remove it.
- **Keep the safety boundaries whole.** The path jail, the command allow list, the secret vault, the write protection of `valence.json`, `.valence/`, `.git` and installed skills, and the read-only rules for plan mode and advisors live in `valence-sentinel` and the tools. A change there needs tests that show the boundary still refuses what it should. See the [Safety](README.md#safety) section and ADRs [0002](docs/adr/0002-sentinel-surrogate-secret-firewall.md), [0003](docs/adr/0003-hash-chained-event-ledger.md) and [0008](docs/adr/0008-local-only-ui.md).
- **Everything an agent does goes into the activity log.** A new tool or a new action records its call, its result or its refusal in the hash-chained ledger, the same way the existing tools do.
- **Secrets never reach the model.** Agents use `{{SECRET:name}}` placeholders. Do not add a path that puts a real key into a prompt, a log or a receipt.
- **Few dependencies.** Prefer the standard library and the crates already in the workspace. Explain any new dependency in the pull request.
- **Tests with the change.** A bug fix comes with a test that fails without it. New behaviour comes with a test that covers it.

## Rules for the interface and the docs

- Text in the UI follows the voice in [`docs/brand-guidelines.md`](docs/brand-guidelines.md): plain words, sentence case, buttons that say what happens, no exclamation marks, no hype words, no emoji.
- A new term gets an entry in [`GLOSSARY.md`](GLOSSARY.md).
- A new feature gets a row in "What you can do" in the [README](README.md#what-you-can-do). A new limit, or a part that tests cannot reach, goes into [Known limits](README.md#known-limits). Do not claim what was not tested.
- Finished work is listed in [`docs/ROADMAP.md`](docs/ROADMAP.md).

## Commits and pull requests

- Write the commit subject as a short sentence in the imperative, for example "Show the model that answered on the activity map". Explain the why in the body when it is not obvious.
- Keep one topic per pull request. Describe what changed, why, and which checks you ran. Add a screenshot for a visible UI change.
- Never commit keys, tokens, `.env` files or a working folder with chats and logs (`valence-cell/`, `tmp-*`).

## License

By contributing, you agree that your contribution is licensed under the [Apache License 2.0](LICENSE), as section 5 of that license describes. The ready-made skill templates come from mattpocock/skills under the MIT license; see [`NOTICE.md`](NOTICE.md).
