# Carry each kind of data the way it is cheapest

Status: Accepted

## Context

A window shows a session's conversation, the list of sessions, the state of
the work (the tree, the details pane, settings, GitHub), files, file contents
and terminals. These differ in size, in how often they change and in how many
windows watch them. One mechanism for all of them would be wasteful for most.

## Decision

Each kind of data travels on an Adroit Link stream shaped for it: the
conversation as enveloped ACP, the session list as a snapshot then one change
at a time, the work as snapshots and patches of only what the window says it
is looking at, file contents as raw bytes in chunks, and terminals as felis's
own protocol. MCP is used only for the tools Adroit gives agents.

## Alternatives considered

- MCP for windows as well as agents. Resources only say that something
  changed, so windows would read everything again, and MCP cannot say what a
  window is looking at or send a difference.
- One request and response stream for everything. Large contents and
  terminal output would wait behind small requests, and nothing could be
  pushed.

## Consequences

- Adroit defines the work, file and blob streams itself, and keeps them small.
- Agents see Adroit only through the MCP tools it gives them.
