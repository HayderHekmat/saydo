# ADR 0006: Token economy of the agent loop

## Status
Accepted

## Context
Most of what a tool-using agent pays for is input: the same conversation resent on every turn, with tool output as the largest part. ADR 0001 keeps the prompt prefix stable so the provider can cache it. That does nothing about the growing tail.

## Decision
1. **Declare every tool schema on every turn.** Changing the tool list between turns changes the cached prefix. A stable list costs a few hundred tokens once and is then read from cache. The answer turn (items 4 and 5) keeps the list and switches tool calling off.
2. **Clip tool output.** Output longer than `max_tool_output_chars` (6,000) keeps its head and tail with a marker in between. Errors are usually at the end and context at the start.
3. **Prune before summarising.** When the conversation passes `compact_after_chars` (48,000), tool output older than the last `keep_recent_messages` (6) is replaced by a one-line stub. No model call is made. A `ContextCompacted` event records the saving.
4. **Final turn without tool calls.** On the last allowed turn tool calling is switched off (`generation_config.tool_choice: "none"` on the Interactions API, `toolConfig.functionCallingConfig.mode: "NONE"` on generateContent) and the agent is told to answer with what it has. A call that comes back anyway is not run.
5. **Reserved final answer.** A share of the budget (`final_answer_reserve`, 0.15) is held back, in USD and in tokens. When turns are expensive the reserve is one and a half times the largest turn so far, if that is more. When only the reserve is left, the next turn is the answer turn.
6. **Chat memory in stable blocks.** Earlier chat turns are replayed as real conversation turns. The window starts at a multiple of 10 messages, so it moves in steps and the replayed part stays byte-identical, and cacheable, between steps. A replayed message longer than 8,000 characters keeps its first 6,000 and last 2,000 with a marker in between, so a long plan is replayed with both its start and its end.
7. **No boilerplate.** A standalone task gets no lineage header, and skills contribute one summary line until loaded.

## Consequences
- **Positive:** Long tasks stop growing linearly in input tokens, and an agent that runs low on budget still answers. The UI reports the characters kept out of the prompt.
- **Trade-off:** Pruned output is gone from the prompt; an agent that needs it again must rerun the tool. Thresholds are counted in characters, a rough stand-in for tokens.
- **Limits:** The reserve is sized from the turns seen so far, so a turn more than one and a half times larger than any before it can still trip the breaker. Whether the provider serves the answer turn from cache is its decision: the request starts with the same bytes, but the documentation describes `NONE` as behaving like a request without declarations. The answer-turn request shape is covered by an opt-in test against the live API, not by the normal test run.
- **Reported savings:** Only clipped and dropped tool results are counted. Stubbed call arguments are not, because an adapter that replays the raw model turn sends the original arguments again.
- **Not chosen:** A model-written summary of old turns. It costs a call and can drop facts silently; it stays on the roadmap behind an audit step.
