# Architecture

This document describes how the program is divided, and the rules that let people
work on different parts at the same time without breaking each other.

Status: the crate boundaries are **proposed** in [ADR 0005](docs/adr/architecture/0005-crate-boundaries.md).
Mesh transport is specified in [docs/net](docs/net/README.md).
Most of what crosses those boundaries is not decided yet; see the
[decision index](docs/adr/README.md).

## Crates and dependency direction

```
layer 4   apps         web               native            signaling       networking-demo
layer 3   roles        lobby             host  leadership  turnstate  client
layer 2   mesh         mesh
layer 1   backends     transport-native  transport-web
layer 0   foundation   sim               transport          protocol
```

A crate may depend only on crates in lower layers, and only on the specific crates
the table below allows. `sim`, `transport`, and `protocol` are independent of each
other, and `lobby` does not need `sim`. `mesh` is generic over `transport` and does
not depend on a backend; the apps choose `transport-native` or `transport-web`.

The allowed edges are listed in `[workspace.metadata.architecture]` in the root
`Cargo.toml`, and CI fails on any other edge (`scripts/check-architecture.sh`).

| Crate | May depend on | Owns |
|-------|---------------|------|
| `sim` | nothing (no external crates without an allowlist entry) | Game rules, full game state, each player's view of it, deterministic randomness. |
| `protocol` | nothing in the workspace | Protobuf signaling and mesh messages (`sg.net.v1`), framing, spec constants. |
| `transport` | nothing in the workspace | Abstraction for signaling, peer-session handshake, and `sg` channels. |
| `transport-native` | `transport` | Native shim from `webrtc` and WebSocket onto `transport`. |
| `transport-web` | `transport` | Browser shim from `RtcPeerConnection` and `WebSocket` onto `transport`. |
| `mesh` | `transport`, `protocol` | Advertise, Hello, gossip, ICE relay, and message relay. Knows nothing about the game. |
| `leadership` | `mesh` | Fixed-roster quorum votes, signed election certificates, and referee pause/rejoin/activation state. Does not own the mesh loop or game state. |
| `turnstate` | nothing in the workspace | Network-specific action logs, turn readiness and collection reducer, and unsigned turn-certificate contents. The client executes its effects. |
| `lobby` | `protocol`, `mesh` | Finding peers and handing out the resulting connections. |
| `host` | `sim`, `protocol`, `mesh` | Retired as a separate role. The elected authority runs within `client`, as described in [ADR 0030](docs/adr/netv2/0030-game-referee-and-leadership-voting.md). |
| `client` | `sim`, `protocol`, `mesh`, `leadership`, `turnstate` | The player's runtime: owns the mesh loop and networking reducer adapters, submits commands, keeps the local view up to date, reconnects, and may serve as the elected referee. |
| `web` | `sim`, `protocol`, `mesh`, `transport`, `transport-web`, `lobby`, `host`, `client` | Browser presentation, input, and wiring. |
| `native` | `sim`, `protocol`, `mesh`, `transport`, `transport-native`, `lobby`, `host`, `client` | Native presentation, input, and wiring. |
| `signaling` | `protocol` | In-memory WebSocket signaling server: advertise, list peers, and unicast dial handshake. |
| `networking-demo` | `mesh`, `transport-web`, `leadership`, `turnstate` | Browser-only integration example for the networking stack; not a production client. |

Each crate has a `README.md` stating its contract in more detail.

## Where decisions live

Decisions are grouped in [docs/adr](docs/adr/README.md) by the same divisions as
the code, plus a few that sit outside it:

| Category | Crates |
|----------|--------|
| game-design | none: what the game is, which `sim` implements |
| sim | `sim` |
| protocol | `protocol` |
| net | `transport`, `transport-native`, `transport-web`, `protocol`, `mesh` |
| netv2 | `net`, `protocol`, `lobby`, `client`, `proofs` |
| multiplayer | superseded by netv2 |
| presentation | `native` |
| architecture, process | everything |

## Rules that keep the parts independent

1. **`sim` is pure.** No IO, clock, threads, floats, or iteration over hashed
   collections. The compiler and clippy enforce what they can (`crates/sim/clippy.toml`).
   Anything `sim` needs from outside arrives as data.
2. **The mesh is game-agnostic.** It moves opaque bytes. Swapping a transport
   backend must not touch anything above `mesh`.
3. **The peer runtime does not depend on `lobby`.** The app passes the lobby's
   locked roster and connections to `client`; `client` drives `mesh` and uses
   `leadership` and `turnstate` for follower or elected-referee behavior. The
   retired `host` crate is not a separate authority role.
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
