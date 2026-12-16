# Proposals (decode step)

Twelve proposals: ranked sets 1 to 8 (beta 0.7), then L001, L002 (LLM arm) and R001, R002 (random arm). Each was decoded once, from the atom texts and the frame only. No numbers are invented; where a number is needed the text says "to be measured". Assumptions are marked **(assumption)**.

Names of existing Valence parts used below: ledger (hash-chained event log), budget breaker, router (tier escalation), Sentinel (the security jail), `mcp` tool (bridge to the code-graph server), heartbeat (scheduler).

---

## P01. Blast-radius feed-forward (set C0001: A009, A037, A055)

1. **Problem, for whom.** The router raises the model tier only after errors have happened. An edit to a widely used function causes those errors predictably. The user pays for the failed cheap turns first.
2. **Concept.** After each file write the harness asks the code graph which functions changed and how much code depends on them. A large result is a measured disturbance. The harness reacts at once, before any error, by switching the agent to a more careful profile for the rest of the task.
3. **Mechanism.**
	1. After a successful write the harness (not the model) calls change detection through the `mcp` tool and gets the changed functions and their dependents (A055).
	2. The count of dependents is compared with a mark, value to be measured (A037: act on the measured disturbance, not on the later error).
	3. Above the mark the harness applies a "careful" profile: a preset with a higher starting tier and review switched on (A009).
	4. One line of steering is appended after the history. The prompt prefix is not touched.
4. **Why it works.** The size of the dependent set is known the moment the edit is made; the errors it causes arrive several turns later. Acting on the first signal removes the cheap failed turns in between.
5. **What it needs.** The code-graph server reachable; a profile field for the careful preset; the router's existing tier floor.
6. **Risks and assumptions.** **(assumption)** dependents count predicts error likelihood. **(assumption)** change detection is fast enough to run after every write; latency to be measured. Without the server the feature does nothing and the run behaves as today.
7. **The one test.** Replay a fixed set of recorded edit tasks with and without the feature and compare failed cheap-tier turns and total cost per task.

---

## P02. Caller checklist with a sticky switch (set C0021: A027, A036, A054)

1. **Problem, for whom.** An agent edits a function and finishes without looking at the code that calls it.
2. **Concept.** Before the final answer of a task that changed code, the harness shows the agent a short checklist. One item lists the callers of each edited function and must be confirmed. Whether the checklist is required is decided by a switch with two marks so that it does not flip during the run.
3. **Mechanism.**
	1. For each edited function the harness fetches its callers by graph traversal (A054).
	2. If the number of callers passes an upper mark the task enters the "checklist required" state; it leaves that state only below a lower mark (A036).
	3. At the pause point before the final answer the agent confirms each item of the list (A027).
4. **Why it works.** The checklist catches an omitted routine step. The call graph makes the item concrete.
5. **What it needs.** Code-graph server; a pause point before the last turn.
6. **Risks and assumptions.** The switch is evaluated once, at one pause point; there is no signal that hovers around a mark. **(assumption)** the two-mark switch has a job at all.
7. **The one test.** Count tasks where a caller was broken by an edit, with and without the checklist.

---

## P03. Read ledger balanced against the call closure (set C0057: A003, A017, A054)

1. **Problem, for whom.** Agents read files that have nothing to do with the task. The tokens are spent and nobody sees it.
2. **Concept.** At task start the agent names the functions the task is about. The harness computes everything those functions reach or are reached by. Code outside that closure is treated as dead for this task. Every file read is booked twice, once as tokens spent and once against the function in the closure that justifies it; a read with no justifying function shows up as an imbalance.
3. **Mechanism.**
	1. The call graph gives the closure of the named functions (A054).
	2. Code outside the closure is not needed by the task's result and is marked as not worth reading (A017).
	3. Each read is entered as a debit (tokens) and a credit (justifying function); the per-task totals must balance, and the difference is reported as wasted reading (A003).
