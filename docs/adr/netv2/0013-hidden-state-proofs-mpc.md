# ADR 0013: Hidden state: commitments, proofs, and MPC resolve

Status: **Proposed**

See also [ADR 0007](../game-design/0007-design-pillars.md),
[ADR 0010](0010-authority-verified-log.md),
[ADR 0012](0012-public-private-state.md),
[ADR 0015](0015-session-turns-joiners.md),
[ADR 0018](0018-zk-proofs.md),
[proofs.md](proofs.md), and
[protocol.md](protocol.md).

## Context

Pillar 6 hides fleets and convoys until they are spotted. Pillar 7 has every
player submit orders at once, then resolves the turn together.

A peer must verify another player's action without receiving that player's
private state. After all orders are sealed, the turn must resolve without any
peer learning every secret.

A single prover cannot resolve the turn: that prover would need every player's
secrets.

## Decision

### Commitments

Hidden objects and sealed orders appear on the public log as commitments.
Openings stay in the owning player's private witness.

A commitment is BLAKE3 of domain, canonical slice bytes, and a 32-byte salt, as
in [crypto.md](crypto.md). The salt is long enough that a peer cannot
brute-force a sea zone from the public map alone in normal play. If a later map
is tiny enough to brute-force, that is a game-design problem, not a reason to
publish locations.

### Start proof

`START_COMMIT` uses statement `START_LEGAL` in [ADR 0018](0018-zk-proofs.md)
and [proofs.md](proofs.md). Other players learn the commitment, not the
starting sea zones.

### Setup entropy

Each seated player commit-reveals entropy. After every reveal is on the log, the
public seed is the XOR of those values, in roster order. Hidden combat or other
secret rolls are generated later inside resolve, then revealed only to entitled
views.

If a player commits entropy and never reveals, setup does not finish. The
missing-player rule is still open.

### Order legality

When a player is ready, they publish `OrderCommit`: a commitment to orders, plus
a zero-knowledge proof that those orders are legal for the current public state
and that player's committed private state.

This is statement `ORDERS_LEGAL`. Public inputs, witness, guest checks, and
verification are in [proofs.md](proofs.md).

Order contents stay private. The fact that this player committed is public.

The safer default is one commit per player per turn. After it is on the log, it
stands.

Example: Alice's fleet commitment is `C_fleet`. Her orders commitment is
`C_orders`. Bob verifies a proof that some opening of `C_fleet` plus some
opening of `C_orders` is a legal move on the public map. Bob still cannot name
the fleet's sea zone.

### Resolve

When every required `OrderCommit` is on the verified log, seated players run
**malicious-secure MPC** of `resolve_turn` over secret-shared orders and private
state.

MPC inputs, held as shares:

- public state, which may be opened
- each player's private state and orders
- entropy for hidden rolls

MPC outputs:

- new public state and commitments
- per-player encrypted view updates
- entitled random outcomes

MPC messages are signed `Mpc` sync traffic, not log entries. See
[protocol.md](protocol.md).

Each seated player secret-shares its private state and orders with the other
seated players. Public state may be opened. A player that sends inconsistent
shares is caught by the malicious-secure checks and does not get a seal.

Resolve writes view boxes only after the public output is fixed. A player
decrypts its own box and updates the witness: new openings, new salts, new
observation notes.

Each player checks that its MPC public output matches the others. Matching
public outputs are the candidate result. Acknowledgement of that result is
defined in [ADR 0015](0015-session-turns-joiners.md).

Example: Alice and Bob both committed. Resolve moves fleets, tests spotting, and
fights if routes meet. Alice receives a view box that includes Bob's convoy only
if Alice spotted it. The public output includes new fleet commitments and any
facts the rules make public, such as a port changing owner.

### Implementation posture

- Keep one rules source in `sim`. Test that plaintext `sim`, the proof program,
  and the MPC program agree.
- Native proving may take seconds. That is acceptable for turns.
- Start with a two-player authenticated-garbling spike, then generalize to N
  players. Research MPC crates are candidates, not production dependencies until
  reviewed.
- Proofs and MPC live in a `proofs` crate that may depend on `sim`. `sim` still
  takes no external crates.

## Consequences

- Modified clients cannot read hidden state from the log, and cannot get an
  illegal hidden order accepted if the proof system is sound.
- Simultaneous turns stay simultaneous and private.
- Rule design is constrained: new hidden interactions need a proof or an MPC
  step, not a quiet reveal to a referee.
- MPC is the highest implementation risk in networking v2.
- Observation reveals must be explicit outputs of resolve, encrypted to the
  players the rules entitle.

## Alternatives considered

- **Reveal all orders to every client at resolve:** simple, but every modified
  client then sees hidden plans and can reconstruct hidden state.
- **One peer resolves and publishes views:** recreates the host.
- **Optimistic accept, then challenge:** cheaper, but a cheat can stand until
  someone challenges, and a challenge risks leaking the witness.
- **Trusted hardware:** moves trust to a vendor, and is a poor fit for a
  friend-to-friend native game.
