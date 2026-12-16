# ADR 0006: Token economy of the agent loop

## Status
Accepted

## Context
Most of what a tool-using agent pays for is input: the same conversation resent on every turn, with tool output as the largest part. ADR 0001 keeps the prompt prefix stable so the provider can cache it. That does nothing about the growing tail.

## Decision
1. **Declare every tool schema on every tool turn.** Changing the tool list between turns changes the cached prefix. A stable list costs a few hundred tokens once and is then read from cache. The one exception is the answer turn (items 4 and 5), which sends no tools.
2. **Clip tool output.** Output longer than `max_tool_output_chars` (6,000) keeps its head and tail with a marker in between. Errors are usually at the end and context at the start.
3. **Prune before summarising.** When the conversation passes `compact_after_chars` (48,000), tool output older than the last `keep_recent_messages` (6) is replaced by a one-line stub. No model call is made. A `ContextCompacted` event records the saving.
4. **Final turn without tools.** On the last allowed turn the tool list is empty and the agent is told to answer with what it has.
5. **Reserved final answer.** A share of the budget (`final_answer_reserve`, 0.15) is held back. When only the reserve is left, the next turn is the tool-less answer turn.
6. **Chat memory in stable blocks.** Earlier chat turns are replayed as real conversation turns. The window starts at a multiple of 10 messages, so it moves in steps and the replayed part stays byte-identical, and cacheable, between steps. A replayed message longer than 8,000 characters keeps its first 6,000 and last 2,000 with a marker in between, so a long plan is replayed with both its start and its end.
7. **No boilerplate.** A standalone task gets no lineage header, and skills contribute one summary line until loaded.

## Consequences
- **Positive:** Long tasks stop growing linearly in input tokens, and an agent that runs low on budget still answers. The UI reports the characters kept out of the prompt.
- **Trade-off:** Pruned output is gone from the prompt; an agent that needs it again must rerun the tool. Thresholds are counted in characters, a rough stand-in for tokens.
- **Limits:** The reserve is a share of the limit, not a measured turn cost, so one turn larger than the reserve can still trip the breaker. It covers the USD limit only, not the token limit. The answer turn drops the tool list, so that one prompt is probably not served from cache: a guaranteed answer was preferred over one cached prompt. Keeping the schemas and switching tool calling off through the provider's tool configuration would avoid this and is on the roadmap.
- **Reported savings:** Only clipped and dropped tool results are counted. Stubbed call arguments are not, because an adapter that replays the raw model turn sends the original arguments again.
- **Not chosen:** A model-written summary of old turns. It costs a call and can drop facts silently; it stays on the roadmap behind an audit step.
