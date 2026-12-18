# Simulation decisions

How the game's rules are implemented in the `sim` crate: representation of state,
determinism, randomness, and how the implementation is tested. What the rules
*are* belongs in [game-design](../game-design/README.md).

## Records

- [0004: The simulation is deterministic and pure](0004-deterministic-sim.md)

## Open questions

| Question | Also affects |
|----------|--------------|
| Are rules written as Rust code, as data files (unit stats, maps) loaded by the code, or a mix? | game-design (how easily designers can tweak rules) |
| How each player's view of the state is produced, so hidden information can't leak by accident | multiplayer |
| Which seeded random number generator to use, and how the full state is hashed for desync checks | protocol |
| How actions are represented: one command at a time, or a whole turn's orders submitted together | protocol, game-design |
