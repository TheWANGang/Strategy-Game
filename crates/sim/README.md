# sim

The implementation of the game rules. Everything else exists to feed commands into `sim`
and show its results.

What the rules are is decided in [game-design](../../docs/adr/game-design/README.md);
how they are implemented is decided in [sim](../../docs/adr/sim/README.md). The framework
the rules are written against is [ADR 0029](../../docs/adr/architecture/0029-game-programming-framework.md).

## Responsibilities

- Public state, each player's private state, and the random inputs the rules need.
- Checking whether a player's orders are legal.
- Resolving a turn from public state, private states, and committed orders.
- Producing what each player is allowed to see (their view).
- Canonical encodings of public and private slices, for commitments made elsewhere.
- Describing what happened when a turn resolves, so the presentation can animate it.

## Not responsible for

Networking, encoding for the wire, proofs, timing, persistence, or presentation. It
produces canonical bytes and a cheap divergence hash; commitments and proofs hash them
outside the sim.

## Rules

- Deterministic: the same state and command always give the same result, on every
  native platform. No floats, no clock, no hashed-collection iteration, no
  threads. Enforced by `#![deny(...)]` in `src/lib.rs` and `clippy.toml`.
- No IO, and no external crates unless added to the `external` allowlist in the root
  `Cargo.toml` (a boundary change).
- Never panics on a command it has accepted as legal.

## Depends on

Nothing.

## Interface

A mechanic contributes to five sockets: **state**, **commands**, a **resolution phase**,
a **view projection**, and **events**. The region mechanic (`region`) is the first
customer; `orders`, `turn`, `view`, `rng`, and the public-state encoding are the
framework around it. [ADR 0029](../../docs/adr/architecture/0029-game-programming-framework.md)
records why the model is closed and static rather than a dynamic plugin registry.

```rust
// State: public, id-indexed stores plus a turn counter and a seeded generator.
let mut game = GameState::with_seed(parcels, seed);

// Commands: intents whose shape encodes structural limits; legality is state.
let action = game.grow_into(region, parcel).expect("legal move");
let event = game.apply(player, &action)?; // what changed, as an Event

// Orders: one seat's sealed set for one turn, canonically encoded.
let set = OrderSet { player, turn: game.turn(), orders: vec![action] };
game.check_orders(player, &set)?;          // sequential, all-or-nothing
let report = game.resolve_turn(&[set]);    // events + refused sets, turn advances
```

- `GameState` holds the public state: parcel owners, regions, the turn, and the seeded
  `Rng`. `GameState::with_seed` sets the random seed; `new` uses seed 0.
- `Action` is a command. Its shape encodes structural constraints (a grow names a
  neighbour by index), while facts of the state (ownership, control) are checked
  separately by `apply` or `check_orders`.
- `OrderSet` is one seat's sealed orders for a turn. Its `encode` is canonical
  little-endian: player, turn, then each action in planned order.
- `check_orders` checks a set against the state as it would be after the set's earlier
  actions, so a set that passes can never fail halfway at resolve.
- `resolve_turn` sorts sets by `PlayerId` with a stable sort (input order does not
  matter), resolves each set whole against the state the earlier sets produced, and
  increments the turn at the end. Wrong-turn and illegal sets are listed in
  `TurnReport::rejected`, never panicked on.
- `Event` variants are canonical and encodable. They are the only channel to
  presentation, which maps them to art and sound and never invents gameplay facts.
- `PlayerView` is the explicit per-seat projection: turn, the seat's private slice
  placeholder, and the regions it may see. It is built field by field (never by
  cloning `GameState`), has a canonical `encode`, and a stable `hash`, so hidden
  information cannot leak by construction.
- `GameState::encode_public` writes the canonical public encoding (turn, RNG state,
  region ids, parcel ownership; not the static world and not private slices).
  `state_hash` is FNV-1a over those bytes, for desync checks and replay agreement.
  It is not a cryptographic commitment.

## Testing

Unit and property tests within the crate. Replaying a recorded game must reproduce
the same state, checked by hash. Turn resolution must not depend on the order order
sets arrive in, views must encode deterministically, and the RNG must reproduce from
its seed.
