# Run each running session in a host of its own

Status: Accepted

## Context

A session has to outlive every window and every update of the server that
serves it. acp-adapter, which runs the agent, will change often for a while.
A process that holds every session must be replaced whenever acp-adapter
changes, and replacing it ends every running session: Claude Code loses the
turn in progress, and Codex and Pi end when their standard input closes.

## Decision

Each running session runs in a session host of its own: one process, started
apart from the server, that embeds acp-adapter, runs the agent as its child,
records what the agent reports and hands it to every client that connects. A
session that has done nothing for a while is suspended: its host and agent
stop, and the session is loaded again when it is next spoken to.

## Alternatives considered

- One process for every session, as the current keeper is. It is fewer
  processes, but every update of acp-adapter stops every running session.
- Sessions as children of the server. Updating the server would stop them.

## Consequences

- An updated session host is used by sessions started or woken after the
  update; sessions already running keep the binary they started with, so the
  server and the windows must talk to more than one version at once.
- Processes grow with running sessions, not with all sessions; suspension
  keeps idle ones from counting.
- What only the agent's process holds (modes, models, permissions granted for
  the session) has to be restored when a suspended session is loaded again.
