# transport-web

Browser bindings of the `transport` traits: WebRTC peer connections and the
signaling WebSocket.

## Responsibilities

- Browser `RTCPeerConnection`, ICE, DTLS, and the `sg` data channel.
- Browser signaling WebSocket.
- Local DTLS certificate fingerprint, for `Hello`.

## Not responsible for

The trait definitions (`transport`), native implementations (`transport-native`),
protobuf encoding (`protocol`), or mesh logic (`mesh`).

## Depends on

`transport`.

## Interface

Not defined yet. Types in this crate will implement the `transport` traits.

## Testing

Against a browser (or wasm) harness once the bindings exist. Native `cargo test`
only checks that the crate builds.
