# Architecture decisions

How the program is divided into crates, what each may depend on, and how
boundaries change. See also [ARCHITECTURE.md](../../../ARCHITECTURE.md).

## Records

- [0005: Crate boundaries and dependency rules](0005-crate-boundaries.md)

## Open questions

| Question | Also affects |
|----------|--------------|
| Should world generation be its own crate, outside `sim` and its determinism rules? [ADR 0008](../game-design/0008-generated-geography.md) suggests it, since the host stores the generated world. | sim, host |
| Should there be a world viewer tool for tuning generation, and where does it live? | presentation |
