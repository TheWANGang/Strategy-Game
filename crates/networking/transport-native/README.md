# transport-native

Native shim between the `webrtc` crate, a native WebSocket client, and the
`transport` abstraction.

## Responsibilities

- Implement [`transport::Transport`](../transport/src/session.rs) for native
  peers.
- Map peer sessions onto native `RTCPeerConnection`, ICE, DTLS, and the `sg`
  data channel.
- Map signaling onto a native WebSocket.
- Expose local and remote DTLS fingerprints for `Hello`.

## Not responsible for

The abstraction traits (`transport`), browser bindings (`transport-web`),
protobuf encoding (`protocol`), or mesh logic (`mesh`).

## Depends on

`transport`. The `webrtc` crate and a WebSocket client will be added when the
shim is implemented.

## Interface

Not implemented yet. The native app will construct this backend and pass it
to `mesh` as a `Transport`.

## Testing

Loopback sessions and signaling against a local stub, once the shim exists.
