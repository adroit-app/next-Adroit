# Reach file contents only through tickets for what is shown

Status: Accepted

## Context

Windows show images, video, PDF, HTML and Markdown from any paired machine,
streamed as raw bytes so that size has no limit and video can seek. Much of
what is shown is written by agents. A page that is being shown, given a way
to read any path on any machine, could read the user's keys and secrets.

## Decision

The server issues a ticket for each thing a window opens to show. A ticket
names one file or one directory, cannot be guessed, and ends when the thing
is closed. File contents are reached only through a ticket, never by path,
and nothing outside the ticket's file or directory can be read through it.
Untrusted HTML is shown in a sandboxed frame of another origin.

## Alternatives considered

- Read contents by machine and path. Any page shown could read any file the
  user can.

## Consequences

- Every viewer asks the server for a ticket before it shows anything.
- Agent-written pages cannot reach the window's keys or other files.
