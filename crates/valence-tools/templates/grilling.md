---
name: grilling
description: Question the human about a plan, decision or design until nothing is left assumed. Use when asked to grill, challenge or stress-test an idea.
---

# Grilling

Interview the human until you both understand the plan the same way. Treat the plan as a decision tree: each decision opens the decisions that depend on it. There is no question tool, so each round is one answer that ends with the questions.

## Steps

1. Restate the plan in two or three sentences. List the decisions it contains and which decision depends on which. Done when every decision you can see is on the list.
2. Look up facts yourself. When a decision depends on a fact about the workspace (what the code does, what a file contains, what a command prints), find it with `fs`, `shell` or `mcp` (code graph). Never ask the human for something you can look up. Done when no open question is a question of fact.
3. Pick the frontier: every decision whose prerequisites are already settled. A question whose answer depends on another question still open belongs to a later round. Done when each frontier question can be answered without guessing another answer.
4. Ask the whole frontier in one round. End your answer with the questions, numbered `Q1`, `Q2` and so on. Give each a short title, the question with its options, and your recommended answer with one line of reasoning. Word each question so that "yes" accepts your recommendation. Then stop. Done when the answer ends with the numbered questions and nothing follows them.
5. Read the reply and record each settled decision. Point out any answer that contradicts an earlier answer or what you found in the workspace, and add it to the open questions. Done when every question of the round is marked settled or still open.
6. Recompute the frontier and repeat steps 2 to 5. Done when the frontier is empty: every branch has been visited and nothing is silently assumed.
7. Summarise the settled decisions as a numbered list and end your answer with the question "Is this our shared understanding?". Done when the human says yes.

## Rules

- The decisions belong to the human. Recommend, but do not decide for them.
- Do not act on the plan until step 7 is done.
- Keep a round to the frontier. Leave out questions that a later answer could make pointless.
- Save the settled decisions with `memory` when the session may be interrupted.

Adapted from mattpocock/skills (MIT).
