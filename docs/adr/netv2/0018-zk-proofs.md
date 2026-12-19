# ADR 0018: Zero-knowledge proofs of hidden actions

Status: **Proposed**

See also [ADR 0012](0012-public-private-state.md),
[ADR 0013](0013-hidden-state-proofs-mpc.md),
[proofs.md](proofs.md), and [crypto.md](crypto.md).

## Context

Hidden fleets, cargo, and simultaneous orders cannot be checked by opening the
mover's state. A signature only proves who sent a commitment. The table still
needs a proof that the committed action is legal.

Turn resolve is a different problem: it needs every player's secrets, so it
stays MPC. Proofs cover the private actions a single player can justify alone.

## Decision

- Use **non-interactive zero-knowledge proofs**. The prover is the seated
  player. Every other peer is a verifier.
- Prove two statements in version 1:
  - `START_LEGAL`: the starting private state is legal for the locked map and
    rules, and opens the published start commitment.
  - `ORDERS_LEGAL`: the sealed orders are legal for the last sealed public
    state and the author's current private-state commitment, and open the
    published orders commitment.
- The statement is the same predicate as `sim`: start checks, or
  `legal_orders`. The proof must not invent a second rule set.
- Public inputs are only public log values. The witness is the private opening.
- Verification uses the public inputs rebuilt from the local verified log. A
  prover cannot choose friendlier public inputs.
- The proving program is identified by `proofs_hash`, locked with the roster.
  A proof from another program is rejected.
- Prefer a **zkVM guest** that runs the same checks as `sim`, with BLAKE3
  inside the guest so commitments match [crypto.md](crypto.md). Native proving
  may take seconds. That is acceptable for turns.
- If prove time or proof size later misses the caps in [protocol.md](protocol.md),
  a later record may switch in-circuit commitments to a SNARK-friendly hash.
  Version 1 keeps one hash: BLAKE3.
- Resolve, spotting, and combat stay in MPC. A ZK proof does not replace them.

The shape of statements, witnesses, guest checks, and verification is in
[proofs.md](proofs.md).

## Consequences

- Illegal hidden orders fail at commit time, before resolve.
- Rule changes change `proofs_hash`. Players on different proving programs
  cannot share a game.
- `proofs` must keep guest code aligned with `sim` and test both on the same
  fixtures.
- Proof bytes live in `LogEntry.proof` and count toward the 256 KiB cap.
- Circuit-unfriendly rules, such as huge unspotted maps with tiny salts, remain
  a game-design constraint.

## Alternatives considered

- **Open the private state to verifiers:** simple, and leaks hidden information.
- **Hand-written circuits first:** can be smaller, but will drift from `sim`
  while rules are still moving.
- **Trusted setup SNARKs:** smaller proofs, but someone must run and keep a
  ceremony.
- **Optimistic play without proofs:** cheaper, and a modified client can lie
  until a later challenge.
