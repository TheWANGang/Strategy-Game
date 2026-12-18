# sim

The implementation of the game rules. Everything else exists to feed commands into `sim`
and show its results.

What the rules are is decided in [game-design](../../docs/adr/game-design/README.md);
how they are implemented is decided in [sim](../../docs/adr/sim/README.md).

## Responsibilities

- The full game state, including hidden information and the random number generator state.
- Checking whether a player's command is legal, and applying it.
- Producing what each player is allowed to see (their view) from the full state.
- Describing what happened when a command is applied, so the presentation can animate it.

## Not responsible for

Networking, encoding for the wire, timing, persistence, or presentation.

## Rules

- Deterministic: the same state and command always give the same result, on every
  platform, including wasm. No floats, no clock, no hashed-collection iteration, no
  threads. Enforced by `#![deny(...)]` in `src/lib.rs` and `clippy.toml`.
- No IO, and no external crates unless added to the `external` allowlist in the root
  `Cargo.toml` (a boundary change).
- Never panics on a command it has accepted as legal.

## Depends on

Nothing.

## Interface

Not defined yet. Waiting on [ADR 0004](../../docs/adr/sim/0004-deterministic-sim.md), the open questions in
[sim](../../docs/adr/sim/README.md), and the rules in
[game-design](../../docs/adr/game-design/README.md).

## Testing

Unit and property tests within the crate. Replaying a recorded game must reproduce
the same state, checked by hash.
