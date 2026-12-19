# ADR 0012: Public and private simulation state

Status: **Proposed**

See also [ADR 0004](../sim/0004-deterministic-sim.md),
[ADR 0007](../game-design/0007-design-pillars.md),
[ADR 0013](0013-hidden-state-proofs-mpc.md), and
[protocol.md](protocol.md).

## Context

Proofs need a witness. If `sim` only knows one full state, either every peer
holds hidden information or some peer must be trusted with it. Networking v2
needs the rules to say which facts are public, which are private, and when a
private fact becomes visible.

`sim` stays pure and deterministic. Commitments and proofs live outside `sim`.

Detailed rules do not exist yet. This record fixes the partition and the API
shape. Exact field lists wait on game design.

## Decision

Partition game state:

- **Public:** roster, rules hash, map graph, turn, phase, commitments, facts the
  rules have revealed, and turn seals.
- **Private, per player:** owned hidden units and cargo, unrevealed stocks,
  pending orders, observation notes, and commitment openings.

`sim` grows a split API, still with no IO, clock, floats, or unordered
iteration:

- deterministic encodings of public and private slices, later eligible to become
  protobuf messages
- `legal_orders(public, private, orders)`
- `resolve_turn(...)` as a deterministic function of public state, private
  states, committed orders, and randomness
- `view(player, ...)` for what that player may see
- reveal rules for spotting and other observations

`sim` produces the bytes that other crates commit to. It does not hash, sign, or
prove.

Randomness still comes from seeds stored as data. Public setup entropy becomes a
public seed. Hidden rolls are produced inside resolve and revealed only to
entitled views. See [ADR 0013](0013-hidden-state-proofs-mpc.md).

Each peer keeps:

- the verified public log
- its own private witness, if it holds a seat
- the latest locally applied public state
- for a seated player, the latest decrypted view

### Example partition

Until detailed rules land, treat these as the default split. A later game-design
record may move a field, but it must say so.

Public, once the map is chosen:

- places, routes, capacities
- turn number and phase
- commitments to each fleet, convoy, and sealed order set
- a fleet that has been spotted by everyone the rules name as public observers

Private to Alice:

- coordinates or sea zone of Alice's unspotted fleet
- cargo on that fleet
- Alice's unsubmitted or sealed orders
- salt that opens Alice's fleet commitment
- "Alice spotted Bob's convoy on turn 4", if only Alice spotted it

Visible to Bob only after a legal observation:

- that convoy's presence on a named route, delivered in Bob's view box

Bob's client never reads Alice's private slice to draw the map.

### Canonical slice bytes

`sim` encodes a private fleet as a deterministic byte string, for example
identity, owner, location, cargo, and stance, with integers and sorted lists.
`proofs` hashes those bytes with the opening salt, using the domains in
[crypto.md](crypto.md). Two peers that held the same slice would get the same
bytes. Only the owner holds the slice.

Public state hash after a seal is BLAKE3 of domain `sg/v1/public-state` and the
deterministic public-state bytes. Every honest peer that applied the same
verified log must get the same public-state hash. That hash is what
`TURN_CONFIRM` carries.

## Consequences

- Hidden information cannot leak through a "full state" API, because seated
  peers do not share that API at runtime.
- Rule authors must say, for every new fact, whether it is public, private, or
  revealed by observation.
- Proof and MPC programs must be tested against plaintext `sim`.
- Desync checks compare public state and commitments. They do not compare one
  global full-state hash across peers.

## Alternatives considered

- **Keep one full state type and hide fields by convention:** easy to leak, and
  useless as a proof witness boundary.
- **Put hashing inside `sim`:** would force crypto dependencies into the rules
  crate.
- **Let each client invent its own view format:** breaks verification and
  catch-up.
