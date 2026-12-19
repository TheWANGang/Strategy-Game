# Networking v2 protocol

This note is the wire-level companion to the netv2 ADRs. It is Proposed with
those records.

Messages are protobuf proto3, schema `sg.v1`. The source of truth is
[proto/sg/v1/protocol.proto](proto/sg/v1/protocol.proto). Encoding rules are in
[ADR 0017](0017-protobuf-encoding.md). Trust rules are in
[0011](0011-zero-trust-messages.md). Phases are in
[0015](0015-session-turns-joiners.md). Primitives are in [crypto.md](crypto.md).
Lobby flow is in [lobby.md](lobby.md).

## Types

| Name | Protobuf | Meaning |
|------|----------|---------|
| `ProtocolVersion` | `Envelope.version` | `1` for this schema |
| `Identity` | `bytes` | 32-byte Ed25519 public key |
| `GameId` | `bytes` | 32-byte hash of the locked roster transcript |
| `Hash` | `bytes` | 32-byte BLAKE3-256 digest |
| `Sig` | `bytes` | 64-byte Ed25519 signature |
| `Turn` | `uint32` | setup uses `0`, first play turn is `1` |
| `Seq` | `uint64` | per author, starts at `0` |

Hash domains, so the same bytes cannot be reused as a different object:

- `sg/v1/entry`
- `sg/v1/seal`
- `sg/v1/game-id`
- `sg/v1/roster`
- `sg/v1/public-state`
- `sg/v1/view`
- `sg/v1/orders`
- `sg/v1/sync`
- `sg/v1/lobby`

A signature is over the domain tag, a zero byte, then the deterministic
protobuf bytes of the unsigned body. Details are in [crypto.md](crypto.md).

## Encoding rules

- Decode protobuf, reject unknown fields, re-encode deterministically, reject if
  the bytes changed.
- No `map` fields.
- Sort `identities`, `signatures` by identity, `boxes` by recipient, and
  `confirm_hashes`.
- Gossip forwards the accepted bytes unchanged.
- Lengths above must match: identity and hash 32 bytes, signature 64 bytes,
  entropy and salt 32 bytes.

## Framing

Each WebRTC data-channel message is exactly one `sg.v1.Envelope`. `net`
delivers those bytes upward. `protocol` decodes them.

Reject before decode if the message is empty or larger than 2 MiB.

## Envelope

Every application message on a data channel is `sg.v1.Envelope`.

If `version` is not supported, the receiver closes that channel and does not
apply the body.

`body` is one of `lobby`, `log_entry`, or `sync`.

## Lobby messages

Lobby traffic builds identity, mesh, and the lock. It is not yet the game log.

- `LobbyHello`: identity, DTLS fingerprint, identity signature over the
  fingerprint, X25519 HPKE public key, identity signature over that HPKE key
- `RosterOffer`: sorted identities, rules hash, map spec hash, proofs hash
- `RosterLock`: game id, sorted identities, rules hash, map spec hash, proofs
  hash, sorted signatures from every seated identity

`game_id` is `Hash(sg/v1/game-id || deterministic RosterLock bytes with signatures cleared)`.

After lock, lobby messages stop. Later roster changes are log entries.

## Log entry

A log entry on the wire is `SignedLogEntry { entry, sig }`.

`LogEntry` carries game id, turn, phase, author, seq, previous author hash,
kind, a `public` oneof, proof bytes, and sorted cipher boxes.

`Phase` is `SETUP`, `PLAN`, `COMMIT`, `RESOLVE`, `SEAL`, `OBSERVE`, `FINISHED`.

| Kind | Phase | Author | Proof |
|------|-------|--------|-------|
| `ENTROPY_COMMIT` | Setup | seated player | no |
| `ENTROPY_REVEAL` | Setup | seated player | no, but must open the commit |
| `START_COMMIT` | Setup | seated player | yes |
| `ORDER_COMMIT` | Commit | seated player | yes |
| `TURN_CONFIRM` | Seal | seated player | no |
| `TURN_SEAL` | Seal | any seated player, same body | no |
| `ROSTER_ADD` | Seal, after a sealed turn | seated player proposing | no, needs seals from current roster later |
| `ROSTER_REPLACE` | Seal | current seat | no |
| `FORFEIT` | any play phase | evidence carrier | no, carries two signed entries |
| `GAME_END` | Finished | any seated player, same body | no |

