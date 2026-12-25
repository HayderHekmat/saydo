# Saydo brand guidelines

The source of truth for how Saydo looks and sounds. The tokens below are implemented by hand in `crates/saydo-ui/assets/app.css` (the `:root` blocks and the shell scope). Change both together; there is no build step that syncs them.

## What Saydo is

A local voice and desktop agent that directs a small team of software agents in one folder. You say what you want, approve the plan, and get a receipt. The product should feel like a tidy tool, not a chat toy and not a cockpit.

Three words: **calm, plain, exact.**

- **Calm.** One brand colour, generous spacing, no motion that does not explain a state change.
- **Plain.** Everyday words on every label. Technical names appear once, in brackets or in a tooltip, where a person needs them to find a file.
- **Exact.** Numbers are real (cost, cache share, steps, events). Nothing is shown that the harness did not measure: every count, pill and badge comes from server state.

## Name and mark

- The name is **Saydo**, capital S, never all caps.
- The mark is four voice bars over a curve that ends in a check: you speak, it gets done. It is drawn in Signal Red on a transparent ground.
- Files, all with the same 64-unit geometry:

| File | Use |
| :--- | :--- |
| `crates/saydo-ui/assets/saydo-mark.svg` | The mark in Signal Red, served at `/assets/saydo-mark.svg` |
| `crates/saydo-ui/assets/saydo-mark-mono.svg` | One colour (`currentColor`) for print and single-colour places |
| `crates/saydo-ui/assets/favicon.svg` | The mark on a 32 x 32 obsidian tile with three bars, legible at 16 and 32 px |
| `crates/saydo-ui/assets/saydo-logo-dark.svg` | Mark and white wordmark, for dark backgrounds |
| `crates/saydo-ui/assets/saydo-logo-light.svg` | Mark and obsidian wordmark, for light backgrounds |
| `docs/assets/saydo-logo-dark.svg`, `docs/assets/saydo-logo-light.svg` | Copies of the two lockups for the README |

- The server embeds all five SVGs and serves them at `/assets/<file>` (the favicon also at `/favicon.svg`). The sidebar and, when the sidebar is closed, the top bar show `saydo-mark.svg` beside the name in live Inter text, at the same size in both places. Inside an `<img>` the lockup text cannot use the page fonts, so the UI does not use the lockups. The desktop overlay draws the same geometry in C# (`DrawSaydoMark` in `crates/saydo-tools/src/cursor_overlay.rs`).
- Minimum clear space around the mark: the width of one voice bar.
- The lockups set the wordmark in Inter Bold as live SVG text, so they render in the viewer's Inter or its system sans.

## Colour

The shell (sidebar, top bar, the page behind the cards) is obsidian in both themes. The theme switch changes the floating cards only.

| Token | Value | Use |
| :--- | :--- | :--- |
| `--shell` | `#09090b` | Sidebar, top bar, page |
| `--shell-hover` | `#18181b` | Hover and inputs on the shell, the command trigger |
| `--shell-line` | `rgba(255, 255, 255, 0.08)` | Hairlines on the shell |
| `--shell-ink` / `--shell-muted` | `#f4f4f5` / `#a1a1aa` | Text on the shell |
| `--signal` (Signal Red) | `#ff2d38` | Brand, active nav marker, live voice bars, count badges |
| `--signal-hover` | `#dc2626` | Filled primary buttons with white text (Approve & run, Send), 4.8:1; `#b91c1c` on hover. White on `#ff2d38` is only 3.6:1 |
| `--amber` (Amber Alert) | `#f97316` | Pending plans, work in progress |
| `--emerald` (Emerald Verified) | `#16a34a` | Verified checks, healthy status, advisors |
| `--blue` | `#2563eb` | Analyst avatars, the Output series on the Map |

Map charts use calm data colours, never Signal Red: Not cached `#94a3b8` / `#71717a` (light / dark), Cached `#16a34a` / `#22c55e`, Output `#2563eb` / `#60a5fa`. In Who called what, boxes have `#d4d4d8` / `#3f3f46` borders and edges are `#cbd5e1` / `#52525b`; `#ff2d38` marks only the hovered or selected box, and an errored box uses `--danger`.

Card tokens:

