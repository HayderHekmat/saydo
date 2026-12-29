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

<!-- impeccable:design-map -->
Name: Saydo
Colors: primary: signal-red #ff2d38; neutral: obsidian-shell #09090b; status: verified-emerald #16a34a; status: caution-amber #f97316
Fonts: Inter (display, headline, body, label); JetBrains Mono (mono)
Type sizes: display 1.75rem, headline 1.125rem, body 0.84375rem, label 0.8125rem, mono 0.78125rem
Spacing: xs 4px, sm 8px, md 12px, lg 16px, xl 24px
Radius: btn 8px, surface 10px, composer 13px, card 14px, pill 999px
North Star: "The Obsidian Workbench"
Rules:
- The Shell Token Rule. Any element inside `.topbar`, `#sidebar`, or `.power-screen` must use `--shell*` tokens (or dark shell tones like `#141417` / `#27272a`)—never `--surface`, `--ink`, or `--muted`—because the outer shell remains dark in both light and dark themes.
- The Single Red Rule. Reserve Signal Red (`#ff2d38`) for primary action fills and error states so the eye immediately finds the one action that commits a change.
- The No Purple UI Rule. Purple is reserved strictly for the listener mascot avatar; never use purple in interface chrome, buttons, badges, or focus rings.
- The Flat Inside Rule. When an outer card (`stage-card`, `folder-dialog`, `browse-dialog`, `roam-dialog`, `#sidebar`) already draws a boundary, inner groups use background tone—not extra `1px` borders.
Elevation:
- Workspace panels & chat cards: Flat tonal steps (#09090b shell → #111113 stage → #141417 agent bubble → #0c0c0e code block) with zero stacked inner borders.
- Dialogs & floating sheets: Solid opaque --surface, single hairline var(--border), and crisp offset shadow (no backdrop-filter blur on .modal-dialog or .roam-dialog).
Don't:
- Don't add `backdrop-filter` blur, neon gradients, glows, sparkles, or purple UI chrome.
- Don't fetch fonts, icons, or assets from external CDNs at runtime—everything ships offline in `crates/saydo-ui/assets/`.
- Don't leak internal jargon (`Cell`, `Allowed prefixes`, `exec_allowlist`) into UI labels; use plain words (`Workspace`, `Allowed commands`, `Folder`).
- Don't place absolute-positioned controls over drawing canvases or let toolbars overlap zoom controls on narrow widths.
- Don't hardcode dark-only hex colors on components inside theme-switching cards or dialogs.
Do:
- Do keep `html` at the default `16px` and apply `font-size: var(--text-body)` on `body` only.
- Do use `--shell*` tokens for every control inside `.topbar` and `#sidebar`.
- (+4 more)
Components (8): Extendible Composer (`footer.composer-dock`), Roam Whiteboard (`#roam-dialog`), Primary Button, Sidebar Segmented Tab, Sidebar Menu Card, Secondary Button, Status Badge (Active), Dialog Sheet
Map: crates/saydo-ui/assets/
Full: .impeccable/design-full.md (read a section when you need its detail)
