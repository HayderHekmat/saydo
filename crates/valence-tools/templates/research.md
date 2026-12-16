---
name: research
description: Answer a question from the repository's own code and docs and save cited findings as a Markdown note. Use when facts must be gathered before deciding.
---

# Research

Investigate a question against primary sources and write the findings down with a source for every claim.

Limit: this harness has no web access. Research covers only what is inside the workspace: source code, tests, configuration, documentation, vendored dependencies and command output. A fact that needs an outside source is reported as unknown, not guessed.

## Steps

1. State the question in one sentence and split it into the facts needed to answer it. If the question is ambiguous, end your answer with the question that resolves it. Done when each needed fact is a line you can mark found or not found.
2. Locate the primary sources. Use `fs` list and search to find the code, tests, configuration and docs that own each fact. Use `mcp` (code graph) to find definitions, callers and dependencies. Prefer the code and its tests to a description of them. Done when each fact has at least one candidate source or is marked "no source in workspace".
3. Read each source and follow every claim back to the place that owns it. A document that describes behaviour is a pointer; the code that implements it is the source. If the two disagree, record both and trust the code. Done when each found fact has a file path with a line or section.
4. Verify by running where reading is not enough, for example a version, a help text or a test. Run it with `shell` and keep the command and the relevant output lines. Done when each fact that can be checked by running has been checked, or you have noted that the command is not allowed.
5. Write the findings to one Markdown file with `fs`: the question, a short answer, then each claim followed by its source (path and line, or command). Put the facts found nowhere in the workspace under an "Unknown" heading, each with the outside source that would settle it. Done when no claim in the file lacks a source.
6. Save the file where the repository already keeps such notes (look for `docs/`, `notes/` or `research/`). If there is no such place, choose a sensible one. Done when the file is written and your answer gives its path and the short answer.

## Rules

- Do not answer from memory of how a library or tool usually behaves. Cite the copy in the workspace or mark the fact unknown.
- Ask `advisor` one precise question when sources conflict and you cannot tell which is authoritative.

Adapted from mattpocock/skills (MIT).