4. **Why it works.** Reachability from the task's functions, not the agent's curiosity, decides what is relevant.
5. **What it needs.** Code-graph server; a map from file regions to functions for every read.
6. **Risks and assumptions.** **(assumption)** the call graph is complete; dynamic dispatch, macros and configuration files are outside it. **(assumption)** mapping reads to functions is cheaper than the reading it saves.
7. **The one test.** On recorded tasks, the share of read tokens outside the closure, and whether blocking those reads changes the success rate.

---

## P04. Workspace reconciliation on the heartbeat (set C0029: A003, A038, A055)

1. **Problem, for whom.** A co-worker agent and a person change the same workspace. The agent does not know what the person changed, and nobody knows whether a file changed without passing the file tool (for example as a side effect of a shell command).
2. **Concept.** A file change has two records: the write event in the ledger and the change on disk. A scheduled job without any model call compares the two. Anything that does not balance is reported, and the balanced remainder becomes a short "changed since you last looked" list by function for the next task.
3. **Mechanism.**
	1. The heartbeat starts the job when it is due; no tokens are spent (A038).
	2. The job lists what changed on disk since the last run and, when the code graph is available, names the changed functions (A055).
	3. The job lists the writes recorded in the ledger for the same period.
	4. The two lists must agree like the two sides of a double entry (A003). A change on disk without a ledger write is an unrecorded change; a ledger write without a change on disk is a lost or reverted write.
	5. The result is appended to the ledger as one event and shown in the UI.
4. **Why it works.** The ledger already holds one side. The disk holds the other. Comparing them needs no judgment, only bookkeeping.
5. **What it needs.** **(assumption)** write events in the ledger carry the path and a content hash; today the tool event stores tool name, call id and output, so the arguments must be added. A file-hash walk inside the workspace. Ignore rules for build output.
6. **Risks and assumptions.** Build commands legitimately create many files; without ignore rules the report is noise. **(assumption)** unrecorded changes are worth showing to the user.
7. **The one test.** Change one file by hand and one through a shell command between two agent writes; the job must report exactly those two as unrecorded and the agent writes as balanced.

---

## P05. Recipe regression bisect (set C0045: A001, A025, A051)

1. **Problem, for whom.** A saved task that worked last week fails today. Between the two runs the user promoted skills, edited memory and changed the prompt. Which change broke it is unknown.
2. **Concept.** A repeatable task is saved as a recipe file. Every run of a recipe is recorded in the ledger together with fingerprints of what shaped it. When a recipe goes from success to failure the harness takes the last good and the first bad run and searches the ordered changes between them by halving.
3. **Mechanism.**
	1. A recipe file holds the prompt, the tools and named parameters (A025).
	2. Each run appends events to the ledger, including the prefix fingerprint and hashes of the skill and memory files in use (A001).
	3. The ledger gives a known good and a known bad point and the ordered changes between them.
	4. The harness re-runs the recipe with the first half of the changes applied, and continues in the half that contains the fault (A051).
4. **Why it works.** The ledger makes the history ordered and trustworthy, the recipe makes the test repeatable, and halving keeps the number of paid re-runs logarithmic.
5. **What it needs.** A recipe format; stored earlier versions of skill and memory files **(assumption: these must be added)**; a way to run with an older set of files.
6. **Risks and assumptions.** **(assumption)** a model run is repeatable enough to serve as a test; a run that fails by chance sends the search the wrong way. Re-runs repeat side effects unless they are read-only.
7. **The one test.** Plant one breaking edit among several harmless ones in a skill file; the search must name the planted edit.

---

## P06. Navigated batch (set C0010: A018, A029, A047)

1. **Problem, for whom.** Routine sequences (find, read, patch, test) cost one model turn per tool call, and every intermediate output is paid for as context.
2. **Concept.** The model writes one batch of tool calls. The host runs them in order and returns only the last result. Because the model no longer sees the steps in between, a navigator watches them instead. Credentials stay placeholders in the batch and in everything passed between steps.
3. **Mechanism.**
	1. The model (the driver) submits one batch; intermediate outputs stay on the host (A018).
	2. A navigator reads the batch before it runs and each step result while it runs, and can stop it (A047). **(assumption)** the navigator is Sentinel plus at most one cheap model look at the batch text.
	3. A placeholder is swapped for the real value only at the moment a step runs, and every step output is scrubbed before it is handed to the next step or stored (A029).
