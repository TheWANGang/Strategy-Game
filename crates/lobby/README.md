# lobby

Gets a group of players from "we want to play" to "mesh connected, roster locked".

## Responsibilities

- Joining a game room and discovering peers.
- Signaling and forming the WebRTC mesh.
- Binding each peer identity to its DTLS fingerprint and HPKE public key.
- Locking the roster, rules hash, and map spec.
- Producing the open connections the peer runtime needs.

## Not responsible for

Anything after the roster locks. The app passes the lobby's result to `client`;
the lobby never depends on `client`.

## Depends on

`protocol`, `mesh`.

## Interface

Not defined yet. Waiting on [ADR 0009](../../docs/adr/netv2/0009-transport-webrtc-mesh.md),
[ADR 0015](../../docs/adr/netv2/0015-session-turns-joiners.md), and
[lobby.md](../../docs/adr/netv2/lobby.md) for mesh formation and roster lock.

## Testing

Against the in-memory transport: several simulated peers lock a roster, including
peers that leave or join midway.