| Token | Light | Dark | Use |
| :--- | :--- | :--- | :--- |
| `--surface` | `#ffffff` | `#16161a` | Cards, bubbles, dialogs (`#141417` for flat agent cards) |
| `--bg`, `--rail` | `#f4f4f5` | `#09090b` | Code and diff blocks, quiet fills inside a card |
| `--border` | `#e4e4e7` | `rgba(255, 255, 255, 0.08)` | Hairlines |
| `--ink` / `--muted` | `#09090b` / `#52525b` | `#ececef` / `#8a8a93` | Text |
| `--accent` | `#dc2626` | `#ff5a63` | Links, focus ring, selected text: Signal Red one step darker so text keeps 4.5:1 |
| `--ok` / `--warn` / `--danger` | `#15803d` / `#c2410c` / `#dc2626` | `#4ade80` / `#fb923c` / `#f87171` | Status text (darker than the fills, for contrast) |
| `--ok-tint`, `--warn-tint`, `--danger-tint` | about 12 % tints | dark tints | Pills and badges, with the matching `--on-*-tint` text |
| `--neon` / `--neon-tint` | `#15803d` / `#dcfce7` | `#4ade80` / `#0f2e1b` | Advisors and second opinions |

| `--agent-coordinator` / `--agent-researcher` / `--agent-verifier` / `--agent-architect` / `--agent-advisor` / `--agent-coder` / `--agent-saydoclaw` / `--agent-default` | `#b45309` / `#c2410c` / `#18181b` / `#15803d` / `#a16207` / `#1d4ed8` / `#dc2626` / `#27272a` | `#facc15` / `#fb923c` / `#f4f4f5` / `#4ade80` / `#fbbf24` / `#93c5fd` / `#ff5a63` / `#e4e4e7` | Agent card header names and `@mention` dots (WCAG AA >= 4.5:1) |

The sidebar and top bar re-scope the card tokens (`--ink`, `--border`, `--surface` and the rest) to the shell values, so any component placed there turns dark on its own.

Rules:

- Keep `#09090b`, `#ffffff` and `#ff2d38` dominant. No muddy mid-grey backgrounds between shell and cards.
- Signal Red is reserved for the brand, active states, live voice, count badges and the primary action. Receipts, quotes and sub-agent badges are neutral; the busy dot is amber.
- Amber means "pending: a plan or a draft waits for you". Emerald means "verified" and "advice". Red text means "failed or destructive" only next to a label that says so.
- **No purple in the interface.** Purple exists only in the listener mascot (`s-listener.webp` and its badge colour `#7c3aed`). No neon gradients, glass blur, glows, robots or sparkles.
- Body text and its background keep a contrast of at least 4.5:1 in both themes.
- Colour never carries meaning alone: a badge has words, a failed step has a label.

## Agent avatars

Each agent maps to one of twelve mascot roles from its role, id and name (`resolveAvatarRole` in `app.js`). The rules are checked in this order and the first match wins:

| Role | Matches | File | Colour |
| :--- | :--- | :--- | :--- |
| shield | security, guard, shield, sentinel, policy, verif (analyst if the shield file is missing) | `s-shield.webp` | `#1e1e24` |
| listener | listen, wake, audio | `s-listener.webp` | `#7c3aed` |
| voice-full | voice-full | `s-voice-full.webp` | `#ff2d38` |
| voice | voice, tts, mic (and the fallback) | `s-voice.webp` | `#ff2d38` |
| star | star, lead, chief, primary, coordinator (only if embedded) | `s-star.webp` | `#facc15` |
| planner | plan, architect | `s-planner.webp` | `#16a34a` |
| coder | coder, builder, editor, embedded (only if embedded) | `s-coder.webp` | `#334155` |
| analyst | audit, analyst, review, code | `s-analyst.webp` | `#2563eb` |
| helper | helper, assist, advisor | `s-helper.webp` | `#0ea5e9` |
| explorer | explorer, research, search | `s-explorer.webp` | `#ea580c` |
| cloud | cloud, sync, mcp, net, remote (only if embedded) | `s-cloud.webp` | `#14b8a6` |
| co-worker | co-worker, beta, or any agent of kind co-worker: one of explorer, cushion, pill, cloud, star, voice-full, picked by a hash of the agent id among the embedded files | | |

`cushion` (`s-cushion.webp`, `#ff5d73`) and `pill` (`s-pill.webp`, `#06b6d4`) appear only through the co-worker rotation or when chosen in the agent dialog.

- Every agent avatar shows the role's plush "S" mascot (24 px in menus, 26 px in the open room activity, 32 px and up elsewhere), a 128 x 128 transparent WebP in `crates/saydo-ui/assets/avatars/`. `build.rs` embeds the WebP files present there at build time, and the server lists them in `/api/state` (`avatars`), so the page asks only for files that exist.
- The collapsed room activity strip, and any avatar whose file is missing or fails to load, shows a flat badge instead: a bold "S" in the role colour on a 14 % tint of it (12 % for shield, 16 % for star; 24 % in the collapsed strip, so the yellow, orange and sky badges stay apart). The shield badge letter uses the ink colour, because its near-black tone disappears on dark surfaces.
- Only the 128 x 128 WebP files at the top of `avatars/` are embedded. Larger sources (`png-512/`, `webp-128/`) stay out of the binary.
- Every agent tile is a rounded square with an 8 px radius; advisors are marked by the Advisor badge, not by shape. Hero mascots sit side by side with an 8 px gap, never overlapped or ringed. The team room uses the `users` icon on a red tint.
- Mascots appear only as agent avatars: never as decoration in the menu, the side panel or controls.

