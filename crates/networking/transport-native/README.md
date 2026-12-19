# transport-native

Native implementations of the `transport` traits: WebRTC peer connections and
the signaling WebSocket.

## Responsibilities

- Native `RTCPeerConnection`, ICE, DTLS, and the `sg` data channel.
- Native signaling WebSocket.
- Local DTLS certificate fingerprint, for `Hello`.

## Not responsible for

The trait definitions (`transport`), browser bindings (`transport-web`),
protobuf encoding (`protocol`), or mesh logic (`mesh`).

## Depends on

`transport`.

## Interface

Not defined yet. Types in this crate will implement the `transport` traits.

## Testing

Loopback WebRTC and WebSocket against a local signaling stub, once those
pieces exist.