4. **Why it works.** The round trips and the intermediate text are the cost. Removing the model from the middle removes both; the navigator replaces the oversight that the model's turn-by-turn reading gave.
5. **What it needs.** A batch format; per-step authorisation; per-step scrubbing; a step limit.
6. **Risks and assumptions.** A general script language would be an interpreter and a new attack surface. A step that fails in the middle leaves earlier side effects behind.
7. **The one test.** The same four-call task as four turns and as one batch: compare input tokens, and check that a registered secret echoed in step one does not reach step two, the ledger or the model.

---

## P07. Tool-server admission gate (set C0056: A006, A036, A052)

1. **Problem, for whom.** Each call to the code-graph server starts a child process and may wait for the whole time limit. When the server is slow or broken, every call waits, each failure counts as an error, and the router moves the task to a more expensive tier for a fault that is not the model's.
2. **Concept.** A gate in front of the `mcp` tool decides at the entrance whether a call is let in. When recent calls were slow or failed, the gate closes and further calls get an immediate short answer "code graph unavailable, use file reads". It opens again only after a probe succeeds well below the closing mark.
3. **Mechanism.**
	1. The bridge to the tool server stays as it is (A052).
	2. The gate counts running calls and recent failures and refuses a call at the door when either is over its limit (A006).
	3. The gate closes at a high mark and reopens at a lower one, so a server near the limit does not make it flap (A036).
	4. A refusal is reported to the router as "unavailable", not as an error.
4. **Why it works.** A refused call costs nothing and tells the model to change approach; a timed-out call costs waiting time and a false escalation.
5. **What it needs.** Counters and a limit on concurrent server processes; a distinct result kind for "unavailable".
6. **Risks and assumptions.** **(assumption)** the server is slow or failing often enough to matter; not measured. Marks to be measured.
7. **The one test.** With a server stub that hangs, a task must finish on the cheap tier using file reads, with no tier escalation caused by the stub.

---

## P08. Audited rolling summary (set C0030: A016, A031, A048)

1. **Problem, for whom.** When pruning is not enough, older turns have to be summarised. A wrong summary silently misleads the rest of a long task.
2. **Concept.** Older turns are replaced by one summary with fixed sections that is updated at each compaction. Before the agent continues on it, the harness checks a sample of the summary's statements against the ledger. If too many fail, the agent stops and the person is asked to confirm or correct the summary.
3. **Mechanism.**
	1. A summary with the sections goal, decisions, open items and files touched replaces older turns and is updated in place (A016).
	2. A random sample of its statements, weighted toward decisions and files, is checked against the ledger (A048).
	3. When the sampled error rate is above a mark, to be measured, the agent hands the summary to the person and waits before any action with side effects (A031).
4. **Why it works.** The ledger is an independent record of what happened. A sample gives bounded assurance for a small cost, and the person is asked only when the sample fails.
5. **What it needs.** One model call per summarising compaction; a parser for the fixed sections; a UI prompt.
6. **Risks and assumptions.** **(assumption)** statements in "decisions" can be checked against the ledger without another model call. Updating the summary changes the conversation from that point and loses the provider's cached computation after it.
7. **The one test.** Insert a false "file touched" and a false "decision" into a summary; the audit must flag the file and the person must be asked before the next write.

---

## P09. Advice memory keyed to code state (set L001: A008, A013, A055)

1. **Problem, for whom.** The advisor is the most expensive call in the harness. Agents ask it the same kind of question about the same code again, in the same task and in later tasks.
2. **Concept.** Each piece of advice is stored together with a hash of its inputs. When the same inputs occur again the stored advice is returned without a model call. When code changes, only the advice that depends on the changed code is discarded.
3. **Mechanism.**
	1. The working model calls the advisor as today (A008).
	2. Before the call goes out, the harness computes a hash over the question and the state of the code it concerns, and returns the stored answer if there is one (A013).
	3. Change detection reports which functions changed; stored advice that depends on them is removed, the rest stays (A013, A055).
