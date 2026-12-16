# ADR 0008: The web UI is local-only

## Status
Accepted

## Context
The UI server can run shell commands on the allow list, write files in the Cell and hold an API key. It has no login. Bound to `127.0.0.1` it is still reachable by any web page the user opens, through DNS rebinding or a cross-site form post.

## Decision
1. Refuse every request whose `Host` header is not a loopback name or address.
2. Refuse every state-changing request whose `Origin` header names a different host than `Host`.
3. Refuse to bind a non-loopback address unless `VALENCE_UI_ALLOW_REMOTE=1` is set. In that mode every request must carry a login token (`VALENCE_UI_TOKEN`, or a random one printed at start) as a bearer token, as the login cookie, or once as `?token=`, and its `Host` must be the bind address or a name in `VALENCE_UI_HOSTS`. Rules 1 and 2 stay in force.
4. Agents cannot write `valence.json`, `.valence/`, `.git` or installed skills, so a prompt-injected agent cannot widen its own permissions.
5. Runs in one Cell overlap. Every ledger handle catches up with the file before it appends, under one process-wide lock, so the chain stays single. A lock per chat keeps the messages of one chat in order, and tidying the memory waits for the runs in its Cell.

## Consequences
- **Positive:** A hostile page cannot drive the harness, and the default start is safe without configuration.
- **Trade-off:** Remote use is one shared token over plain HTTP, with no accounts; a TLS proxy belongs in front of it on a network that is not trusted. Overlapping runs can edit the same file at the same moment: the harness orders the log and the chats, not the agents' work. The ledger lock is per process, so the UI and the command line must not use one Cell at the same time: even a command that only reads the ledger cuts a record it finds half-written.
