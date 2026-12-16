---
name: diagnosing-bugs
description: Diagnose a hard bug or performance regression with a reproducing command first. Use when something is broken, failing, flaky or slow.
---

# Diagnosing bugs

Find the cause with evidence, not by reading code and guessing. Skip a step only if you state why.

Redact first: replace every secret in the commands, output and logs you show with `<REDACTED>`, and quote only the lines that carry the signal.

## Steps

1. Build a feedback loop: one command, run with `shell`, that fails on this bug and would pass once it is fixed. Try in this order: a failing test at an interface that reaches the bug; a command-line run on a fixture input compared with known-good output; a saved input or log replayed through the code path; a small throwaway harness that calls the faulty path directly; many random inputs for a "sometimes wrong" bug; an automated check that can be bisected between a good and a bad version; the same input through the old and the new version with the outputs compared. Done when you have run the command at least once and it reports the exact symptom the human described.
2. If no loop can be built, stop. List what you tried and end your answer with a question asking for a reproducing environment, a redacted log or captured input, or permission to add temporary logging. Form no theory without a loop. Done when the human has answered and step 1 succeeds.
3. Tighten the loop. Assert on the specific symptom, not on "did not crash". Narrow the scope until it runs in seconds. Fix time, random seeds and files so the verdict is the same on every run. For a flaky bug, repeat the trigger until the failure rate is high enough to work against. Done when the command is fast, gives the same verdict on every run, and needs no human.
4. Minimise. Remove inputs, callers, configuration and steps one at a time, and rerun the loop after each removal. Done when removing any remaining element makes the loop pass.
5. Write three to five ranked hypotheses before testing any. State each as a prediction: "If X is the cause, changing Y makes the failure disappear." Drop a hypothesis that makes no prediction. Show the list in your answer, then continue with your own ranking. Done when every hypothesis has a prediction.
6. Test the hypotheses one at a time, changing one variable per run. Add a few logs at the boundaries that tell the hypotheses apart; never log everything. Start every temporary log line with one unique tag such as `[DEBUG-a4f2]`. For a slow path, measure a baseline first, then bisect. Done when one prediction is confirmed and the others are ruled out.
7. Before fixing, find every caller of the function you will change with `mcp` (code graph) or `fs` search. Ask `advisor` if the fix is risky or irreversible. Done when you know which callers the fix affects.
8. Turn the minimised case into a regression test at an interface that exercises the bug the way real callers trigger it, and run it to see it fail. If no such interface exists, write no test and report that as a finding. Then apply the fix. Done when the regression test passes and the loop from step 1 passes on the original, unminimised case.
9. Clean up. Search for the debug tag with `fs` and remove every hit. Delete throwaway harnesses. Done when the search returns nothing and your answer states the confirmed cause, the fix, and any missing test interface.

Adapted from mattpocock/skills (MIT).
