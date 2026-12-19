# Networking v2 lobby

Proposed with the netv2 ADRs. Lobby gets a table from "we want to play" to
`RosterLock`. After that, `lobby` is done and `client` owns the session.

See [0009](0009-transport-webrtc-mesh.md), [0015](0015-session-turns-joiners.md),
[crypto.md](crypto.md), and [protocol.md](protocol.md).

## Invite

A game starts from an invite blob a player can paste or show as a QR code. The
blob is not authority. It only tells joiners where to meet.

```
Invite {
  lobby_id: random 16 bytes
  signaling_hint: string
  rules_hash: 32 bytes
  map_spec_hash: 32 bytes
  proofs_hash: 32 bytes
  hostless: true
}
```

Anyone with the invite may try to join until `RosterLock`. The first version
does not include a password. Friends are expected to share the invite privately.

## Sequence

Alice creates a table. Bob and Cara join.

1. Alice creates identity and HPKE keys, opens signaling for `lobby_id`, and
   shares the invite.
2. Bob and Cara do the same and connect to signaling.
3. Each peer sends `LobbyHello` on every data channel as it opens: identity,
   HPKE key, DTLS fingerprint, signatures.
4. Each pair runs WebRTC offer/answer and ICE. Direct path first, TURN if
   needed.
5. When a channel is up, both sides check fingerprint and identity signatures.
6. Alice sends `RosterOffer` with the identities she currently sees, plus
   `rules_hash`, `map_spec_hash`, and `proofs_hash` from the invite.
7. Bob and Cara send their own `RosterOffer`. Offers must agree on rules, map,
   and the identity set. If they disagree, the UI shows the mismatch and does
   not lock.
8. When every peer sees the same seated set and the mesh is complete, each
   seated player signs `RosterLock`.
9. When every signature is present, lobby ends. Setup begins.

Spectators may join lobby as watchers. They send `LobbyHello` with role implied
by not appearing in `RosterOffer.identities`. They do not sign `RosterLock`.

## Agreement rules

- `identities` in offers and the lock are sorted.
- `rules_hash`, `map_spec_hash`, and `proofs_hash` must match the invite.
- A peer that presents two different identity keys in one lobby is dropped.
- A DTLS fingerprint that does not match the signed hello closes that channel.
- Roster size must be between 2 and 8 seated players in version 1.
- Late lobby join is allowed until the first `RosterLock` signature is seen by
  that peer. After lock, new seats wait for a later game-design rule.

## What signaling may see

Signaling sees lobby ids, SDP, and ICE candidates. It does not see orders,
witnesses, or view boxes. Treat signaling as untrusted. Identity checks happen
on the data channel, not because signaling said so.

## Failure

- If a pair cannot connect even with TURN, the mesh is incomplete and the lock
  does not happen. The UI names the missing pair.
- If a player leaves before lock, remaining peers rebuild offers without that
  identity.
- If two players propose different maps, lock waits. There is no vote beyond
  "everyone signs the same lock."

## Example: mismatch

Alice's offer lists Alice, Bob, Cara and map hash `M1`. Bob's offer lists the
same identities and map hash `M2`. No one signs `RosterLock`. The UI shows that
the map specs differ. After they pick one map and refresh the invite hashes,
offers can agree and lock can proceed.
