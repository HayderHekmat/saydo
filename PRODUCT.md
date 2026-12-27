# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Developers and technical builders working inside a local folder or code repository who want a safe, local-first team of AI coding agents with human-in-the-loop plan approval and verifiable receipts.

## Product Purpose

Saydo is a local-first AI agent harness written in Rust that directs a small team of software agents inside one folder on the user's computer. You say what you want, review and approve a plan before anything changes, and receive a verifiable receipt for every action.

Success means the product feels like a tidy, trustworthy tool—**calm, plain, exact**—not a chat toy and not a cockpit. This project record covers both Saydo web surfaces:
- The local browser app (`crates/saydo-ui/assets/`) served by the Saydo binary on `127.0.0.1`.
- The public multi-page static website (`docs/site/`).

## Positioning

- **Single zero-unsafe Rust binary** (`#![forbid(unsafe_code)]`, Rust 2024 edition) for Windows, Linux, and macOS with no installer, no Node.js, and no Docker.
- **Default-on OS-level sandboxing** (Windows AppContainer, Linux Landlock/seccomp, macOS Seatbelt) plus a **formally verified policy core** (`saydo-sentinel`, 5/5 Kani proofs verified).
- **Plan-first human approval** before any file write or command execution, paired with **SHA-256 receipts, exact diffs, one-click revert, and a hash-chained audit log**.
- **Embedded loopback LLM safety and DLP firewall proxy** (`saydo proxy`) for external coding agents (32/32 TPR, 0% FPR on the proxy safety benchmark).
- **Bring your own model** across 23 model backends, OpenAI-compatible servers, and local CLIs (Claude Code, Codex CLI, Gemini CLI, Hermes Agent, OpenClaw, Antigravity), alongside built-in MCP servers, webhooks, SKILL.md security scanning, routines, embedded Coder, Roam shared whiteboard, SaydoClaw, and hands-free Windows voice mode.

## Operating Context

- Agents run inside a single jailed folder chosen by the user; chats, notes, skills, and the activity log are stored as plain files in that folder, while the secrets vault stays in memory only.
- The local app is organized around a left icon rail and workspace views: Team Room, Roam, Plugins & Extensions, Coder (`Code`, `Ask`, `Debug`, `Review` modes plus live Terminal), Plans & Approvals, Library, Audit Log, MCP Servers, Routing & Costs, Vault, and Settings/Restart/Quit.
- The local web UI must work completely offline with all fonts and assets embedded in the binary at build time.
- The public website (`docs/site/`: Overview, Getting started, Plans & receipts, Voice & desktop, Imprint) is published as static HTML and CSS via GitHub Pages.

## Capabilities and Constraints

- **Real measured state only:** Every count, cost, cache share, step, pill, and badge in the app must come from actual server state. Never display simulated or unmeasured claims as real data.
- **Offline-first app UI:** Zero external runtime downloads (fonts, icons, and avatars are bundled in `crates/saydo-ui/assets/`).
- **Platform honesty:** Hands-free Saydo voice and the Windows `saydo://` restart URI are Windows-only; the core binary and browser UI support Windows, Linux, and macOS.
- **Strict plain-language UI terminology** (defined in `docs/brand-guidelines.md`; technical names remain in `GLOSSARY.md` and code):
  - Team Room (not `#crew channel`), Shared notes (not Canvas or episodic memory), Tidy up notes (not Run Dream Cycle), Secrets (not Surrogate handles), Commands agents may run (not `exec_allowlist`), Activity log (not Hash-chained event ledger), Demo mode (not Simulated adapter), Start using (not Promote from quarantine), Spending limit (not Budget ceiling), Local CLI (not BYOA), Main model (not Default provider), Connect a model (not Add API key).
  - Refer to agents as **co-workers** and **advisors**; avoid "bot" in the interface.
- **Manual token sync:** `docs/brand-guidelines.md` and `crates/saydo-ui/assets/app.css` have no automated sync step and must be kept aligned together.

## Brand Commitments

- **Name:** **Saydo** (capital S, never all caps).
- **Personality:** **Calm, plain, exact.**
- **Voice:** Write like a careful colleague. Use sentence case everywhere, action-specific button labels ("Approve & run", "Reject", "Remove agent"—never "OK" or "Submit"), and blameless 1–2 sentence error messages that state what went wrong and what to do next. No exclamation marks, no hype words ("powerful", "seamless", "magic"), and no emoji as icons.
- **Binding brand reference:** `docs/brand-guidelines.md` is the authoritative brand guide for both surfaces. Binding constraints include: no purple in the interface (reserved exclusively for the listener mascot), no neon gradients, glass blur, glows, robots, or sparkles; mascots appear only as agent avatars and never as UI decoration.
- **Existing assets:**
  - Marks and lockups: `crates/saydo-ui/assets/saydo-mark.svg`, `saydo-mark-mono.svg`, `favicon.svg`, `saydo-logo-dark.svg`, `saydo-logo-light.svg`, and README/site copies in `docs/assets/`.
  - Role mascots: 128x128 transparent WebP plush "S" avatars in `crates/saydo-ui/assets/avatars/`.

## Evidence on Hand

- Authoritative docs: `README.md`, `docs/brand-guidelines.md`, `GLOSSARY.md`, `SECURITY.md`, `CHANGELOG.md`.
- Verifiable engineering proofs: Apache-2.0 license (`LICENSE`), `#![forbid(unsafe_code)]` (`Cargo.toml`), 5/5 Kani formal proofs on `saydo-sentinel`, 32/32 TPR / 0% FPR proxy safety benchmark (`crates/saydo-ui/tests/proxy_benchmark.rs`), and automated security CI (`.github/workflows/security.yml`).
- Product visuals: `docs/img/demo.gif`, `docs/img/team-room.png`, `docs/img/plan.png`, `docs/img/receipt.png`, `docs/img/coder.jpg`, `docs/site/assets/saydo-team-table.webp`, `docs/site/assets/saydo-desktop-cursor.gif`.
- **Absences not to fabricate:** No customer testimonials, no press quotes, no user-count claims, and no paid pricing tiers (Saydo is free Apache-2.0 open source, bring-your-own-model).

## Product Principles

1. **Calm over spectacle:** Restraint, breathing room, and purpose-driven motion communicate reliability better than decoration.
2. **Plain words first:** Every label uses everyday language; technical identifiers appear only where needed to locate a file or verify a detail.
3. **Exact, verifiable truth:** Show only measured state and provable engineering facts—never inflated claims or invented metrics.
4. **Human authority on every change:** Plan-first approval, clear diffs, and reversible receipts keep the user in control of the folder.
5. **Local and offline by default:** The app runs cleanly on the user's machine with zero cloud lock-in or runtime asset fetches.

## Accessibility & Inclusion

- Maintain at least WCAG AA contrast (4.5:1) for body text and UI labels across both light and dark card themes; never use color alone to convey meaning.
- Every control is keyboard reachable with a visible focus ring; dialogs use native `<dialog>` with labelled headings; tabs use `role="tablist"` with arrow-key navigation; new chat replies announce via one polite live region (`aria-busy` while agents work).
- Touch targets are at least 44 px tall on coarse pointers (`pointer: coarse`), responsive layout works down to 390 px wide, and all motion respects `prefers-reduced-motion`.
