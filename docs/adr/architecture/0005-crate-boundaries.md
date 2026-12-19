# ADR 0005: Crate boundaries and dependency rules

Status: **Proposed**

Networking v2 amends the role crates in [ADR 0016](../netv2/0016-crate-boundaries.md).

## Context

Several developers will work concurrently. They need to know which part of the
code they own, what they can rely on from other parts, and that a change elsewhere
won't silently break them.

## Decision

- The program is split into crates by responsibility: `sim`, `net`, `protocol`,
  `lobby`, `host`, `client`, and the apps `web` and `native`. See `ARCHITECTURE.md`.
- Allowed dependencies between crates are declared in `[workspace.metadata.architecture]`
  in the root `Cargo.toml` and checked in CI. A new crate must be added there.
- `host`, `client` and `lobby` do not depend on each other; the apps connect them.
- Each crate's `README.md` is its contract: responsibilities, what it must not do,
  dependencies, and (once decided) its interface.
- Changes to a contract need a review from the owners of the crates that rely on it.

## Consequences

- Each crate can be developed and tested alone, using fakes for its dependencies.
- More crates means more boundaries to maintain; merging crates later is easy.
- Wiring logic lives in the apps, so code shared by `web` and `native` may later
  need its own crate.

## Alternatives considered

- **One crate with modules:** simpler, but module boundaries aren't enforced, and
  `sim` couldn't have stricter lints than the rest.
- **A single `session` crate holding lobby, host and client:** fewer crates, but the
  three roles would be harder to build in parallel.
