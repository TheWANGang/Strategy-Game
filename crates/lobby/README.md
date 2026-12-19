# lobby

Gets a group of players from "we want to play" to "mesh connected".

The referee and turn protocol above the lobby is proposed in
[ADR 0020](../../docs/adr/netv2/0020-game-referee-and-leadership-voting.md);
it is not implemented yet.

## Responsibilities

- Joining a game room and discovering peers.
- Signaling and forming the WebRTC mesh.
- Handing connected peers and game membership information to `client`.
- Producing the open connections the peer runtime needs.

## Not responsible for

Validating turns, simulating AI actions, or deciding referee authority. The
game-level referee and voting flow runs above the transport lobby.

## Depends on

`protocol`, `mesh`.

## Interface

Not defined yet. The [referee and turn protocol
specification](../../docs/adr/netv2/referee-turn-protocol.md) leaves initial
referee selection, voter membership, and game membership changes open.
Transport-level peer discovery is described in the networking docs.

## Testing

Against the in-memory transport: several simulated peers connect, including
peers that leave or join midway.
