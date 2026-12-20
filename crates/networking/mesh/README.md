# mesh

Transport-generic mesh client. Moves opaque application bytes between peers.
Knows nothing about the game.

Spec: [docs/net](../../../docs/net/README.md).

## Responsibilities

- Signaling advertise, peer list, and unicast dial handshake through the
  signaling server.
- Opening WebRTC `sg` links, including offerer selection and glare.
- `Hello` and DTLS fingerprint checks.
- Neighbor gossip and the local link graph.
- `IceRelay` when signaling is down, and `MsgRelay` when a pair fails ICE.
- Reporting `Direct`, `Relayed`, `Unreachable`, send failure, and join reject
  to the layer above.

## Not responsible for

WebRTC or WebSocket implementations (`transport-native`, `transport-web`),
protobuf schema (`protocol`), or game and lobby messages.

## Depends on

`transport`, `protocol`, and caller-provided [`Signer`](src/auth.rs) and
[`Verifier`](src/auth.rs) implementations.

## Interface

Construct a [`Mesh`](src/mesh.rs) with any [`transport::Transport`] and a
[`Clock`](src/clock.rs):

```rust
let mut mesh = Mesh::join(transport, clock, config, signer, verifier).await?;
loop {
    match mesh.next_event().await? {
        Event::Payload { from, bytes } => { /* deliver upward */ }
        Event::PeerDirect(peer) | Event::PeerRelayed(peer) => { /* reachable */ }
        Event::PeerUnreachable(peer) => { /* no path */ }
        Event::TopologyUpdated(peer) | Event::TopologyStale(peer) => { /* refresh the map */ }
        Event::SignalingClosed => { /* stay in the mesh; ICE uses IceRelay */ }
        Event::Joined { .. } | Event::JoinRejected(_) => {}
    }
    if dest_is_ready {
        mesh.send(dest, payload).await?;
    }
}
mesh.leave().await?;
```

- [`Mesh::join`](src/mesh.rs) opens signaling, advertises, lists peers, and
  returns after the first `PeerList`. Direct links start when the caller drives
  [`Mesh::next_event`].
- [`Mesh::next_event`](src/mesh.rs) is the only driver. It multiplexes
  signaling, handshakes, `sg` I/O, gossip, and timeouts. The mesh does not
  spawn tasks, so the same client runs on native and wasm.
- [`Mesh::send`](src/mesh.rs) accepts a destination in
  [`PeerStatus::Direct`] or [`PeerStatus::Relayed`].
  A relayed route remains usable while a better direct link is negotiated;
  the mesh switches to Direct only after both Hellos verify.
- [`Mesh::status`](src/mesh.rs), [`Mesh::peers`](src/mesh.rs), and
  [`Mesh::local_id`](src/mesh.rs) inspect the local view.
- [`Mesh::topology_edges`](src/mesh.rs) returns the locally known direct-link
  graph, including mutually confirmed fresh edges learned through gossip;
  [`Mesh::topology`](src/mesh.rs) returns signed origin snapshots with
  reachability and freshness; [`Mesh::route_to`](src/mesh.rs) returns a
  shortest currently known route for a destination. These are local snapshots
  and may change as links and gossip change.
- [`Mesh::leave`](src/mesh.rs) closes signaling and every session.
- [`Signer`](src/auth.rs) and [`Verifier`](src/auth.rs) keep private-key
  handling outside the mesh. The signer identity must match `MeshConfig.peer_id`.

Native targets can use [`StdClock`](src/clock.rs). Browser builds supply a
clock that uses the host timer. Tests inject a fake clock. The clock must be
`Clone` so the mesh can keep a timer future alive between polls.

While signaling is open and the remote peer is on the latest peer list,
handshake ICE uses `Dial`. After signaling drops, handshake ICE uses `IceRelay`
if the gossip graph has a path. Application bytes to a non-Direct peer with a
graph path use `MsgRelay`. Direct `AppPayload` envelopes and each `MsgRelay`
hop are Ed25519-signed. Topology snapshots and removals are origin-signed; the
origin signature remains unchanged through forwarding.

On initial join, a peer offers to every peer in its first `PeerList`, regardless
of peer-id ordering. An incoming offer for a known peer replaces its old link,
even during retry backoff; the replacement is Direct only after both Hellos
verify. Ordinary ICE failures continue to use `ICE_RETRY_MS`.

## Testing

Against in-memory `transport` fakes: join, Hello, gossip, ICE relay, message
relay, and partial-mesh reachability.
