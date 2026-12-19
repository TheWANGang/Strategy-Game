# signaling

In-memory WebSocket signaling server for a small table.

Spec: [docs/net/connect.md](../../docs/net/connect.md).

## Responsibilities

- Accept binary WebSocket connections and require `Advertise` first.
- Keep a live map of `room_id` to currently advertised peers.
- Refresh a peer on later advertisements and drop it after
  `SIGNALING_PEER_TTL_MS` or socket close.
- Reply to `ListPeers` with the live room members.
- Unicast `Dial`, `AcceptDial`, `RejectDial`, `IceCandidate`, `Finish`, and
  `HandshakeError` to a live peer in the same room.

## Not responsible for

Handshake state, SDP storage, mesh relay, gameplay, TLS, or accounts.
`room_id` is a shared secret exchanged out of band.

## Depends on

`protocol`.

## Interface

```bash
cargo run -p signaling -- --bind 127.0.0.1:9000
```

The library entry point is [`serve`](src/lib.rs). Tests bind an ephemeral
port and may shorten the peer TTL.

## Testing

Raw WebSocket clients: advertise, list, TTL expiry, dial forwarding, reject
reasons, and protocol close conditions.
