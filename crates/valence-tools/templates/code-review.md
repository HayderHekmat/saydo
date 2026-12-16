---
name: code-review
description: Review the changes since a fixed commit, branch or tag against the repo's coding standards and against the spec. Use when asked to review a change.
---

# Code review

Review the difference between the current state and a fixed point on two separate axes. Standards: does the code follow the documented rules of this repository? Spec: does the code do what was asked? A change can pass one axis and fail the other, so the two are never merged.

## Steps

1. Pin the fixed point (commit, branch or tag). If the human gave none, end your answer with the question "Review since which commit, branch or tag?" and stop. Done when you have its name.
2. Capture the change with `shell`. Check that the fixed point resolves (`git rev-parse <fixed-point>`), then take the diff against the merge base (`git diff <fixed-point>...HEAD`) and the commit list (`git log <fixed-point>..HEAD --oneline`). If `shell` does not allow these commands, end your answer with a question asking for the diff. Done when the diff is not empty and you have read all of it.
3. Find the spec. Look in this order: a path the human gave; an issue or ticket named in the commit messages, if its text is in the workspace; a file under `docs/`, `specs/` or similar that matches the branch or feature name (use `fs` search). If nothing is found, end your answer with the question "Where is the spec for this change?". If the human says there is none, skip step 6 and write "no spec available" in the report. Done when you have the spec text or a confirmed "none".
4. Find the standards. With `fs`, list every file that documents how code is written here, such as `CODING_STANDARDS.md`, `CONTRIBUTING.md`, style guides and lint configuration. Done when the list is written, even if it is empty.
5. Standards pass. Read the diff hunk by hunk. Report (a) each breach of a documented rule, citing the file and the rule, and (b) each possible smell from the baseline below, naming it and quoting the hunk. A breach of a documented rule can be a hard violation; a smell is always a judgement call. A documented rule overrides the baseline. Skip whatever a formatter, linter or compiler already enforces. Done when every hunk has been read once.
6. Spec pass. Start again from the spec and set aside the findings of step 5. Report (a) requirements that are missing or partial, (b) behaviour that nobody asked for, (c) requirements that look implemented but wrong. Quote the spec line for each finding. Use `mcp` (code graph) to check the callers of changed functions when a requirement depends on them. Done when every requirement in the spec is marked met, partial, missing or wrong.
7. Report under two headings, `## Standards` and `## Spec`, each with its own findings. Do not merge or rank findings across the two. End with one line: the number of findings per axis and the worst finding within each. Done when both headings and the summary line are present.

## Smell baseline

Mysterious name; duplicated code; feature envy (a function that uses another type's data more than its own); data clumps (values that always travel together); primitive obsession; repeated switches on the same type; shotgun surgery (one change, many scattered edits); divergent change (one module edited for unrelated reasons); speculative generality; message chains; middle man; refused bequest.

## Rules

- Review only. Change no code unless asked.
- Ask `advisor` when you cannot tell whether a finding in a risky area is a real defect.

Adapted from mattpocock/skills (MIT).
