# Architecture

This document describes how the program is divided, and the rules that let people
work on different parts at the same time without breaking each other.

Status: the crate boundaries are **proposed** in [ADR 0005](docs/adr/architecture/0005-crate-boundaries.md).
Networking v2 proposes a revised role map in [ADR 0016](docs/adr/netv2/0016-crate-boundaries.md).
Most of what crosses those boundaries is not decided yet; see the
[decision index](docs/adr/README.md).

## Crates and dependency direction

```
layer 4   apps         web        native
layer 3   roles        lobby      host       client
layer 2   messages     protocol
layer 1   foundation   sim        net
```

A crate may depend only on crates in lower layers, and only on the specific crates
the table below allows. `sim` and `net` are independent of each other, and `lobby`
does not need `sim`.

The allowed edges are listed in `[workspace.metadata.architecture]` in the root
`Cargo.toml`, and CI fails on any other edge (`scripts/check-architecture.sh`).

| Crate      | May depend on                  | Owns |
|------------|--------------------------------|------|
| `sim`      | nothing (no external crates without an allowlist entry) | Game rules, full game state, each player's view of it, deterministic randomness. |
| `protocol` | `sim`                          | The messages peers exchange and their encoding and versioning. |
| `net`      | nothing in the workspace       | Moving bytes between peers: connections, reliable ordered channels. Knows nothing about the game. |
| `lobby`    | `protocol`, `net`              | Finding peers, the host vote, and handing out the resulting connections. |
| `host`     | `sim`, `protocol`, `net`       | The authority: holds the full state, validates commands, sends each player only their view. |
| `client`   | `sim`, `protocol`, `net`       | The player's side: submits commands, keeps the local view up to date, handles reconnecting. |
| `web`, `native` | `sim`, `net`, `lobby`, `host`, `client` | Presentation, input and wiring: choose a transport, run the lobby, then start the host or client role. |

Each crate has a `README.md` stating its contract in more detail.

## Where decisions live

Decisions are grouped in [docs/adr](docs/adr/README.md) by the same divisions as
the code, plus a few that sit outside it:

| Category | Crates |
|----------|--------|
| game-design | none: what the game is, which `sim` implements |
| sim | `sim` |
| protocol | `protocol` |
| net | `net` |
| netv2 | `net`, `protocol`, `lobby`, `client`, `proofs` |
| multiplayer | superseded by netv2 |
| presentation | `native` |
| architecture, process | everything |

## Rules that keep the parts independent

1. **`sim` is pure.** No IO, clock, threads, floats, or iteration over hashed
   collections. The compiler and clippy enforce what they can (`crates/sim/clippy.toml`).
   Anything `sim` needs from outside arrives as data.
2. **`net` is game-agnostic.** It moves opaque bytes. Swapping WebRTC for a WebSocket
   relay must not touch anything above it.
3. **`host` and `client` do not know about each other or about `lobby`.** They meet
   only through `protocol`. The app connects the lobby's result to the role, so each
   of the three can be built and tested alone.
4. **Each crate can be tested on its own.** Where a crate needs a lower layer at test
   time, it uses a fake (for example an in-memory transport) rather than the real thing.
5. **Presentation never reaches into game state directly.** It renders what `client`
   exposes and sends input through it.

## Changing a boundary

A boundary is anything another crate relies on: a crate's public API, the
dependency table, or a message in `protocol`. Changing one is different from
changing a crate's internals:

- Internals: change freely, within the crate's contract.
- Boundary: open a pull request that touches the contract (the crate `README.md`,
  `ARCHITECTURE.md` or an ADR) alongside the code, and get a review from the owner of
  each affected crate. See [CONTRIBUTING.md](CONTRIBUTING.md).
