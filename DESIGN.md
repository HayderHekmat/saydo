---
name: Saydo
description: Calm, plain, exact local-first workspace for directing a jailed team of AI coding agents.
colors:
  signal-red: "#ff2d38"
  accent-fill: "#dc2626"
  accent-fill-hover: "#b91c1c"
  accent-text-light: "#b91c1c"
  accent-text-dark: "#ff5a63"
  obsidian-shell: "#09090b"
  obsidian-hover: "#18181b"
  obsidian-card: "#141417"
  obsidian-surface: "#16161a"
  obsidian-elevated: "#23232a"
  shell-ink: "#f4f4f5"
  shell-muted: "#a1a1aa"
  canvas-light: "#f4f4f5"
  surface-light: "#ffffff"
  border-light: "#e4e4e7"
  ink-light: "#09090b"
  muted-light: "#52525b"
  ink-dark: "#ececef"
  muted-dark: "#94949e"
  muted-dim-dark: "#8e8e98"
  verified-emerald: "#16a34a"
  verified-text-light: "#15803d"
  verified-text-dark: "#4ade80"
  caution-amber: "#f97316"
  caution-text-light: "#c2410c"
  caution-text-dark: "#fb923c"
  danger-text-light: "#b91c1c"
  danger-text-dark: "#f87171"
  accent-tint-light: "#ffe4e6"
  ok-tint-light: "#dcfce7"
  ok-tint-ink-light: "#14532d"
  warn-tint-light: "#ffedd5"
  warn-tint-ink-light: "#9a3412"
  danger-tint-light: "#fee2e2"
  danger-tint-ink-light: "#991b1b"
typography:
  display:
    fontFamily: "Inter, Segoe UI Variable Text, Segoe UI, system-ui, -apple-system, Roboto, Helvetica Neue, Arial, sans-serif"
    fontSize: "1.75rem"
    fontWeight: 650
    lineHeight: 1.18
    letterSpacing: "-0.025em"
  headline:
    fontFamily: "Inter, Segoe UI Variable Text, Segoe UI, system-ui, -apple-system, Roboto, Helvetica Neue, Arial, sans-serif"
    fontSize: "1.125rem"
    fontWeight: 600
    lineHeight: 1.3
  body:
    fontFamily: "Inter, Segoe UI Variable Text, Segoe UI, system-ui, -apple-system, Roboto, Helvetica Neue, Arial, sans-serif"
    fontSize: "0.84375rem"
    fontWeight: 400
    lineHeight: 1.55
  label:
    fontFamily: "Inter, Segoe UI Variable Text, Segoe UI, system-ui, -apple-system, Roboto, Helvetica Neue, Arial, sans-serif"
    fontSize: "0.8125rem"
    fontWeight: 500
    lineHeight: 1.35
  mono:
    fontFamily: "JetBrains Mono, Cascadia Code, Consolas, ui-monospace, SF Mono, Liberation Mono, monospace"
    fontSize: "0.78125rem"
    fontWeight: 400
    lineHeight: 1.55
rounded:
  btn: "8px"
  surface: "10px"
  composer: "13px"
  card: "14px"
  pill: "999px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
components:
  button-primary:
    backgroundColor: "{colors.accent-fill}"
    textColor: "{colors.shell-ink}"
    rounded: "{rounded.pill}"
    height: "32px"
    padding: "0 14px"
  button-primary-hover:
    backgroundColor: "{colors.accent-fill-hover}"
  button-secondary:
    backgroundColor: "{colors.obsidian-elevated}"
    textColor: "{colors.ink-dark}"
    rounded: "{rounded.btn}"
    padding: "6px 12px"
  sidebar-tab:
    backgroundColor: "{colors.obsidian-card}"
    textColor: "{colors.shell-muted}"
    rounded: "{rounded.btn}"
    height: "32px"
    padding: "0 10px"
  sidebar-tab-active:
    backgroundColor: "{colors.obsidian-elevated}"
    textColor: "{colors.shell-ink}"
  dialog-sheet:
    backgroundColor: "{colors.obsidian-surface}"
    textColor: "{colors.ink-dark}"
    rounded: "{rounded.card}"
---

# Design System: Saydo

## Overview

**Creative North Star: "The Obsidian Workbench"**

Saydo looks like a tidy, trustworthy desktop tool built for one job: directing a small team of AI coding agents inside one jailed folder with human approval on every change. The outer frame—left icon rail, sidebar, and top bar—stays quiet matte obsidian (`#09090b`) in both themes, anchoring the workspace while inner cards, dialogs, and the conversation canvas switch cleanly between crisp light (`#ffffff` on `#f4f4f5`) and calm dark (`#16161a` on `#09090b`).

Restraint carries authority. Color appears only where meaning demands it: Signal Red marks the single decisive action (`Approve & run`, `Send`, `Save & open`), Emerald marks verified/active states and second opinions, and Amber marks waiting plans or caution. There are no neon gradients, glass blur on dialogs, decorative glows, robots, or sparkles.

