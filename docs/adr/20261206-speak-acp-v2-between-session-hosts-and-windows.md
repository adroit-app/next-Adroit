# Speak ACP v2 between session hosts and windows

Status: Accepted

## Context

A session host serves several windows at once. What that needs — a prompt
answered once it is inserted, a key that recognises a resent prompt, a report
of when work runs and when it is idle — is part of ACP v2, and acp-adapter
offers it under v1 only through extensions of its own. adroit-chat reads v2
natively. The Rust SDK serves v2 only behind an unstable feature that may
change in any minor release.

## Decision

Session hosts, the server and the windows speak ACP v2. The SDK is pinned to
an exact version and is bumped in acp-adapter, adroit-chat and Adroit
together. A session host names the revision of ACP it speaks when a client
subscribes, and a window reads the current revision and the one before it.

## Alternatives considered

- ACP v1 with acp-adapter's extensions. The extensions are acp-adapter's own
  and change too, so versions still have to be named; Adroit would be bound
  to extensions that v2 replaces, and adroit-chat would read the conversation
  through a translation.

## Consequences

- An update that changes the SDK's v2 must be taken by every part at once.
- A session that runs across two such updates is read only as far as the
  window understands it, and the window says so; suspended sessions wake on
  the new binary, which keeps such sessions few.
