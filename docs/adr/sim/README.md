# Simulation decisions

How the game's rules are implemented in the `sim` crate: representation of state,
determinism, randomness, and how the implementation is tested. What the rules
*are* belongs in [game-design](../game-design/README.md).

## Records

- [0004: The simulation is deterministic and pure](0004-deterministic-sim.md)
- [0031: Game state is one entity-component table](0031-entity-component-state.md)
- [0036: Parcels are stored as a tree, by difference](0036-parcel-tree.md)
- [0012: Public and private simulation state](../netv2/0012-public-private-state.md) (in netv2)
- [0018: Zero-knowledge proofs of hidden actions](../netv2/0018-zk-proofs.md) (in netv2)

See also [ADR 0023](../architecture/0023-worldgen-and-sim-boundary.md) (proposed) for the
`SimWorld` + immutable `TerrainSummary` inputs and integer-only freehand canal validation.

## Open questions

| Question | Also affects |
|----------|--------------|
| Are rules written as Rust code, as data files (unit stats) loaded by the code, or a mix? The map is data produced at game start ([ADR 0019](../game-design/0019-generated-geography.md)). | game-design (how easily designers can tweak rules) |
| How each player's view of the state is produced, so hidden information can't leak by accident | multiplayer |
| Which seeded random number generator to use, and how the full state is hashed for desync checks | protocol |
| How actions are represented: one command at a time, or a whole turn's orders submitted together | protocol, game-design |
| Exact public and private field lists, once detailed rules exist | game-design, netv2 |