**Key Characteristics:**
- Always-dark obsidian outer shell (`--shell`) framing theme-switching workspace cards.
- Flat tonal surface separation instead of stacked hairline borders.
- 100% offline bundled variable fonts (`Inter` and `JetBrains Mono`, SIL OFL 1.1).
- Plain-language UI labels everywhere; technical identifiers appear only where needed to locate a file or verify a receipt.
- Plush "S" WebP mascots used exclusively as agent avatars, never as UI decoration.

## Colors

Saydo uses a quiet neutral palette paired with one decisive brand red and two restrained status hues.

### Primary
- **Signal Red** (`#ff2d38`, hover `#dc2626`): Primary fills only (`Send`, `Approve & run`, `Save & open`, brand mark).
- **Text-Safe Accent** (light `#b91c1c`, dark `#ff5a63`): Interactive text accents meeting WCAG AA contrast (≥ 4.5:1) against their card backgrounds.

### Status
- **Verified Emerald** (`#16a34a`, text light `#15803d`, text dark `#4ade80`): Active folder badges, intact audit log pills, and second-opinion review notes.
- **Caution Amber** (`#f97316`, text light `#c2410c`, text dark `#fb923c`): Pending plans awaiting approval, warnings, and speaking indicators.
- **Danger Red** (text light `#dc2626`, text dark `#f87171`): Errors, failed commands, and destructive confirmations.
- **Status Tints (Light Mode Containers):** Accent tint `#ffe4e6`, Verified tint `#dcfce7` (ink `#14532d`), Caution tint `#ffedd5` (ink `#9a3412`), Danger tint `#fee2e2` (ink `#991b1b`).

### Neutral — Fixed Shell (both themes)
- **Obsidian Shell** (`#09090b`): Sidebar, icon rail, top bar, and background behind workspace cards.
- **Obsidian Hover** (`#18181b`): Hover surface for shell controls, roster items, and menu cards.
- **Shell Card** (`#141417`): Flat tonal fill for sidebar menu cards, voice row, segmented bar, and command trigger.
- **Shell Ink / Shell Muted** (`#f4f4f5` / `#a1a1aa`): High-contrast text and icons on the obsidian shell in both light and dark modes.

### Neutral — Workspace Cards (theme-aware)
- **Light Mode:** Background `#f4f4f5`, card surface `#ffffff`, border `#e4e4e7`, ink `#09090b`, muted `#52525b`.
- **Dark Mode:** Background `#09090b`, card surface `#16161a`, elevated `#23232a`, border `rgba(255, 255, 255, 0.08)`, ink `#ececef`, muted `#8a8a93`, muted-dim `#8e8e98`.

### Named Rules
**The Shell Token Rule.** Any element inside `.topbar`, `#sidebar`, or `.power-screen` must use `--shell*` tokens (or dark shell tones like `#141417` / `#27272a`)—never `--surface`, `--ink`, or `--muted`—because the outer shell remains dark in both light and dark themes.

**The Single Red Rule.** Reserve Signal Red (`#ff2d38`) for primary action fills and error states so the eye immediately finds the one action that commits a change.

**The No Purple UI Rule.** Purple is reserved strictly for the listener mascot avatar; never use purple in interface chrome, buttons, badges, or focus rings.

## Typography

**Display / Body / UI Fonts:** `Inter` (bundled variable `inter.woff2`, weight axis `100–900`, SIL OFL 1.1) with system sans fallbacks.
**Mono / Code / Path Font:** `JetBrains Mono` (bundled variable `jetbrains-mono.woff2`, weight axis `100–800`, SIL OFL 1.1) for file paths, diffs, terminal output, and audit hashes.

### Hierarchy
- **Root Scale:** `html` stays at the browser default `16px`; `body` sets `font-size: var(--text-body)` (`0.84375rem` / `13.5px`) so `rem` units never double-scale.
- **Display / Empty-state headline:** `650` weight, `clamp(1.4rem, 1rem + 1.6vw, 2rem)`, `line-height: 1.15–1.18`, tracking `-0.025em`.
- **Headline / Dialog title:** `600` weight, `1.125rem` (`18px`), `line-height: 1.3`.
- **Body / Chat prose:** `400` weight, `13.5px`, `line-height: 1.55–1.65`.
- **UI Labels / Controls:** `500–600` weight, `12px–13px`, `line-height: 1.3`. Never ship functional UI text below `11px`.
- **Mono / Diffs / Paths:** `12px–12.5px`, `line-height: 1.5–1.6`, `tabular-nums` for counts, costs, and zoom labels.

## Layout

- **App Shell:** CSS Grid with a fixed obsidian top bar, narrow left icon rail, `300px` team/workspace sidebar, fluid center `.stage-card`, and optional right `.workspace-drawer`.
- **Responsive Breakpoints:**
  - `max-width: 900px`: Roam bottom dock compacts its spacer; brush palette stretches full width.
  - `max-width: 680px`: Tighter chat padding, user bubbles expand to `90%`.
  - `max-width: 640px`: `.hero-card` stacks vertically; `.hero-copy` resets `flex: 0 0 auto; width: 100%` so `flex-basis` never inflates vertical height.
  - `max-width: 520px`: `.cell-new-row` and `.browse-new-row` stack vertically.
  - `pointer: coarse`: Minimum `44px` touch target height on `.sb-seg-tab`, `.sb-card`, `.saved-cell-open`, `.browse-list button`, and primary action buttons.
