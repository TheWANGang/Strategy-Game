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

Build and run the Docker image from the workspace root:

```bash
docker build -f apps/signaling/Dockerfile -t signaling .
docker run --rm -p 9000:9000 signaling
```

Pushes to `main` or `dev` that change signaling, its build inputs, or the Helm
chart publish a commit-SHA tag and a branch tag. `main` also updates `latest`.
Successful image builds publish a chart snapshot pinned to that image on the
`deployment` branch; use the Argo CD validation workflow to sync a revision.

The library entry point is [`serve`](src/lib.rs). Tests bind an ephemeral
port and may shorten the peer TTL.

## Testing

Raw WebSocket clients: advertise, list, TTL expiry, dial forwarding, reject
reasons, and protocol close conditions.
