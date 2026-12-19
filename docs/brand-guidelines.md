# Valence brand guidelines

The source of truth for how Valence looks and sounds. The tokens below are implemented by hand in `crates/valence-ui/assets/app.css` (the `:root` blocks). Change both together; there is no build step that syncs them.

## What Valence is

A calm workbench where a person directs a small team of software agents. The product should feel like a tidy tool, not a chat toy and not a cockpit.

Three words: **calm, plain, exact.**

- **Calm.** One accent colour, generous spacing, no motion that does not explain a state change.
- **Plain.** Everyday words on every label. Technical names appear once, in brackets or in a tooltip, where a person needs them to find a file.
- **Exact.** Numbers are real (cost, cache share, steps). Nothing is shown that the harness did not measure.

## Name and mark

- The name is **Valence**, capital V, never all caps.
- The mark is three atoms joined by bonds: a team that holds together. It is drawn with 2 px strokes in the accent colour (Plum), with a cyan nucleus, and sits left of the wordmark.
- Minimum clear space around the mark: the diameter of one atom.

## Colour

| Token | Light | Dark | Use |
| :--- | :--- | :--- | :--- |
| `--bg` | `#faf9f8` | `#0d0d0f` | Page |
| `--surface` | `#ffffff` | `#18181c` | Cards, bubbles, dialogs |
| `--rail` | `#f4f3f2` | `#111114` | Sidebar |
| `--border` | `#d6c1c9` | `#26262c` | Hairlines |
| `--ink` | `#1a1c1c` | `#f4f4f6` | Text |
| `--muted` | `#52434a` | `#a1a1aa` | Secondary text |
| `--accent` (Plum / violet) | `#4f0739` | `#c4b5fd` | Links, selection text, focus ring |
| `--on-accent` | `#ffffff` | `#1e0b45` | Text on the accent |
| `--accent-tint` | `#f3dde5` | `#2e1f4d` | Checked chips, receipt pills |
| `--neon` (Advisor violet) | `#6a45d6` | `#c4b5fd` | Advisors and second opinions only |
| `--neon-tint` | `#f1ecfd` | `#2e1f4d` | Review bubbles, advisor badge |
| `--ok` (Forest green) | `#1f510a` | `#4ade80` | Verified results, passing checks, savings |
| `--warn` (Ochre gold) | `#9b4500` | `#fb923c` | Pending plans, drafts, dry-run, changes asked |
| `--danger` (Crimson) | `#ba1a1a` | `#f87171` | Errors, failed commands, removal |
| `--on-danger` | `#ffffff` | `#450a0a` | Text on the danger fill |
| `--accent-fill` / `--on-accent-fill` | `#4f0739` / `#ffffff` | `#f4f4f6` / `#111114` | Primary buttons ("Approve and run"): plum in light, near-white in dark |
| `--brand` / `--on-brand` | `#4f0739` / `#ffffff` | `#6d28d9` / `#ffffff` | Logo tile and Send |
| `--selected` | `#f3dde5` | `#202026` | The open chat in the sidebar, the open side-panel tab |
| `--control` | `#ffffff` | `#202026` | Chips, secondary buttons, the message box |
| `--ok-tint` / `--on-ok-tint` | `#cdffb1` / `#0f3900` | `#0e2e24` / `#4ade80` | "Answered", "Pass", connected |
| `--warn-tint` / `--on-warn-tint` | `#ffdbca` / `#532200` | `#3b1d12` / `#fb923c` | "Needs you", plan waiting, "Screen: Dry run" |
| `--danger-tint` / `--on-danger-tint` | `#ffdad6` / `#93000a` | `#3b1419` / `#f87171` | "Decline" and other destructive buttons |
| `--bubble-user` / `--on-bubble-user` | `#ffffff` / `#1a1c1c` | `#6d28d9` / `#ffffff` | Your own message: a plain card in light, a filled bubble in dark |
| `--nucleus` (Nucleus cyan) | `#06b6d4` | `#06b6d4` | The dot at the centre of the mark and of each agent icon |

Rules:

