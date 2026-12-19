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

`transport`, plus the native `webrtc` stack and `tokio-tungstenite`.

## Interface

The native app constructs [`NativeTransport`](src/session.rs) and passes it to
`mesh` as a `Transport`.

- `NativeTransport::connect_signaling` opens a binary WebSocket.
- `NativeTransport::open_session` creates one `RTCPeerConnection`.
- `NativeSession::offer` / `answer` run trickle ICE through the caller's
  `HandshakePort` and return an open `sg` channel.
- A text signaling frame is `Error::TextFrame`.
- A data channel whose label is not `sg` is `Error::UnexpectedDataChannel`.

Callers keep the session alive for as long as they use the channel.

## Testing

Loopback offer/answer exchanges a frame. A local WebSocket echo checks binary
signaling.
