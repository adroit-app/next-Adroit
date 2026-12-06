# Carry every stream on one multiplexed link

Status: Accepted

## Context

Adroit's window reached the work host and the terminal host through separate
sockets, and a remote window through a gateway that relayed each. A client
now follows the work, several sessions, terminals and files at once.

## Decision

A client keeps one link to a server, and every exchange is a named stream on
it with its own flow control.

## Alternatives considered

- A connection per stream. Each would pay the handshake and pairing check
  again, and a browser or a phone would hold many sockets.
- One stream of interleaved messages. A large snapshot or a fast terminal would
  hold up every session behind it.

## Consequences

- The gateway as a separate process goes away; the server's link endpoint is
  what a service manager runs.
- A stream whose reader falls behind holds up only itself.
- A stream message has a size limit, which large transfers must split under.
