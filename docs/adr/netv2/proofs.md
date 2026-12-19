# Networking v2 zero-knowledge proofs

Proposed with [ADR 0018](0018-zk-proofs.md). This note says what a proof
claims, what stays hidden, and how a peer checks one.

Resolve is not proven here. After every `ORDER_COMMIT` is on the log, turn
resolve runs as MPC, as in [ADR 0013](0013-hidden-state-proofs-mpc.md).

## What a proof is for

A signature says Alice sent this commitment. A proof says:

> I know openings of my current private-state commitment and of this orders
> commitment, and those openings are a legal action under the locked rules.

Bob can check that sentence without seeing Alice's sea zone, cargo, or orders.

The proof is zero-knowledge: a verifier who sees many of Alice's proofs still
learns only the public inputs and the fact that some legal witness exists.

The proof is sound: Alice cannot make a verifier accept an illegal hidden
action, except with negligible probability.

The proof is complete: if Alice's action is legal, her honest client can make a
proof that verifies.

## Where proofs sit in a turn

```
Plan locally with sim.legal_orders
  -> if illegal, do not prove
Commit: build witness, prove ORDERS_LEGAL, publish commitment + proof
Every peer verifies the proof from public inputs
Barrier: every required proof verified
Resolve: MPC, not ZK
Seal / observe
```

Setup uses the same pattern with `START_LEGAL`.

## Two statements

### START_LEGAL

Public inputs:

- `game_id`
- `rules_hash`
- `map_spec_hash`
- `proofs_hash`
- author identity
- `private_commitment` from `START_COMMIT`

Witness:

- starting private slice bytes
- start salt
- any setup values the start rules need, such as chosen home port if that
  choice is private

The guest accepts only if:

1. The start salt and slice open `private_commitment`.
2. `sim` start checks accept that slice for the public map and rules.
3. The slice owner is the author.

Other players learn that Alice has a legal start. They do not learn her hidden
starting positions.

### ORDERS_LEGAL

Public inputs:

- `game_id`
- turn
- `rules_hash`
- `proofs_hash`
- last sealed `public_state_hash`
- author identity
- author's current `private_commitment`
- `orders_commitment` from `ORDER_COMMIT`

Witness:

- current private slice bytes
- private-state salt
- orders slice bytes
- orders salt
- any local observation notes `legal_orders` is allowed to use

The guest accepts only if:

1. Private slice and salt open `private_commitment`.
2. Orders slice and salt open `orders_commitment`.
3. The private slice belongs to the author.
4. `sim.legal_orders(public, private, orders)` is true for the public state
   whose hash is `public_state_hash`.
5. Orders mention only units and stocks the private slice owns, or public
   objects the rules allow that player to command.

The public state itself is **not** a public input in full if it is large.
The guest is given the public state as a witness value and must check that its
hash equals `public_state_hash`. The verifier already knows the public state
from the log and supplies the same bytes. If a malicious prover feeds a
different public state, the hash check fails.

## Guest picture

Version 1 prefers a zkVM guest:

```
guest(public_inputs, witness):
  check hashes and openings
  load public state, check public_state_hash
  run the same start or legal_orders checks as sim
  accept or reject
```

The verifier does not run the guest on the witness. The verifier checks the
proof against the public inputs and `proofs_hash`.

`proofs_hash` is the hash of the guest program and verifying key material. It
is locked in the roster next to `rules_hash`. See the roster fields in
[protocol.md](protocol.md).

BLAKE3 runs inside the guest so an opening matches the on-log commitment. That
is slower than a SNARK-friendly hash, and acceptable while turns are the unit
of time.

## What the circuit or guest must not do

- Read another player's private slice
- Take "trust me, this is legal" as a public input
- Write hidden locations into public outputs
- Depend on wall-clock time, OS randomness, or hash-map iteration order
- Use a different movement or ownership rule from `sim`

Randomness is not needed for `ORDERS_LEGAL`. Hidden dice belong to resolve.

## Example: hidden fleet move

Public map: places `PortA`, `Sea1`, `Sea2`. Route `Sea1-Sea2` has length 1.

Alice's witness:

- fleet `F` owned by Alice, now in `Sea1`, 2 movement left
- salt opening fleet commitment `C_F`
- order: move `F` to `Sea2`
- orders salt opening `C_orders`

Guest checks:

1. `C_F` opens to that fleet slice
2. `C_orders` opens to that order
3. Alice owns `F`
4. `Sea1` and `Sea2` share a route of length 1
5. movement left is at least 1

Bob's verifier sees `C_F`, `C_orders`, the public map, and the proof. Bob does
not see `Sea1` or `Sea2`.

If Alice writes an order that jumps `F` to a non-adjacent place, the guest
rejects and Alice's honest client never publishes a proof. A modified client
that publishes a fake proof fails Bob's verification, and Bob drops the entry.

## Example: illegal order caught locally

Alice tries to spend 5 supplies she does not have. `sim.legal_orders` returns
false. `client` shows the error. No proof is built. No log entry is sent.

## Verification algorithm

For a received `START_COMMIT` or `ORDER_COMMIT`:

1. Decode the entry and check the signature, as usual.
2. Rebuild public inputs from the local verified log and locked hashes.
3. Check `proofs_hash` matches the roster lock.
4. Verify `LogEntry.proof` against those public inputs.
5. If verification fails, drop the entry. Do not gossip it.
6. If verification succeeds, persist and gossip.

A spectator verifies the same way. A spectator still learns only public inputs.

Catch-up re-verifies every historical proof from genesis. A joiner does not
trust that earlier peers already checked them.

## Proof bytes

`LogEntry.proof` holds the zkVM receipt or equivalent proof blob, at most
256 KiB. The blob is opaque to `protocol`. `proofs` encodes and decodes it.

The proof is bound to the public inputs. Copying Alice's proof onto Bob's
`ORDER_COMMIT` fails, because the author and commitments differ.

## Testing

For every fixture:

- plaintext `sim` and the guest agree on legal and illegal cases
- honest proofs verify
- mutated witnesses fail to prove
- proofs with swapped public inputs fail to verify
- proofs from another `proofs_hash` fail to verify

Keep a corpus of illegal orders: wrong owner, overspend, illegal route,
orders for a unit that does not exist, start off the map.

## Performance posture

- Prove on the local machine when the player commits.
- Show "proving" in the UI if it takes more than a moment.
- Verify on every seated peer and spectator. Verification must stay cheap
  compared with proving.
- If a proof exceeds 256 KiB, the entry is rejected. That is a release bug,
  not a player error.

## What proofs do not hide

- that a player committed
- the size of a proof, within the cap
- public map, turn, and commitments
- anything the rules later make public

## Open implementation choice

The zkVM or circuit stack is still open. The statement, witness, and
verification rules above are not. A stack change must keep those statements
and bump `proofs_hash`.
