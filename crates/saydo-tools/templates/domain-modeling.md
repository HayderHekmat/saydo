---
name: domain-modeling
description: Sharpen project terminology and record decisions. Use when terms are vague or conflicting, when editing GLOSSARY.md, or when writing an ADR.
---

# Domain modeling

Keep the project's language precise and its hard decisions written down. Use this when you are changing the model, not when you are only reading the glossary.

## Glossary

1. Locate the glossary with `fs`. A root `GLOSSARY.md` means one context. A root `GLOSSARY-MAP.md` means several: it lists each context's own `GLOSSARY.md`, so pick the one the topic belongs to, and if that is unclear end your answer with the question. Done when you know which file applies, or that none exists yet.
2. Challenge conflicts. When the human uses a term differently from the glossary, say so and end your answer with the question of which meaning holds. Done when the term has one meaning.
3. Sharpen vague terms. When a word is vague or covers two concepts, propose one precise term for each and end your answer with the question of which is meant. Done when the human has chosen.
4. Test with scenarios. Invent a concrete edge case on the boundary between two concepts and ask how it is handled. Done when the boundary can be stated in one sentence.
5. Check against the code. When the human says how something works, verify it with `fs` search or `mcp` (code graph). If the code disagrees, quote the place and end your answer with the question of which is right. Done when statement and code agree, or the human has acknowledged the difference.
6. Write each resolved term to the glossary at once with `fs`. Do not batch them. Create the file only when the first term is resolved. Done when the entry is in the file.

Entry format:

    **Term**:
    One or two sentences that say what it is, not what it does.
    _Avoid_: other words for it that must not be used

Glossary rules: choose one word per concept and list the others under `_Avoid_`. Include only terms specific to this project, not general programming concepts. Group terms under subheadings when clusters appear. Keep out implementation details, specs and notes.

## Decision records (ADR)

7. Propose an ADR only when all three hold: the decision is hard to reverse, a future reader would be surprised by it, and it came from a real trade-off between alternatives. If one fails, write no ADR. Done when you have checked all three.
8. End your answer with the question of whether to record the decision. Done when the human agrees.
9. Find the next number: list `docs/adr/` with `fs`, take the highest number and add one. Create the directory only for the first ADR. Done when you have a file name such as `0007-short-slug.md`.
10. Write the file with `fs`: a title line that names the decision, then one to three sentences giving the context, the decision and the reason. Add a status, the options considered or the consequences only when they carry real information. Done when a reader who was not present can tell what was decided and why.

Adapted from mattpocock/skills (MIT).
