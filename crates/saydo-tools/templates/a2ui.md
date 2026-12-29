---
name: a2ui
description: Render safe, declarative A2UI v1.0 forms, cards, tabs, and Saydo widgets inline with the ui tool or as declarative Roam plugins.
---

# Declarative A2UI Surfaces

Use the `ui` tool when an interactive card, form, checklist, comparison view, or live Saydo widget is clearer than plain markdown text.

## Actions
- `create_surface`: Create a surface with `surface_id`, flat adjacency-list `components` (root component id `"root"`), and optional `data_model`.
- `update_components`: Add or replace components on an existing surface by `id`.
- `update_data_model`: Patch the surface data model at an RFC 6901 JSON Pointer `path`.
- `delete_surface`: Remove a surface.
- `list_surfaces`: Inspect active surfaces in this workspace.

## Approved Basic Catalog
`Card`, `Column`, `Row`, `Text`, `Button`, `TextField`, `CheckBox`, `ChoicePicker`, `Slider`, `DateTimeInput`, `Tabs`, `Modal`, `Divider`, `List`, `Icon`, `Image`, `Video`, `AudioPlayer`.

## Saydo Domain Widgets (`saydo.catalog/v1`)
Use real server-measured widgets instead of inventing metrics or file status:
- `SaydoMetricsRow`: Real ledger count, chain status, workspace name, and active model.
- `SaydoDiffCard`: Real git summary for the current workspace.
- `SaydoFileRef`: Validated workspace file path (`path` property, no `..`).
- `SaydoPlanCard`: Structured plan checklist wired to human approval.

## Data Binding & Actions
- Bind dynamic values with `{"path": "/field"}` so user edits stay local until submission.
- Wire buttons with `action: { "event": { "name": "submit_form", "context": { "field": { "path": "/field" } } } }`.
- Button clicks return a typed event to the agent; they never run file writes or shell commands directly.

## Guardrails
- Keep surfaces concise and scannable; use `variant: "primary"` for the single decisive action only.
- Use local relative paths or `data:image/*;base64,...` for media; external URLs are blocked.
- For reusable sidebar panels or widgets with zero arbitrary JavaScript, create a Roam plugin with `kind: "a2ui"` and entry `surface.jsonl`.