`public` must match `kind`. A mismatch is reject.

One author may emit at most one entry of a given `(game_id, turn, phase, kind)`
except `FORFEIT`. A second distinct signed entry for that slot is equivocation.

`prev_author_hash` makes each author's entries a chain. Peers do **not** require
a single global arrival order. Two `ORDER_COMMIT` entries for the same turn are
both valid whichever arrives first, because both check against the last
`TURN_SEAL`.

`log_head` for sync is:

```
Hash(sg/v1/seal || last_seal_hash || sorted hashes of verified entries since that seal)
```

Before the first seal, `last_seal_hash` is 32 zero bytes.

Entry hash:

```
Hash(sg/v1/entry || deterministic SignedLogEntry bytes)
```

## Public bodies

- `EntropyCommit.commitment`
- `EntropyReveal.entropy`, `salt`
- `StartCommit.private_commitment`
- `OrderCommit.orders_commitment`
- `TurnConfirm.public_state_hash`, `view_commitment`
- `TurnSeal.public_state_hash`, sorted `confirm_hashes`
- `GameEnd.public_state_hash`, `result_code`

The public seed after setup is the XOR of revealed 32-byte entropies, in roster
order.

## Sync messages

Sync messages travel as `SignedSync { sync, sender, sig }`. They never enter the
game log.

- `Hello`: game id, identity, log head, role `PLAYER` / `RECONNECT` / `SPECTATOR`
- `Head`: game id, roster, rules hash, turn, phase, log head, seal hash
- `Want`: game id, from head, optional entry hashes. Empty hashes means "send
  what I lack after from_head"
- `Entries`: game id, signed log entries
- `Have`: game id, entry hash, log head
- `Mpc`: game id, turn, round, opaque payload

`Mpc.payload` is opaque to `protocol`. `proofs` defines its contents. Every
`Mpc` message is still signed and bound to `game_id` and `turn`.

## Reject reasons

A rejected message is dropped. The receiver does not apply it. Useful local
reasons, for logs and tests:

- unsupported version
- protobuf decode failed
- unknown field present
- non-deterministic encoding
- wrong length for identity, hash, signature, entropy, or salt
- bad signature
- unknown author
- bad sequence or previous author hash
- wrong phase or kind
- `public` does not match `kind`
- proof failed
- entropy opening failed
- oversized payload
- spectator tried to author a log entry

Do not send a detailed reject to the author in version 1. A later debug build
may log the reason locally.

## Verification of a log entry

Reject unless all of these hold:

1. Envelope version is supported, protobuf decodes, unknown fields are absent,
   and re-encoding matches the received bytes.
2. `game_id` matches the local game.
3. `author` is a seated identity. Spectators may not author log entries.
4. `sig` verifies under `author`.
5. `seq` is exactly one more than the last accepted `seq` from `author`, and
   `prev_author_hash` matches that previous entry.
6. `(turn, phase, kind)` is allowed from the local public phase.
7. No other accepted entry occupies the same author slot.
8. `public` matches the kind, and field lengths are exact.
9. For `ENTROPY_REVEAL`, the opening matches that author's `ENTROPY_COMMIT`.
10. For kinds that need a proof, `proof` verifies against public inputs rebuilt
    from the local log, including `proofs_hash`. See [proofs.md](proofs.md).
11. Every cipher-box recipient is a seated identity. A peer decrypts only boxes
    addressed to itself.
12. Applying the entry does not require another player's private witness.

If two valid signatures from one author occupy one slot, store both, emit
`FORFEIT` evidence, and stop accepting further play entries from that author.

A gossiped entry is verified the same way as an entry from its author. The
data-channel peer is only the carrier.

## Gossip

When a seated peer accepts a log entry it did not already have:

1. Persist the entry.
2. Apply public effects.
3. Send `Have` to seated mesh peers.
4. Forward the `SignedLogEntry` to seated mesh peers that have not already
   `Have`'d that hash.

Spectators receive entries by catch-up or by a seated peer forwarding to them.
They do not `TURN_CONFIRM`.

## Phase advance

A peer advances only from its own verified log:

