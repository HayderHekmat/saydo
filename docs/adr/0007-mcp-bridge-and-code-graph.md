# ADR 0007: MCP bridge and the code graph

## Status
Accepted

## Context
Agents answer structural questions (who calls this, what depends on that) by reading whole files, which is the most expensive way to find one fact. `codebase-memory-mcp` already indexes a repository into a graph and serves it over the Model Context Protocol. Writing a graph indexer in Valence would duplicate it.

## Decision
1. Add one tool, `mcp`, with the actions `servers`, `tools` and `call`. It speaks JSON-RPC to servers listed in `valence.json` (`mcp_servers`): over stdio to a local program (`command`, `args`), or over Streamable HTTP to an endpoint (`url`, `headers`).
2. Each server needs the Capability Grant `McpServer { name }`. `valence.json` is write-protected from agents, so an agent cannot add a server.
3. Ship a preset named `codegraph` for `codebase-memory-mcp`. The UI shows a switch when the binary is found on the machine. It is off by default.
4. The server runs with the Cell as its working directory. Output passes through the same clipping and secret scrubbing as any tool.
5. A server is not started when its program or one of its arguments is a file inside the Cell. An agent could rewrite such a file and have it run outside the command allow list.
6. In read-only mode (plan mode, advisors) the grant is narrowed to `McpServerQueries`: the agent may list a server's tools and call only those the operator listed in `read_only_tools`. The `codegraph` preset lists the graph's query tools; indexing and deleting are left out.
7. A local server is started once and its session is kept for later calls. A session that breaks or times out is dropped and started again on the next call.
8. An HTTP server's host needs an `HttpDomain` grant, derived from the configured `url`. Header values may hold `{{SECRET:handle}}`, resolved by the vault for tool `http` and that host. Redirects are not followed.
9. The harness, not the agent, indexes the folder: switching the code graph on in the UI runs `index_repository` under a project name derived from the folder path, and the `mcp` tool description tells agents that name. Agents never need the server's project listing, which took over 20 seconds on the development machine.

## Consequences
- **Positive:** One small tool opens every MCP server to the agents, and the code graph replaces whole-file reads for structural questions. Nothing is bundled or downloaded.
- **Trade-off:** The graph is as fresh as the last indexing: the UI switch, the **Index this folder again** button, or an agent's own `index_repository` call. A Cell used only from the command line is indexed by the agent, as the tool description explains.
- **Limits:** Sessions have no idle timeout; they end with the process, with a config save in the UI, or when they break. The HTTP client reads a whole reply before parsing it, so a server that holds its event stream open runs into the request time limit. `tools/list` is read up to 20 pages. The HTTP transport is tested against a server inside the test suite only.
- **Security:** An MCP server is ordinary local code that runs with the user's rights. Only the operator can configure one.
