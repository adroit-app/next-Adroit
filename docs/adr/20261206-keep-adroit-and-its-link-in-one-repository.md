# Keep Adroit and its link in one repository

Status: Accepted. Supersedes 20261206-keep-adroit-in-one-repository.md.

## Context

Adroit was to keep in repositories of their own the parts useful without
it: Adroit Link, acp-adapter and adroit-chat. acp-adapter and adroit-chat
are used outside Adroit. Adroit Link is not: Adroit is its only user, and
each change to it is followed by a revision bump here.

## Decision

The server, the session host, the CLI, the app, the UI and Adroit Link live
in this one repository. acp-adapter and adroit-chat, which are used without
Adroit, stay in repositories of their own.

## Alternatives considered

- Keep Adroit Link in a repository of its own, for a program other than
  Adroit to use some day. No such program exists, and every change to the
  link would still be two changes in two repositories.

## Consequences

- A change to the link and to what uses it is one change.
- Changes to acp-adapter and adroit-chat still take a revision bump here.
- The link's wire format is specified here, with the vectors that check it.
