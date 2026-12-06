# Keep Adroit in one repository

Status: Superseded by 20261206-keep-adroit-and-its-link-in-one-repository.md.

## Context

The current Adroit is split into repositories per part — server, link, client
core, desktop, web, iOS, CLI — pinned to each other by revision. The server
and the windows usually change together, so most changes are followed by a
chain of revision bumps.

## Decision

The server, the session host, the CLI, the app and the UI live in this one
repository. Parts that are useful without Adroit — Adroit Link,
acp-adapter, adroit-chat — stay in repositories of their own.

## Alternatives considered

- Keep the split. Each change to the server and the window would still be
  several changes in several repositories.

## Consequences

- A change across the server and the window is one change.
- Changes to Adroit Link, acp-adapter and adroit-chat still take a revision
  bump here.
