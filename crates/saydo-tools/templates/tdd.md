---
name: tdd
description: Build a feature or fix a bug test-first in small red-green cycles. Use when asked for TDD, tests first, or a regression test.
---

# Test-driven development

Work in a red-green loop: one failing test, then the least code that passes it. Tests check behaviour through a public interface, never through internals.

## Steps

1. Read the context. If `GLOSSARY.md` or `docs/adr/` exist, read them with `fs` so test names use the project's terms. Find the test command and one existing test to copy the style from. Done when you can name the command that runs a single test.
2. List the seams. A seam is a public boundary where behaviour can be observed without reaching inside. Write down each seam you intend to test, with one line on what it catches and what it misses. Use `mcp` (code graph), if available, to find the callers of the interface. Done when the list is written.
3. Confirm the seams. End your answer with the question "Which of these seams should I test?" and stop. Write no test at a seam the human has not confirmed. Done when the human has answered.
4. Write one failing test for the next smallest behaviour at a confirmed seam. Take the expected value from an independent source (the spec, a worked example, a known-good literal), never recomputed the way the code computes it. Done when the test exists and its name states the behaviour.
5. Run the test with `shell` and watch it fail. Done when it fails because the behaviour is missing, not because of a compile or setup error.
6. Write the least code that makes this test pass. Add nothing for tests you have not written yet. Done when `shell` shows the test passing.
7. Run the full tests of the touched module with `shell`. If another test broke, fix the code, not that test. Done when all pass.
8. Repeat steps 4 to 7, one behaviour per cycle, and let each cycle shape the next test. Done when every confirmed seam has its agreed behaviours covered.

## Rules

- Never write all tests first and all code afterwards. One test, one implementation, repeat.
- Reject a test that mocks internal collaborators, calls private functions, or checks a side channel (for example reading the database instead of using the interface). The sign: it breaks on a refactor that did not change behaviour.
- Reject a test whose assertion repeats the code's own calculation. It can never disagree with the code.
- Do not refactor inside the loop. Note the idea and do it afterwards, with the tests passing.
- Ask `advisor` before changing a public interface that other code depends on.

Adapted from mattpocock/skills (MIT).
