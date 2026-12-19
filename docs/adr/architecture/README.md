# Architecture decisions

How the program is divided into crates, what each may depend on, and how
boundaries change. See also [ARCHITECTURE.md](../../../ARCHITECTURE.md).

## Records

- [0005: Crate boundaries and dependency rules](0005-crate-boundaries.md)
- [0016: Crate boundaries for networking v2](../netv2/0016-crate-boundaries.md) (in netv2)
- [0023: World generation, terrain representation, and the simulation boundary](0023-worldgen-and-sim-boundary.md)
- [0029: A game programming framework: rules, session, and presentation](0029-game-programming-framework.md)

See also [ADR 0024](../presentation/0024-rendering-generated-worlds.md) (proposed) for
guidance on rendering the experimental `worldgen/` output format.

## Open questions

| Question | Also affects |
|----------|--------------|
| Should world generation be its own crate, outside `sim` and its determinism rules? Proposed in [ADR 0023](0023-worldgen-and-sim-boundary.md). | sim, host |
| Should there be a world viewer tool for tuning generation, and where does it live? Proposed in [ADR 0023](0023-worldgen-and-sim-boundary.md): `worldgen/viewer`, in the browser. | presentation |
