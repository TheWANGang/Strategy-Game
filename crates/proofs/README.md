# proofs

Zero-knowledge proofs and MPC for hidden-state play. This crate is proposed in
[ADR 0016](../../docs/adr/netv2/0016-crate-boundaries.md) and is not in the
workspace yet.

## Responsibilities

- Proving that sealed orders and other private actions are legal.
- Verifying those proofs from public inputs.
- Running turn resolve as malicious-secure MPC.
- Testing proof and MPC programs against plaintext `sim`.

## Not responsible for

Game rules (`sim`), message encoding (`protocol`), or the peer runtime (`client`).

## Depends on

`sim`.

## Interface

Not defined yet. Waiting on [ADR 0013](../../docs/adr/netv2/0013-hidden-state-proofs-mpc.md),
[ADR 0018](../../docs/adr/netv2/0018-zk-proofs.md),
[proofs.md](../../docs/adr/netv2/proofs.md), and
[crypto.md](../../docs/adr/netv2/crypto.md).

## Testing

Plaintext `sim`, the proof program, and the MPC program must agree on the same
inputs. Start with a two-player resolve spike.
