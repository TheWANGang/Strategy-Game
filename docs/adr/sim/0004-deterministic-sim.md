# ADR 0004: The simulation is deterministic and pure

Status: **Proposed**

## Context

The host decides what happens, but other parts must agree with it exactly:
clients checking that their view matches (state hashes), replays, save games, tests,
and any future handover of the host role. All of these break if the same commands
can produce different results.

## Decision

`sim`:

- Is a pure function of its inputs: state and command in, new state and events out.
- Uses no floating point, no clock, no threads, no IO, and no iteration over hashed
  collections (use `BTreeMap`, `BTreeSet`, or vectors indexed by ID).
- Takes randomness only from a seeded generator stored in the game state.
- Uses third-party crates only from an explicit allowlist.

These rules are enforced where tooling allows: `#![deny(...)]` in
`crates/sim/src/lib.rs`, `crates/sim/clippy.toml`, and the `external` allowlist
checked by `scripts/check-architecture.sh`.

## Consequences

- Any game can be reproduced from its starting state and command list.
- Rules that would naturally use fractions need fixed-point or integer arithmetic.
- Developers working on rules can test them in isolation, without networking.

## Alternatives considered

- **Allow floats and accept small differences:** breaks state hashes and replays
  across platforms, which defeats desync detection.
