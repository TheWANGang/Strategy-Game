# transport

Abstraction the mesh client uses to signal and to open peer links. Knows
nothing about the game, and does not call a WebRTC or WebSocket library.

Spec: [docs/net/transport.md](../../../docs/net/transport.md).

## Responsibilities

- [`Transport`](src/session.rs): connect signaling, open a peer session.
- [`SignalingSocket`](src/signaling.rs): binary messages to the signaling
  server.
- [`PeerSession`](src/session.rs): offerer or answerer handshake through a
  [`HandshakePort`](src/handshake.rs), then an open [`MessageChannel`](src/channel.rs).
- Handshake payloads (`offer` / `answer` / candidate) that `mesh` can put on
  signaling or `IceRelay`.
- STUN-only [`RtcConfig`](src/config.rs).
- DTLS fingerprints for `Hello`.

## Not responsible for

Mapping this API onto the native `webrtc` crate or browser bindings
(`transport-native`, `transport-web`), protobuf types (`protocol`), mesh
join/gossip/relay (`mesh`), or game messages.

## Depends on

Nothing in the workspace.

## Interface

`mesh` is generic over `Transport`. A backend implements `Transport`,
`SignalingSocket`, `PeerSession`, `MessageChannel`, and accepts a
`HandshakePort` from `mesh`.

`PeerSession::offer` and `PeerSession::answer` run the handshake. Callers
never create SDP, trickle ICE, or open a data channel themselves.

On native targets the traits require `Send` futures. On `wasm32` they do not.

## Testing

Config rejects TURN. SDP fingerprint parsing covers the `Hello` form. A
local fake implements the traits.