- Dark mode follows the "Team room (Smooth Dark)" mockup: zinc surfaces in three steps (page `#0d0d0f`, rails `#111114`, cards `#18181c`, controls `#202026`), a violet brand, near-white primary buttons and pill-shaped buttons (`--radius-btn`). Light mode keeps plum and 8 px buttons.
- Plum (violet in dark) means "you can act on this". Ochre means "pending: a plan, a draft or a dry run waits for you". Green means "verified: a receipt or a passing check". Violet means "advice". Crimson means "failed or destructive". Do not use violet for anything else.
- Cyan is the nucleus only. It is too light for text (2.2:1 on its own tint) and never marks a control: every primary button, Send included, is the flat accent.
- Body text and its background keep a contrast of at least 4.5:1 in both themes. Text on the accent uses `--on-accent`, never a fixed white.
- Colour never carries meaning alone: a badge has words, a failed step has a label.

Agent avatars take one of six tones from the agent's id (plum, teal, ochre, rose, green, slate), mixed at 16 % into the surface for the tile and at 78 % into the ink for the icon. Advisors always use the violet and a round tile. In dark mode tiles are solid (orange, emerald, violet, teal, rose, zinc) with a white icon; advisors take a zinc round tile.

## Typography

Nothing is downloaded, so the UI works offline. The Latin subsets of the two faces are bundled in `crates/valence-ui/assets/fonts/` (SIL OFL 1.1, see `NOTICE.md`) and served by the UI server at `/assets/fonts/`. The system stack after each name is the fallback.

- Sans, for headings and text alike, as in the mockups: `"Space Grotesk", system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif`
- Mono: `"Space Mono", ui-monospace, "Cascadia Code", "SF Mono", Consolas, "Liberation Mono", monospace`

| Role | Size | Weight |
| :--- | :--- | :--- |
| Section title | 18 px (`--text-lg`), Space Grotesk | 600 |
| Body | 14 px (`--text-body`), line height 1.55 | 400 |
| Label, meta | 13 px (`--text-sm`) | 400 to 600 |
| Mono (paths, hashes, costs, exit codes) | 12 px | 400 |

Mono is for things a person might copy: paths, commands, model names, hashes. Numbers in tables and receipts use tabular figures.

## Shape and space

- Radius: 8 px for tiles and inputs (`--radius`), 14 px for chat bubbles, full for chips and badges.
- Spacing steps: 4, 8, 12, 16, 24 px.
- One hairline border instead of shadows. Shadows are reserved for things that float: dialogs, the model menu, the toast and the "Jump to latest" button.
- Motion: state changes (colour, opacity, press) 100 ms ease-out. Surfaces entering (messages, the jump button, menus) 220 ms. Leaving, 150 ms. Loops only where they show work in progress (typing, voice level). Everything respects `prefers-reduced-motion`.

## Icons

One inline SVG set, 24 x 24, 1.8 px round strokes, no fill except the nucleus dot. No icon font and no emoji as icons. Status marks (done, failed, running) are SVG or CSS too, never text glyphs such as a check mark character.

| Key | Meant for |
| :--- | :--- |
| `compass` | Coordinating, planning |
| `search` | Research |
| `shield` | Verifying, safety |
| `layers` | Architecture |
| `lightbulb` | Advice |
| `eye` | Review |
| `bot` | A general agent (default for new agents) |
| `code` | Programming |
| `pen` | Writing |
| `flask` | Testing, experiments |
| `wrench` | Maintenance |
| `book` | Documentation |
| `users` | The team room (reserved) |

Model makers are shown as a monogram tile (`.mark`): one or two letters on the rail colour with a hairline, accent-tinted once the provider is connected. Never a third-party logo.

An agent stores its icon key in `.valence/agents.json`. An unknown or empty key falls back to an icon picked from the agent's id, so every agent always has one. To add an icon, add its path data to `ICONS` in `app.js` and a row here.

## Voice

Write the way a careful colleague talks.

| Do | Instead of |
| :--- | :--- |
| Team room | #crew channel |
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
- Buttons say what happens: "Approve and run", "Remove agent". Never "OK" or "Submit".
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
