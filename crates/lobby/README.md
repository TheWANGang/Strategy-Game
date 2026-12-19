# lobby

Gets a group of players from "we want to play" to "mesh connected, roster locked".

The authenticated roster handoff described below is proposed in
[ADR 0019](../../docs/adr/netv2/0019-leadership-election-and-recovery.md); it
is not implemented yet.

## Responsibilities

- Joining a game room and discovering peers.
- Signaling and forming the WebRTC mesh.
- Binding each peer identity to its DTLS fingerprint and HPKE public key.
- Locking the roster, rules hash, and map spec. The locked roster is the fixed
  voter set for the game; the lobby passes its authenticated digest to `client`.
- Producing the open connections the peer runtime needs.

## Not responsible for

Anything after the roster locks. The app passes the lobby's result to `client`;
the lobby never depends on `client`.

## Depends on

`protocol`, `mesh`.

## Interface

Not defined yet. The leadership contract is in
[ADR 0019](../../docs/adr/netv2/0019-leadership-election-and-recovery.md).
Mesh formation and roster-lock details still need to be reconciled with the
networking-v2 proposals referenced by the decision index; those documents are
not present in this checkout.

## Testing

Against the in-memory transport: several simulated peers lock a roster, including
peers that leave or join midway.
