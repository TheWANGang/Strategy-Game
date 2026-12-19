# ADR 0016: Crate boundaries for networking v2

Status: **Proposed**

Amends [ADR 0005](../architecture/0005-crate-boundaries.md) for the networking v2
roles. See also [ADR 0008](0008-native-only.md) and
[ADR 0010](0010-authority-verified-log.md).

## Context

The current crate map assumes a `host` authority, a `client` that talks to that
host, a `web` app, and a lobby that elects a host. Networking v2 retires those
roles. Proofs and MPC also need a home that is not `sim`.

## Decision

- Retire `host`.
- Retire `apps/web` when [ADR 0008](0008-native-only.md) is accepted.
- `client` is the peer runtime: hold secrets, prove, verify, apply the log,
  drive turn phases, acknowledge progress, and catch up joiners.
- Add `proofs` for ZK and MPC. It may depend on `sim`.
- `sim` still takes no external crates.
- `net` owns the WebRTC mesh and the in-memory fake. It still knows nothing
  about the game.
- `lobby` finds peers, runs signaling, forms the mesh, and locks the roster. It
  does not elect a host.
- `protocol` owns log entries, sync messages, protobuf encoding, and versioning,
  as specified in [protocol.md](protocol.md) and
  [proto/sg/v1/protocol.proto](proto/sg/v1/protocol.proto).
- `native` wires transport, lobby, and the peer runtime, then presents the
  local view.

Proposed dependency edges:

- `sim`: none
- `net`: none in the workspace
- `proofs`: `sim`
- `protocol`: `sim`
- `lobby`: `protocol`, `net`
- `client`: `sim`, `protocol`, `net`, `proofs`
- `native`: `sim`, `net`, `lobby`, `client`

`host` and `client` no longer form a pair. The app starts one peer runtime after
lobby.

Keep the existing independence rules: `sim` stays pure, `net` stays
game-agnostic, crates are tested with fakes, and presentation reads the view
that `client` exposes.

Turn-level ownership and the Alice-commit example are in [crates.md](crates.md).

## Consequences

- [ARCHITECTURE.md](../../../ARCHITECTURE.md), root `Cargo.toml` metadata, and
  crate READMEs must change with the code that adopts this record.
- Proof code cannot leak into `sim`.
- Lobby can be tested without resolve or proofs.
- Concurrent work can still split along crate lines: mesh, log protocol, rules
  partition, proofs, peer runtime.

## Alternatives considered

- **Keep `host` as a local resolver:** the name would hide a leftover authority.
- **Put proofs in `protocol`:** mixes message types with cryptographic engines.
- **Put proofs in `sim`:** breaks the pure-rules boundary.
- **One `session` crate for lobby and client:** fewer crates, harder parallel
  work.
