# ADR 0003: Transport: WebRTC in a star around the host

Status: **Superseded by [0009](../netv2/0009-transport-webrtc-mesh.md)**

## Context

- The host is a player's client ([ADR 0002](../multiplayer/0002-authority-voted-host.md)), so
  players must connect to each other, not to a central game server.
- Must work in the browser, which allows only a few transports: WebSockets and
  WebTransport (both client-to-server), and WebRTC (peer to peer).
- Turn-based, so latency and bandwidth matter little; reliability and ordering matter a lot.

## Decision

- Peers connect with **WebRTC data channels**, configured reliable and ordered.
- Connections form a **star**: each player connects to the host only.
- All transport code lives in `net`, behind an interface that carries opaque
  messages. Nothing above `net` knows which transport is in use.
- `net` also provides an in-memory transport for tests.

## Consequences

- WebRTC still needs infrastructure:
  - a **signaling** service so peers can exchange connection details before they
    can talk directly;
  - **STUN**, so peers can discover their public address (free public servers exist);
  - **TURN**, a relay for peers whose networks block direct connections. Without it,
    some players will be unable to connect. It can be self-hosted (for example coturn)
    or rented.
- Browser and native need different WebRTC implementations. A crate that wraps both
  behind one API (for example `matchbox_socket`) should be evaluated before writing our own.
- Because the transport is hidden behind `net`, falling back to a WebSocket relay
  later affects only `net`.

## Alternatives considered

- **WebSocket relay:** every message goes through a small server that forwards it.
  Simpler and always connects, but needs a server that is up for the whole game, and
  messages pass through it (end-to-end encryption would address that).
- **WebTransport:** client-to-server only, so it has the same shape as a relay; less
  mature than WebSockets.
- **Full mesh between players:** no benefit, since only the host has anything to
  say to each player, and more connections to fail.

## Open questions

1. Where do signaling and TURN run, and who maintains them?
2. Use `matchbox` (or similar) or build on lower-level WebRTC crates?
