# Simulation decisions

How the game's rules are implemented in the `sim` crate: representation of state,
determinism, randomness, and how the implementation is tested. What the rules
*are* belongs in [game-design](../game-design/README.md).

## Records

- [0004: The simulation is deterministic and pure](0004-deterministic-sim.md)
- [0012: Public and private simulation state](../netv2/0012-public-private-state.md) (in netv2)
- [0018: Zero-knowledge proofs of hidden actions](../netv2/0018-zk-proofs.md) (in netv2)

## Open questions

| Question | Also affects |
|----------|--------------|
| Are rules written as Rust code, as data files (unit stats, maps) loaded by the code, or a mix? | game-design (how easily designers can tweak rules) |
| Which seeded random number generator to use | protocol |
| Exact public and private field lists, once detailed rules exist | game-design, netv2 |
