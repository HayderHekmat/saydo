# Contributing to Saydo

Thank you for helping. This guide says how to set up, what a change has to pass, and the rules the code and the interface follow.

For security vulnerabilities, do not open an issue or a pull request. Follow [SECURITY.md](SECURITY.md) instead.

## Before you start

- For a bug, open an issue with the steps to reproduce it, what you expected and what happened. Add the receipt or the matching lines of `.saydo/ledger.jsonl` when they help, after removing anything private.
- For a new feature or a larger change, open an issue first so we can agree on the approach before you write code.

## Set up

You need Git and a current stable Rust toolchain from [rustup.rs](https://rustup.rs). Saydo uses Rust 2024 edition (tested on Rust 1.98). Windows 11 x64 is the primary tested platform; Linux x64 is tested headless on Ubuntu 24.04; Windows ARM64 and macOS ARM64 binaries are built in CI and untested on hardware (reports from those systems are welcome).

On Linux, install the system build headers first:

```bash
sudo apt-get install build-essential pkg-config libwayland-dev libpipewire-0.3-dev libegl-dev libgbm-dev libclang-dev
```

```powershell
git clone https://github.com/HayderHekmat/saydo
cd saydo
cargo build -p saydo-cli
cargo run -p saydo-cli -- ui --dir ./tmp-dev-cell
```

No API key is needed: without one the UI runs in demo mode with scripted replies.

## Running tests and checks

Every change must pass formatting, strict Clippy lints, and the full workspace test suite:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Targeted and specialized test suites:

- **Single crate:** `cargo test -p saydo-sentinel` (or any crate under `crates/`)
- **Offline proxy safety & latency suite:** `cargo test -p saydo-ui --test proxy_benchmark -- --nocapture`
- **Formal verification (Linux/macOS with Kani installed):** `cargo kani -p saydo-sentinel`
- **Dependency advisories & policy:** `cargo audit` and `cargo deny check` (enforcing [`deny.toml`](deny.toml) for advisories, licenses, duplicates, and crates.io-only sources)
- **Web UI smoke test:** Any change to `crates/saydo-ui/assets/` should also run the headless browser smoke test (`scripts/ui-smoke.mjs`); see [Checks in the README](README.md#checks), including the Stop checks.
- **Opt-in live E2E tests:** Changes touching the code graph or live Gemini paths can run the opt-in checks described in [Checks in the README](README.md#checks).
- **CI workflows:** `.github/workflows/security.yml` runs `cargo audit`, `gitleaks`, the proxy safety benchmark, and Kani formal proofs on pushes and pull requests. `.github/workflows/codeql.yml` runs static analysis on Rust, JavaScript, and Actions.

## Rules for the code

- **No unsafe code.** Workspace lints in `Cargo.toml` set `unsafe_code = "forbid"`, `unwrap_used = "warn"`, and `expect_used = "warn"`, and every crate enforces `#![forbid(unsafe_code)]`. Do not weaken or remove these lints.
- **Everything an agent does goes into the activity log.** A new tool or a new action records its call, its result or its refusal in the hash-chained ledger, the same way the existing tools do.
- **Secrets never reach the model.** Agents use `{{SECRET:name}}` placeholders. Do not add a path that puts a real key into a prompt, a log or a receipt.
- **Few dependencies.** Prefer the standard library and the crates already in the workspace. Explain any new dependency in the pull request.
- **Tests with the change.** A bug fix comes with a test that fails without it. New behaviour comes with a test that covers it.

## Rules for the interface and the docs

- Text in the UI follows the voice in [`docs/brand-guidelines.md`](docs/brand-guidelines.md): plain words, sentence case, buttons that say what happens, no exclamation marks, no hype words, no emoji.
- A new term gets an entry in [`GLOSSARY.md`](GLOSSARY.md).
- A new feature gets a row in "What you can do" in the [README](README.md#what-you-can-do). A new limit, or a part that tests cannot reach, goes into [Known limits](README.md#known-limits). Do not claim what was not tested.

## Commits and pull requests

- Fork the repository (or create a feature branch off `main`), make focused changes, run the checks above, and open a pull request targeting `main`.
- Write the commit subject as a short sentence in the imperative, for example "Show the model that answered on the activity map". Explain the why in the body when it is not obvious.
- Keep one topic per pull request. Describe what changed, why, and which checks you ran. Add a screenshot for a visible UI change.
- Never commit keys, tokens, `.env` files or a working folder with chats and logs (`saydo-cell/`, `tmp-*`).

## License

By contributing, you agree that your contribution is licensed under the [Apache License 2.0](LICENSE), as section 5 of that license describes. The ready-made skill templates come from mattpocock/skills under the MIT license; see [`NOTICE.md`](NOTICE.md).
