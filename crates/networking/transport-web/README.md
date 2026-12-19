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

`transport`. On `wasm32` the crate also uses `web-sys` bindings.

## Interface

The web app constructs [`WebTransport`](src/lib.rs) and passes it to `mesh` as
a `Transport`. The method contract matches `transport-native`.

On a host target the crate builds a stub so the workspace can type-check. Stub
methods return `Error::Backend`.

## Testing

Native `cargo test` checks that the stub builds. Browser handshake coverage
belongs in a wasm harness.