## Typography

Nothing is downloaded, so the UI works offline. The Latin subsets of two variable fonts are bundled in `crates/saydo-ui/assets/fonts/` (SIL OFL 1.1, see `NOTICE.md`) and served by the UI server at `/assets/fonts/`. The system stack after each name is the fallback.

- Sans, for headings and text: `"Inter", "Segoe UI Variable Text", "Segoe UI", system-ui, -apple-system, Roboto, "Helvetica Neue", Arial, sans-serif`
- Mono: `"JetBrains Mono", "Cascadia Code", Consolas, ui-monospace, "SF Mono", "Liberation Mono", monospace`

| Role | Size | Weight |
| :--- | :--- | :--- |
| Chat title | 24 px, tracking -0.025em | 700 |
| Section title | 18 px (`--text-lg`) | 600 |
| Body (chat prose) | 13.5 px, line height 1.65, word-spacing 0.05em | 400 |
| Label, meta | 13 px (`--text-sm`) | 400 to 600 |
| Mono (paths, hashes, costs, timestamps, shortcuts) | 12 px | 400 |

Mono is for things a person might copy: paths, commands, model names, block hashes, timestamps and keyboard shortcuts (`Ctrl K`). Numbers in tables and receipts use tabular figures.

## Shape and space

- Cards (the chat and the side panel): 14 px corners, a 1 px hairline, no drop shadow, 10–12 px of shell around them.
- Tiles and inputs 8 px (`--radius`), chat cards and bubbles 12 px, chips, pills and badges fully round.
- Spacing steps: 4, 8, 12, 16, 24 px.
- One hairline border instead of shadows. Shadows are reserved for things that float: dialogs, the model menu, the toast and the "Jump to latest" button.
- Motion: state changes (colour, opacity, press) 100 ms ease-out. Surfaces entering 220 ms, leaving 150 ms. Loops only where they show a live state: typing, and the voice bars while voice mode listens, works or speaks. The bars follow the voice session state, not the microphone level. Everything respects `prefers-reduced-motion`.

## Icons

One inline SVG set, 24 x 24, 1.5 px round strokes (Lucide style), no fill. No icon font and no emoji as icons. Status marks (done, failed, running) are SVG or CSS too, never text glyphs such as a check mark character.

`ICONS` in `app.js` holds only `users`, the team-room tile; agents show their mascot instead (see Agent avatars). Interface icons are drawn inline in `index.html` and `app.js`.

Model makers are shown as a monogram tile (`.mark`): one or two letters on the rail colour with a hairline, accent-tinted once the provider is connected. Never a third-party logo.

The agent dialog offers **Auto** and every embedded mascot. A chosen mascot is stored in the agent's `icon` in `.saydo/agents.json` as the file stem (`s-star`) and wins over the role match. Older icon keys such as `shield` match no stem, so those agents stay on Auto.

## Voice

Write the way a careful colleague talks.

| Do | Instead of |
| :--- | :--- |
| Team Room | #crew channel |
| Shared notes | Canvas, episodic memory |
| Tidy up notes | Run Dream Cycle |
| Secrets | Surrogate handles |
| Commands agents may run | exec_allowlist |
| Activity log | Hash-chained event ledger |
| Demo mode | Simulated adapter |
| Start using (a skill) | Promote from quarantine |
| Spending limit | Budget ceiling |
| Local CLI | BYOA, Bring-Your-Own-Agent |
| Main model | Default provider, Auto backend |
| Connect a model | Add API key, configure backend |

- Sentence case everywhere: "Add API key", not "Add API Key".
- Buttons say what happens: "Approve & run", "Reject", "Remove agent". Never "OK" or "Submit".
- Errors say what went wrong and what to do next, in one or two sentences, without blame.
- Agents are "co-workers" and "advisors". Avoid "bot" in the interface.
- No exclamation marks, no hype words (powerful, seamless, magic), no emoji.

The precise terms still exist in `GLOSSARY.md` and in the code. The interface uses the plain ones.

## Accessibility baseline

- Every control is reachable by keyboard and shows a visible focus ring in the accent colour.
- Dialogs are native `<dialog>` elements with a labelled heading.
- Tabs use `role="tablist"` with arrow-key movement; panels are labelled by their tab.
- New chat replies are announced through one polite live region, not by re-reading the whole list. The steps of a working agent are shown but not announced; the chat is marked `aria-busy` while it works.
- On touch screens (`pointer: coarse`) buttons, tabs and chips are at least 44 px tall.
- The sidebar becomes an overlay below 960 px and the side panel below 1120 px. The layout is checked at 390 px wide.
