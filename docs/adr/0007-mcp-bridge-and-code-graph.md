# ADR 0007: MCP bridge and the code graph

## Status
Accepted

## Context
Agents answer structural questions (who calls this, what depends on that) by reading whole files, which is the most expensive way to find one fact. `codebase-memory-mcp` already indexes a repository into a graph and serves it over the Model Context Protocol. Writing a graph indexer in Valence would duplicate it.

## Decision
1. Add one tool, `mcp`, with the actions `servers`, `tools` and `call`. It speaks JSON-RPC over stdio to servers listed in `valence.json` (`mcp_servers`: name, command, args).
2. Each server needs the Capability Grant `McpServer { name }`. `valence.json` is write-protected from agents, so an agent cannot add a server.
3. Ship a preset named `codegraph` for `codebase-memory-mcp`. The UI shows a switch when the binary is found on the machine. It is off by default.
4. The server runs with the Cell as its working directory. Output passes through the same clipping and secret scrubbing as any tool.
5. A server is not started when its program or one of its arguments is a file inside the Cell. An agent could rewrite such a file and have it run outside the command allow list.
6. In read-only mode (plan mode, advisors) the grant is narrowed to `McpServerQueries`: the agent may list a server's tools and call only those the operator listed in `read_only_tools`. The `codegraph` preset lists the graph's query tools; indexing and deleting are left out.

## Consequences
- **Positive:** One small tool opens every MCP server to the agents, and the code graph replaces whole-file reads for structural questions. Nothing is bundled or downloaded.
- **Trade-off:** The graph is as fresh as the external indexer keeps it. A Cell must be indexed once (the `index_repository` tool) before queries return anything, and a read-only agent cannot do that itself.
- **Limits:** A server process is started per call, `tools/list` is not paged, and only stdio transport is supported. These are acceptable for local, occasional queries and are on the roadmap.
- **Security:** An MCP server is ordinary local code that runs with the user's rights. Only the operator can configure one.
