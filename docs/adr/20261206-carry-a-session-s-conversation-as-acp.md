# Carry a session's conversation as ACP

Status: Accepted

## Context

The current Adroit defines its own vocabulary for a conversation and keeps a
driver per agent that translates each agent's output into it. Every new agent
and every new kind of output meant changing that vocabulary, the drivers and
every client that reads them. The Agent Client Protocol now covers nearly all
of that vocabulary — messages, thoughts, tool calls and their diffs, plans,
permission requests, elicitation, modes, usage — and acp-adapter speaks it for
Claude Code, Codex, Pi and OpenCode.

## Decision

A session's conversation travels as ACP from the agent to every window,
unchanged. Adroit wraps each message in an envelope of its own for order and
delivery, and defines no vocabulary for the conversation itself. Whatever ACP
lacks is added to acp-adapter as an ACP extension, not to Adroit.

## Alternatives considered

- Keep Adroit's own vocabulary and translate ACP into it. Adroit would carry a
  second copy of the protocol, and every revision of ACP would mean
  translating it again.
- Expose the conversation to windows through MCP. MCP resources only say that
  something changed, so every window would read the whole conversation again
  on each change.

## Consequences

- acp-adapter is where agents differ; Adroit has no driver per agent.
- adroit-chat, which draws ACP, draws Adroit's conversations.
- Adroit's streams other than the conversation (sessions, work, files,
  terminals) stay Adroit's own to define.
