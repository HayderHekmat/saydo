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
7. A local server is started once and its session is kept for later calls. A session that breaks or times out is dropped and started again on the next call. A request is sent a second time only when the kept session was already gone before the request reached the server (the process had exited, or the HTTP server answered 404 for the session), so a tool never runs twice for one call.
8. An HTTP server's host needs an `HttpDomain` grant, derived from the configured `url`. Header values may hold `{{SECRET:handle}}`, resolved by the vault for tool `http` and that host. Redirects are not followed.
9. The code graph server names the project: it indexes the folder it is started in by itself, under a name it derives from the path. Switching the code graph on in the UI calls `index_repository` for the folder without a name and without a mode (a call with other options is refused while the server's own run is under way), reads the project name from the reply and stores it in `valence.json` as `code_graph_project`. The `mcp` tool description tells agents that name. A name chosen by the harness was tried first and dropped: it made a second copy of the same index. Agents never need the server's project listing, which took over 20 seconds on the development machine.

## Consequences
- **Positive:** One small tool opens every MCP server to the agents, and the code graph replaces whole-file reads for structural questions. Nothing is bundled or downloaded.
- **Trade-off:** The graph is as fresh as the server's last indexing run: when a session starts, or on **Index this folder again**. In a Cell that the UI never indexed, `valence.json` holds no project name: the tool description then tells the agent to call `index_repository` once and read the name from the reply, which a read-only agent cannot do.
- **Limits:** Sessions have no idle timeout; they end with the process, with a config save in the UI, or when they break. The HTTP client reads a whole reply before parsing it, so a server that holds its event stream open runs into the request time limit. `tools/list` is read up to 20 pages. An HTTP reply is read up to 16 MB; a reply line from a local server has no cap. The HTTP transport is tested against a server inside the test suite only.
- **Security:** An MCP server is ordinary local code that runs with the user's rights. Only the operator can configure one.
