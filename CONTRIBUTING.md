# Contributing

## Before writing code

1. Find the crate the work belongs to in [ARCHITECTURE.md](ARCHITECTURE.md) and read
   its `README.md`.
2. Check the decision category for that crate (listed in the
   [decision index](docs/adr/README.md)). If the work depends on an open
   question, settle it first with an ADR. Exploratory code on a branch is fine, but
   it isn't merged until the decision is accepted.

## Workflow

- Branch from `main`; open a pull request; CI must pass before merging.
- Keep pull requests to one crate where possible.
- **Internal change** (inside one crate, within its contract): one review.
- **Boundary change** (a crate's public interface, its contract `README.md`, the
  dependency table in `Cargo.toml`, a `protocol` message, or an ADR): update the
  contract in the same pull request and get a review from the owner of every
  affected crate.

## Checks

CI runs the following; run them locally before pushing:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --target wasm32-unknown-unknown --exclude native --exclude transport-native --exclude signaling -- -D warnings
cargo test --workspace
./scripts/check-architecture.sh
```

The architecture check needs `jq`.

## Adding a crate

Add it to `[workspace.metadata.architecture]` in the root `Cargo.toml` with the
crates it may depend on, give it a `README.md` contract, and add it to
`ARCHITECTURE.md`. This is a boundary change.
