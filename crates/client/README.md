# client

The peer runtime for a game.

The responsibilities below describe the proposed leader/follower contract in
[ADR 0019](../../docs/adr/netv2/0019-leadership-election-and-recovery.md);
they are not implemented yet.

## Responsibilities

- Holding this seat's private witness.
- Participating in a fixed-roster election; persisting terms and votes.
- As leader, holding the canonical full state and validating accepted commands.
- Replicating encrypted log records and snapshots, and committing updates only
  after a fixed-roster majority acknowledges durable storage.
- As a follower, validating election/commit certificates and applying only
  committed public results and this seat's private view to its local view.
- Keeping the encrypted backup data it acknowledges and a recovery key share;
  a successor reconstructs full state only after a quorum-certified election.
- Catching up from certified committed history after reconnect.
- Decrypting this seat's view ciphertexts.
- Exposing the local view and events in a form the presentation can draw from.

## Not responsible for

Rendering or input handling (apps), proving engines (`proofs`), or moving bytes
(`net`).

## Depends on

`sim`, `protocol`, `mesh`, `proofs`.

## Interface

Not defined yet. The proposed authority contract is in
[ADR 0019](../../docs/adr/netv2/0019-leadership-election-and-recovery.md).
Persistence, turns, proof verification, and the final API contract still need
to be reconciled with the networking-v2 proposals referenced by the decision
index; those documents are not present in this checkout.

## Testing

Against the in-memory transport and scripted peers, including dropped
connections, failed proofs, and catch-up from genesis.
