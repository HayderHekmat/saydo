# ADR 0009: Routines run inside the UI server

## Status
Accepted

## Context
The Schedules settings only exported an Antigravity `sidecar.json` and offered a demo tick, so nothing ran on its own unless the operator wired up an outside scheduler. The alternatives were: keep exporting files for the operating-system scheduler or Antigravity, or let Valence wake its own Routines.

## Decision
1. A Routine (task, Schedule, target agent or team) is stored per folder in `valence.json`.
2. The UI server's Heartbeat checks the Routines of its active folder once a minute while `valence ui` runs, with or without an open browser tab. A due Routine sends its task into the target chat as a scheduled message, the same path a typed message takes.
3. Schedules use this computer's local time, daylight saving included. There is no named time zone.
4. A time that passes while Valence is not running, or while the previous Run is still waiting for a busy chat, is recorded as Missed. Nothing is caught up on start.
5. A Run is unattended: it uses the spending limit a typed message to that chat would have (or the Routine's own), no plan approval, no second opinion, and desktop live control is refused.
6. Three failed Runs in a row pause the Routine, and the emergency stop pauses every Routine of the folder; either way a note in the Routine's chat says so.
7. The sidecar export stays in the command line (`valence heartbeat --export-sidecar`) and leaves the UI.

## Consequences
- **Positive:** Routines work with nothing else installed, and their replies land in the chat people already read.
- **Trade-off:** Nothing runs while Valence is closed. Missed runs are shown, not repeated. A machine that travels across time zones shifts its Routines with it.
