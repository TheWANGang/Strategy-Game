# transport-web

Browser shim between `RtcPeerConnection`, `WebSocket`, and the `transport`
abstraction.

## Responsibilities

- Implement `transport::Transport` for browser peers.
- Map peer sessions onto `RtcPeerConnection`, ICE, DTLS, and the `sg` data
  channel.
- Map signaling onto the browser `WebSocket`.
- Expose local and remote DTLS fingerprints for `Hello`.

## Not responsible for

The abstraction traits (`transport`), the native shim (`transport-native`),
protobuf encoding (`protocol`), or mesh logic (`mesh`).

## Depends on

`transport`.

## Interface

Not implemented yet. The web app will construct this backend and pass it to
`mesh` as a `Transport`.

## Testing

Against a browser (or wasm) harness once the bindings exist. Native `cargo test`
only checks that the crate builds.