- **Dialog Pairing:** Both `#folder-dialog` and `#browse-dialog` share `width: min(560px, 94vw)` so switching between them causes zero width jump.

## Elevation & Depth

Saydo favors calm tonal layering over heavy drop shadows.

- **Workspace panels & chat cards:** Flat tonal steps (`#09090b` shell → `#111113` stage → `#141417` agent bubble → `#0c0c0e` code block) with zero stacked inner borders.
- **Dialogs & floating sheets:** Solid opaque `--surface`, single hairline `var(--border)`, and crisp offset shadow (no `backdrop-filter` blur on `.modal-dialog` or `.roam-dialog`).

**Shadow Vocabulary:**
- Light modal shadow: `0 10px 28px rgba(0, 0, 0, 0.24)`
- Dark modal shadow: `0 12px 32px rgba(0, 0, 0, 0.42)`
- Roam floating brush dock: `0 6px 18px rgba(0, 0, 0, 0.28)`

**The Flat Inside Rule.** When an outer card (`stage-card`, `folder-dialog`, `browse-dialog`, `roam-dialog`, `#sidebar`) already draws a boundary, inner groups use background tone—not extra `1px` borders.

## Shapes

- **Controls & buttons:** Gently curved (`8px` radius; pill `999px` on composer primary/voice/stop actions and mention/status badges).
- **Menu cards & recessed lists:** `10px` radius (`.sb-card`, `.sb-seg`, `.saved-cells-list`, `.browse-list`, `.roam-toolbar`).
- **Composer box:** `13px` radius, hairline focus ring on `:focus-within`.
- **Stage & modal sheets:** `14px` radius (`--radius-card`).
- **Avatars:** Rounded square (`--radius`), never overlapping rings that slice transparent mascots.

## Components

- **Segmented Sidebar Switcher (`Chats | Tools | Workspace`):** Flex container (`padding: 3px; gap: 3px; border-radius: 10px; background: #141417`) with proportional `flex: 1 1 auto; height: 32px; padding: 0 10px; font-size: 12px;` tabs so longer labels like `Workspace` never crowd edges.
- **Sidebar Menu Cards (`.sb-card`):** Flat tonal `#141417` rows (`padding: 10px 12px; border-radius: 10px`) with left-aligned label, right-aligned meta value (`margin-left: auto`), and subtle trailing chevron that nudges right on hover.
- **Extendible Composer (`footer.composer-dock`):** Discoverable `@mention` strip (right-edge fade mask + thin scrollbar), vertical-resizable textarea (`resize: vertical; max-height: 42vh`), and `#composer-expand-btn` toggle (`min-height: 190px; max-height: 50vh`).
- **Folder & Browse Dialogs (`#folder-dialog`, `#browse-dialog`):** Matching `560px` sheets with single-line scrollable path bar, recessed borderless list, distinct `Up` row divider, inline subfolder creation, `Copy path`, and `openConfirmDialog()` safety checks.
- **Roam Whiteboard (`#roam-dialog`):** Two-tier header (`Roam` actions row + scrollable participant strip), slim top-center horizontal brush dock leaving the canvas open, dedicated bottom bar preventing toolbar/zoom overlap, and docked plugins drawer.

## Do's and Don'ts

### Do:
- **Do** keep `html` at the default `16px` and apply `font-size: var(--text-body)` on `body` only.
- **Do** use `--shell*` tokens for every control inside `.topbar` and `#sidebar`.
- **Do** use tonal background steps (`--bg`, `--surface`, `--elevated`) instead of stacking `1px` borders inside cards or dialogs.
- **Do** confirm destructive or folder-boundary actions with `openConfirmDialog()` and preserve unsaved edits (`state.dirtyForms`).
- **Do** keep all functional UI text at `11px` or larger and maintain ≥ 4.5:1 contrast across both light and dark modes.
- **Do** respect `prefers-reduced-motion` and keep `44px` minimum targets on `pointer: coarse`.

### Don't:
- **Don't** add `backdrop-filter` blur, neon gradients, glows, sparkles, or purple UI chrome.
- **Don't** fetch fonts, icons, or assets from external CDNs at runtime—everything ships offline in `crates/saydo-ui/assets/`.
- **Don't** leak internal jargon (`Cell`, `Allowed prefixes`, `exec_allowlist`) into UI labels; use plain words (`Workspace`, `Allowed commands`, `Folder`).
- **Don't** place absolute-positioned controls over drawing canvases or let toolbars overlap zoom controls on narrow widths.
- **Don't** hardcode dark-only hex colors on components inside theme-switching cards or dialogs.
