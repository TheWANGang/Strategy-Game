# Architecture decisions

How the program is divided into crates, what each may depend on, and how
boundaries change. See also [ARCHITECTURE.md](../../../ARCHITECTURE.md).

## Records

- [0005: Crate boundaries and dependency rules](0005-crate-boundaries.md)
- [0016: Crate boundaries for networking v2](../netv2/0016-crate-boundaries.md) (in netv2)
- [0012: World generation, terrain representation, and the simulation boundary](0012-worldgen-and-sim-boundary.md)

See also [ADR 0013](../presentation/0013-rendering-generated-worlds.md) (proposed) for
guidance on rendering the experimental `worldgen/` output format.

## Open questions

| Question | Also affects |
|----------|--------------|
| Should world generation be its own crate, outside `sim` and its determinism rules? Proposed in [ADR 0012](0012-worldgen-and-sim-boundary.md). | sim, host |
| Should there be a world viewer tool for tuning generation, and where does it live? Proposed in [ADR 0012](0012-worldgen-and-sim-boundary.md): `worldgen/viewer`, in the browser. | presentation |
