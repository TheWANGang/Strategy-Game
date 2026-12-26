# ADR 0048: WebSocket transport: a crate of its own

Status: Proposed

## Context

Peers need a server to swap offers, answers and candidates before a WebRTC connection
exists. In version 2 that was a WebSocket, written inside each WebRTC backend crate.

A WebSocket has little in common with a peer connection: one ordered stream to a server,
with no offer, candidates or channels.

## Decision

- **A crate of its own, `transport-ws`,** for a WebSocket connection to a server. The
  WebRTC crate is called `transport-rtc`.
- **Client only.** It makes connections and does not accept them. A browser cannot, and
  the signaling server can use a WebSocket library directly.
- **The same style as `transport-rtc`** ([ADR 0047](0047-transport-crate.md)): connecting
  is async, events arrive on a handler trait, `send` never waits, and the target chooses
  the backend.
- **The two crates do not depend on each other.** Neither knows what its bytes mean.

The exact rules are in the [crate's README](../../../crates/networking/transport-ws/README.md).

## Consequences

- Signaling can be built and tested without WebRTC.
- `MaybeSend`, `MaybeSync` and a few error cases exist in both crates. If more turns out
  to be the same, it can move to a shared crate.
- Encryption uses `ring`, as `webrtc` does, so there is one cryptography library to build.
  `rustls` marks it deprecated, only because it has no post-quantum algorithms.

## Alternatives considered

- **WebSockets inside `transport-rtc`.** Every user of one would build the other.
- **One set of traits for both.** Setup, channels and reliability differ, so the shared
  part would be little more than `send` and `on_message`.
