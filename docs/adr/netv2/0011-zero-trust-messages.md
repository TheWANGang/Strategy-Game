# ADR 0011: Zero-trust proof-carrying messages

Status: **Proposed**

See also [ADR 0009](0009-transport-webrtc-mesh.md),
[ADR 0010](0010-authority-verified-log.md),
[ADR 0015](0015-session-turns-joiners.md),
[ADR 0017](0017-protobuf-encoding.md), and
[protocol.md](protocol.md).

## Context

Mesh peers forward each other's traffic. Signaling, TURN, spectators, and other
players can all see public bytes. A correct game cannot trust the hop that
delivered a message, or a peer's claim that a move is legal.

Hashes, signatures, and public proof inputs also need one canonical byte
representation. Arrival order on a mesh is not a game order.

## Decision

The protobuf schema lives in
[proto/sg/v1/protocol.proto](proto/sg/v1/protocol.proto). Field lists,
verification steps, caps, and traces live in [protocol.md](protocol.md).
Encoding is [ADR 0017](0017-protobuf-encoding.md). This record fixes the rules
those bytes must obey.

### Two message classes

- **Log entries** change game state: setup, commits, resolve confirms and seals,
  reveals, roster changes, and game end.
- **Sync messages** move bytes and report progress: `Hello`, `Head`, `Want`,
  `Have`, `Entries`, and MPC traffic. They never become authority.

Lobby messages exist only until `RosterLock`. After that, roster changes are log
entries.

### Ordering

Each author has its own sequence and hash chain. Peers do not require one global
arrival order.

Two `OrderCommit` entries for the same turn are both valid whichever arrives
first. Both check against the last `TurnSeal`. Phase completion is a set
condition: every required entry is present and verified.

`TurnSeal` names the sorted hashes of the matching `TurnConfirm` entries, so
every peer seals the same set.

### Canonical bytes

Wire messages are deterministic protobuf, as in [ADR 0017](0017-protobuf-encoding.md).
Signatures and hashes use the domain tags in [protocol.md](protocol.md).
Receivers reject unknown fields and any encoding that does not match a
deterministic re-encode.

### Checks

Every received message is untrusted until all applicable checks in
[protocol.md](protocol.md) pass. In short:

- envelope version is supported, protobuf decodes, and bytes are deterministic
- data-channel peer identity matches a known key, for lobby bind
- log-entry signature matches the author
- author sequence and previous author hash match
- author, phase, and kind are allowed now
- public inputs match current public commitments
- the zero-knowledge proof verifies, when a proof is required
- private ciphertexts, if any, are addressed to seated recipients

Replays of the same `(game_id, author, seq)` are ignored if the bytes match, and
treated as equivocation if the bytes differ.

If one author signs two different entries for the same slot, that is
equivocation. Honest peers keep both signatures as evidence and apply the
forfeit rule.

Private payloads use HPKE to recipient keys. Primitive choices, domains, and
associated data are in [crypto.md](crypto.md). Mesh peers, spectators,
signaling, and TURN see commitments, proofs, and public facts only.

Peers never accept a state dump as proof that a move was legal.

### Example: gossip through a third peer

Alice, Bob, and Cara are seated. The Alice-Cara channel is down. Bob still has
both links.

1. Alice emits `OrderCommit`.
2. Bob verifies it and forwards the same signed bytes to Cara.
3. Cara verifies Alice's signature and proof. Cara does not treat Bob as the
   author.
4. Cara sends `Have` for Alice's entry hash.
5. If Bob flipped a bit, Cara's signature check fails and Cara drops the bytes.

## Consequences

- `protocol` owns log entries, sync messages, encoding, and versioning.
- Gossip can use untrusted forwarders.
- Verification cost sits on every seated peer, which is acceptable for turns.
- A later schema or encoding change is a protocol version break.
- Implementers can build `protocol` from [protocol.md](protocol.md) without
  inventing extra host messages.

## Alternatives considered

- **Trust the data-channel peer:** cheaper, but a forwarder or spectator path
  could rewrite or replay entries.
- **Encrypt only at the transport:** DTLS protects one hop. It does not protect
  a gossiped entry after that hop, and it does not prove legality.
- **Self-describing text on the wire:** easier to inspect, harder to hash
  canonically.
- **postcard:** fine inside one Rust build, weaker as a numbered long-lived
  schema. Protobuf is the wire format; see [ADR 0017](0017-protobuf-encoding.md).
- **One global hash chain in arrival order:** simple on a star, unstable on a
  mesh where commits arrive in different orders.
