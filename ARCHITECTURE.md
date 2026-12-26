# Architecture

This document describes how the program is divided, and the rules that let people
work on different parts at the same time without breaking each other.

Status: the crate boundaries are **proposed** in [ADR 0005](docs/adr/architecture/0005-crate-boundaries.md).
Mesh transport is specified in [docs/net](docs/net/README.md).
Most of what crosses those boundaries is not decided yet; see the
[decision index](docs/adr/README.md).

## Crates and dependency direction

```
layer 5   apps         web               native            signaling       networking-demo
layer 4   session      netclient       client
layer 3   roles        lobby             host  leadership  turnstate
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
| `netclient` | `mesh`, `leadership`, `turnstate` | The networking session facade: joins a mesh room, owns the mesh loop, adapts leadership and turn reducers, coordinates quorum-certified late roster additions at signed turn boundaries, owns reconnect/election timers, and exposes state queries and events. Game-specific payload, snapshots, and results remain application-owned and generic. |
| `client` | `netclient` | Game-facing client logic. Networking session implementation lives in `netclient`; the crate currently re-exports its API for compatibility and is the home for game-specific client logic. |
| `web` | `sim`, `transport-web`, `client` | Browser presentation and input; selects the browser transport backend and uses the client-logic crate. |
| `native` | `sim`, `transport-native`, `client` | Native presentation and input; selects the native transport backend and uses the client-logic crate. |
| `signaling` | `protocol` | In-memory WebSocket signaling server: advertise, list peers, and unicast dial handshake. |
| `networking-demo` | `netclient`, `mesh`, `transport-web`, `leadership`, `turnstate` | Browser integration example for the networking stack, including the networking session facade; not a production client. |

The playable game is [`apps/game`](apps/game/README.md): one crate for the browser and the desktop,
which draws the world and runs the interface on top of `sim`. It is a Cargo workspace of its own, so it
is not in the table and `scripts/check-architecture.sh` does not reach it. `web` and `native` are
still empty.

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
3. **Applications use one session facade.** `netclient` joins a mesh room, drives
   the mesh event loop, and adapts `leadership` and `turnstate` for follower or
   elected-referee behavior. Apps use its commands, queries, and event stream
   rather than wiring gameplay networking directly. The game-facing `client`
   crate is separate from the transport/reducer adapter. `lobby` remains a
   separate discovery component until it exposes a runtime API. The retired
   `host` crate is not a separate authority role.
4. **Each crate can be tested on its own.** Where a crate needs a lower layer at test
   time, it uses a fake (for example an in-memory transport) rather than the real thing.
5. **Presentation never reaches into game state directly.** It renders what
   `client` exposes and sends input through it. The client API keeps
   application-defined actions, events, snapshots, and turn results generic.

## Changing a boundary

A boundary is anything another crate relies on: a crate's public API, the
dependency table, or a message in `protocol`. Changing one is different from
changing a crate's internals:

- Internals: change freely, within the crate's contract.
- Boundary: open a pull request that touches the contract (the crate `README.md`,
  `ARCHITECTURE.md` or an ADR) alongside the code, and get a review from the owner of
  each affected crate. See [CONTRIBUTING.md](CONTRIBUTING.md).
