# transport

Traits for moving bytes: WebRTC peer connections and the signaling WebSocket.
Knows nothing about the game.

Spec: [docs/net/transport.md](../../../docs/net/transport.md).

## Responsibilities

- The interface for one WebRTC `RTCPeerConnection` and its `sg` data channel.
- The interface for the signaling WebSocket (binary protobuf `Envelope`s).
- STUN server configuration. No TURN.

## Not responsible for

Native or browser implementations (`transport-native`, `transport-web`),
protobuf types (`protocol`), mesh formation and relay (`mesh`), or game
messages.

## Depends on

Nothing in the workspace.

## Interface

Not defined yet. Waiting on the traits the mesh client needs to open ICE,
trickle candidates, and send frames.

## Testing

Trait tests run against both backends and against an in-memory fake.
