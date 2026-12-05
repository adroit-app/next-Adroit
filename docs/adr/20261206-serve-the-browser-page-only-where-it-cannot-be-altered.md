# Serve the browser page only where it cannot be altered

Status: Accepted

## Context

The server can serve the page a browser runs Adroit from. A page served over
plain HTTP on the local network can be altered on the way by anyone on that
network, and an altered page can take the browser's key and act as the user,
however strong Adroit Link is. A browser also refuses WebCrypto to such a
page, so the key cannot be sealed.

## Decision

The server serves the page only on localhost. Other machines reach it over
HTTPS that `tailscale serve` terminates in front of that localhost endpoint.
On the local network's plain HTTP the server serves no page. Adroit Link
itself stays open on the local network, since the apps carry their own code.

## Alternatives considered

- Serve the page over the local network's HTTP. Anyone on the network could
  alter it.
- The server obtaining and renewing a Tailscale certificate itself. It needs
  elevated rights on Linux, and the server would carry TLS and renewal.
- A self-signed certificate. Every browser would have to be told to trust it.

## Consequences

- A browser on another machine needs Tailscale.
- The server has no TLS of its own.