| From | To | Condition |
|------|----|-----------|
| Lobby | Setup | local copy of `RosterLock` with every seated signature |
| Setup | Play turn 1 Plan | every seated `START_COMMIT` verified, public seed known |
| Plan | Commit | local player is ready, or is waiting; Plan has no log barrier |
| Commit | Resolve | every required seated player has a verified `ORDER_COMMIT` |
| Resolve | Seal | local MPC finished and public outputs match other seated outputs |
| Seal | Observe | matching `TURN_CONFIRM` from every required player, then `TURN_SEAL` |
| Observe | next Plan | local view decrypted and witness updated |
| any | Finished | public finish condition holds and `GAME_END` matches it |

`Plan` is local. The table does not wait for a plan message.

## Acknowledgements

- After persist+verify, `Have` is the receipt.
- Local persist of own `ORDER_COMMIT` is the commit ack.
- Matching confirms plus `TURN_SEAL` is the turn ack.

`Have` from every *currently connected* seated peer means table-visible. It does
not mean valid. Validity is the entry checks above.

## Catch-up

Joiner to any seated peer:

1. `Hello`
2. receive `Head`
3. `Want`
4. receive `Entries`, verify from genesis
5. if seated, open remaining mesh links
6. `Have` for the new head

A snapshot in `Head` is a hint. If verification fails, disconnect.

## Size and limits

These are protocol caps for version 1, chosen so a turn stays easy to gossip:

- at most 8 seated players
- at most 16 spectators attached to one seated peer
- one `ORDER_COMMIT` per seated player per turn
- `proof` at most 256 KiB
- one `SignedLogEntry` at most 512 KiB
- `Mpc.payload` at most 1 MiB per message
- one `Envelope` at most 2 MiB

If player count later exceeds 8, revisit mesh size and MPC cost together.

## Example: setup

Alice and Bob have locked the roster.

1. Alice `ENTROPY_COMMIT`, Bob `ENTROPY_COMMIT`.
2. Both reveals arrive and open. Public seed `S = entropy_A XOR entropy_B`.
3. Alice `START_COMMIT` with proof. Bob verifies. Bob does the same.
4. Both enter turn 1 Plan. Starting fleets remain commitments.

## Example: two players, turn 1

Roster: Alice, Bob. Last seal is setup. Both are in Plan.

1. Alice finishes orders locally. No message yet.
2. Alice persists opening, sends `ORDER_COMMIT` seq `n`.
3. Bob verifies proof, persists, replies `Have`.
4. Bob commits. Alice verifies and `Have`s.
5. Both logs now contain both commits. Both enter Resolve.
6. They exchange signed `Mpc` messages for turn 1.
7. Both obtain the same `public_state_hash`.
8. Alice and Bob each send `TURN_CONFIRM`.
9. Both confirms match. Either may publish `TURN_SEAL` with both confirm hashes.
10. Each decrypts only their own view boxes from resolve, then Plan for turn 2.

If Bob's confirm hash differs, neither accepts a seal. The table stops.

## Example: spectator catch-up during Commit

Cara attaches to Alice during turn 4 Commit. Alice already has her own commit
and is waiting on Bob.

1. Cara `Hello { role: SPECTATOR, log_head: 32 zero bytes }`
2. Alice `Head { turn: 4, phase: COMMIT, ... }`
3. Cara `Want { from_head: 32 zero bytes }`
4. Alice `Entries` from genesis through the current commit
5. Cara verifies every entry and proof. She sees that Alice has committed. She
   does not see Alice's orders.
6. Cara `Have`s. She cannot `TURN_CONFIRM`. The table does not wait for her.

## Example: reconnect

Bob drops during Resolve of turn 4, then returns.

1. Bob `Hello { role: RECONNECT, log_head: H }` where `H` is his last seal or
   later head.
2. Alice sends missing entries, including any `ORDER_COMMIT` Bob missed and any
   `TURN_CONFIRM` already present.
3. Bob verifies, reloads his witness from disk, decrypts his view boxes.
4. If turn 4 is not sealed, Bob joins Resolve only after his head matches the
   commit barrier.
5. Bob `Have`s. Play continues.

## Example: reject non-deterministic bytes

Alice sends a `SignedLogEntry`. Bob decodes it, sorts nothing because the
message is already well formed, re-encodes, and gets the same bytes. Bob
accepts.

Mallory sends a `LogEntry` whose `boxes` are out of recipient order. Bob
decodes, re-encodes with boxes sorted, sees different bytes, and rejects.
Mallory cannot keep a second hash for the same logical entry.
