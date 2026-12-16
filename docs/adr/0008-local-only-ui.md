# ADR 0008: The web UI is local-only

## Status
Accepted

## Context
The UI server can run shell commands on the allow list, write files in the Cell and hold an API key. It has no login. Bound to `127.0.0.1` it is still reachable by any web page the user opens, through DNS rebinding or a cross-site form post.

## Decision
1. Refuse every request whose `Host` header is not a loopback name or address.
2. Refuse every state-changing request whose `Origin` header names a different host than `Host`.
3. Refuse to bind a non-loopback address unless `VALENCE_UI_ALLOW_REMOTE=1` is set.
4. Agents cannot write `valence.json`, `.valence/`, `.git` or installed skills, so a prompt-injected agent cannot widen its own permissions.
5. One run lock serialises everything that appends to the ledger or the chat files.

## Consequences
- **Positive:** A hostile page cannot drive the harness, and the default start is safe without configuration.
- **Trade-off:** Remote use needs an explicit opt-in. With `VALENCE_UI_ALLOW_REMOTE=1` the `Host` check is off, so the DNS-rebinding defence is off as well and only the same-origin check remains. Put a reverse proxy with authentication and a fixed host name in front of it. One global lock means one task at a time per server.
