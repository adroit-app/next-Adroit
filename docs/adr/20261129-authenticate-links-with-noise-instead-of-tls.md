# Authenticate links with Noise instead of TLS

Status: Accepted

## Context

Adroit trusts a peer by the fingerprint of its key alone, with no
certificates. Its clients include a browser, whose WebSocket runs over the
browser's own TLS and cannot pin a raw public key or present a client key.

## Decision

Every link authenticates both sides in a Noise handshake
(`Noise_XX_25519_ChaChaPoly_SHA256`) run inside whatever transport carries it,
and both sides check each other's static key by fingerprint.

## Alternatives considered

- TLS with raw public keys or self-signed certificates checked by fingerprint,
  as Adroit's gateway did. A browser cannot do it, so the Web client would need
  a second scheme.
- Trusting the transport (SSH, Tailscale) to authenticate. Every client would
  depend on a tool outside Adroit, and a local socket would trust anyone who
  reaches it.

## Consequences

- One handshake and one notion of trust over Unix sockets, TCP and WebSocket.
- Pairing binds its proof to the Noise handshake hash.
- A client in another language needs a Noise implementation of its own.
