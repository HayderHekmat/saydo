# Intruder checks on the new groups (2026-12-19)

Each check took 4 atoms of a group plus 1 from the nearest other group, shuffled them, and asked a fresh judge (a small subagent with no other context) for the intruder. Puzzle texts are in `intruder_puzzles*.txt`. Group ids below are the ones in force at each check; the script `extend_catalogue.py` holds the final grouping.

| Round | Group under test (members shown) | Planted intruder | Judge's pick | Result and action |
| :- | :- | :- | :- | :- |
| 1 | G16 single-channel ownership: lease, grab, focus-stealing prevention, sector handoff | zone interlocks (G22) | focus-stealing prevention | Fail. G22 (2PL, zone interlocks) merged into G16; focus-stealing prevention moved out. |
| 1 | G19 speculation: speculative screenshot, client prediction, CPU speculation, dry-run | optimistic concurrency (G17) | dry-run | Fail. Dry-run moved out. |
| 2 | G16 merged: 2PL, sector handoff, lease, zone interlocks | priority inheritance (G21) | sector handoff (medium) | Fail. Priority inheritance moved into G16. |
| 2 | G17 validation: element ids, dry-run, MVCC, OCC | CPU speculation (G19) | dry-run (medium) | Fail. Speculation group merged into G17; dry-run moved to the containment group. |
| 2 | G25 human priority: user preempts, focus-stealing prevention, speed and separation, countdown | input grab (G16) | speed and separation | Fail. Focus-stealing prevention moved into G16. |
| 3 | G16 final: grab, zone interlocks, lease, priority inheritance | user preempts (human-priority group) | user preempts (high) | Pass. |
| 3 | G17 final: OCC, speculative screenshot, element ids, CPU speculation | change-gated capture (G18) | change-gated capture (medium) | Pass. |
| 3 | Containment: desktops, dry-run, job objects, helper process | covered-window capture (background-window group) | job objects (low) | Fail. Background-window group merged into containment (final G22). Not re-checked (cost bound). |

Single-source group (flag from step 6), noted, not resolved: G19 (streamed execution and the six-clock breakdown, both from freefall). It stays as is: its two atoms are different mechanisms (overlapping the stages, timing the stages) with one shared purpose. G20 holds time slicing (OS schedulers) and list scheduling (compilers), so it has two sources and is not flagged.

The checks were run by small, fresh judges, three rounds in all. The final G16 (7 members) and G17 (6 members) are broad. Fewer, larger groups mean fewer distinct-group combinations of new atoms, but more of the sampled sets still mix ownership, validation and observation atoms.