4. **Why it works.** Advice about code is a function of the question and the code. If neither changed, paying again buys nothing.
5. **What it needs.** A bounded store of advice; a definition of "the code the question concerns"; hashes of that code.
6. **Risks and assumptions.** **(assumption)** the inputs repeat often enough to hit; the advisor's present input is a rendering of recent turns, which rarely repeats byte for byte. Stored advice is model-written text that is reused later.
7. **The one test.** Ask the advisor the same question twice on unchanged files (second answer costs no tokens), then change one cited file (the next call is paid again).

---

## P10. Reserved final answer (set L002: A005, A012, A020)

1. **Problem, for whom.** A worker that reaches its budget ceiling in the middle of its tool loop is stopped without an answer. Everything it spent is lost, and with several parallel workers this happens several times at once.
2. **Concept.** The cost of the last, tool-less answer turn is set aside at the start, as a commitment. The tool loop may only spend what is not committed. When the uncommitted part is used up the worker goes straight to its final answer, which is already paid for.
3. **Mechanism.**
	1. At fork, each parallel worker gets its share, and the parent books all shares as committed at that moment (A005, A012).
	2. Inside each worker the estimated cost of one final turn without tools is reserved (A005, A020). The estimate comes from the size of the current history; the shared prefix is cheap for all workers because it is cached (A012).
	3. The budget check for a tool-loop turn compares spent plus reserved with the ceiling. When it fails, the worker runs the final turn without tools (A020) and the reservation is replaced by the real cost.
4. **Why it works.** The remaining budget shows commitments, not only payments, so the last turn can never be the one that does not fit.
5. **What it needs.** A reserve and release operation in the budget breaker; a cost estimate for the final turn.
6. **Risks and assumptions.** **(assumption)** the final-turn cost can be estimated from the history size well enough; error to be measured. An estimate that is too high ends the loop one useful turn early.
7. **The one test.** Give a worker a ceiling that its tool loop will exceed; it must return a final answer and stay at or under the ceiling, where today it halts with none.

---

## P11. Admission rule for code memories (set R001: A006, A024, A054)

1. **Problem, for whom.** Bounded memory files fill up with facts about unimportant code.
2. **Concept.** A new memory entry about a function is admitted only if the file has room or the function matters more than what is stored. How much a function matters is taken from how many call paths lead to it.
3. **Mechanism.**
	1. The memory file has a hard limit and a usage header (A024).
	2. On a write, the harness asks the call graph how widely the named function is called (A054).
	3. Near the limit, entries about rarely called functions are refused at the door with a short answer; entries about widely called functions are admitted (A006).
4. **Why it works.** **(assumption)** a fact about a widely called function is used more often.
5. **What it needs.** Every memory entry must name a function; a graph call per memory write.
6. **Risks and assumptions.** Memories that are not about code get no benefit. Refusing an entry conflicts with the existing rule that the agent replaces or merges entries.
7. **The one test.** Whether tasks succeed more often with a memory file filled under this rule than under the present rule.

---

## P12. Sampled cache audit of tool-server turns (set R002: A011, A048, A052)

1. **Problem, for whom.** Text arriving from a tool server might shift the prompt so that the provider's cache is missed.
2. **Concept.** The harness draws a random sample of turns that used the tool server and checks for each whether the provider reported cached tokens for the prefix. The sampled miss rate stands for all such turns.
3. **Mechanism.**
	1. Tool-server results and lazily fetched tool lists enter the conversation (A052).
	2. The prefix is fixed and has a fingerprint; the provider reports cached tokens per turn (A011).
	3. A sample of those turns is audited and the miss rate is inferred (A048).
4. **Why it works.** Sampling gives an estimate without checking everything.
5. **What it needs.** The ledger's per-turn cache figures.
6. **Risks and assumptions.** **(assumption)** checking every turn is too expensive; the per-turn figure is already recorded for every turn.
7. **The one test.** Compare the sampled miss rate with the full count.
