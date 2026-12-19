# mesh

Transport-generic mesh client. Moves opaque application bytes between peers.
Knows nothing about the game.

Spec: [docs/net](../../../docs/net/README.md).

## Responsibilities

- Signaling join, roster, and unicast ICE through the signaling server.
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

`transport`, `protocol`.

## Interface

Not defined yet. The layer above will send and receive opaque bytes addressed
to a peer id.

## Testing

Against in-memory `transport` fakes: join, Hello, gossip, ICE relay, message
relay, and partial-mesh reachability.
