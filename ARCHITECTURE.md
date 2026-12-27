# Architecture

This document describes how the program is divided, and the rules that let people
work on different parts at the same time without breaking each other.

Status: the crate boundaries are **proposed** in [ADR 0005](docs/adr/architecture/0005-crate-boundaries.md).
Networking is being rebuilt as version 3 ([ADR 0047](docs/adr/netv3/0047-transport-crate.md)).
So far it has `transport-rtc`, `transport-ws`
([ADR 0048](docs/adr/netv3/0048-websocket-transport-crate.md)), `crypto`
([ADR 0049](docs/adr/netv3/0049-peer-identity.md)), `identity`
([ADR 0052](docs/adr/netv3/0052-identity-exchange.md)), `mesh`
([ADR 0053](docs/adr/netv3/0053-mesh-topology.md)), `network` and `peer`
([ADR 0054](docs/adr/netv3/0054-network-client.md)), and the messages, client
and server of signaling ([ADR 0050](docs/adr/netv3/0050-signaling.md),
[ADR 0051](docs/adr/netv3/0051-signaling-server.md)). The version 2 crates are deleted.
`client` and `networking-demo` were built on them: their source is still
here, but they are outside the workspace and do not build. The old specification is in
[docs/net-old](docs/net-old/README.md).
Most of what crosses those boundaries is not decided yet; see the
[decision index](docs/adr/README.md).

## Crates and dependency direction

```
layer 4   apps         web    native    signaling-server
layer 3   client       network
layer 2   roles        lobby  host    signaling    identity    mesh
layer 1   names        peer
layer 0   foundation   sim    transport-rtc    transport-ws    crypto    signaling-protocol
```

A crate may depend only on crates in lower layers, and only on the specific crates
the table below allows. The crates in layer 0 are
independent of each other.

The allowed edges are listed in `[workspace.metadata.architecture]` in the root
`Cargo.toml`, and CI fails on any other edge (`scripts/check-architecture.sh`).

| Crate | May depend on | Owns |
|-------|---------------|------|
| `sim` | nothing (no external crates without an allowlist entry) | Game rules, full game state, each player's view of it, deterministic randomness. |
| `transport-rtc` | nothing in the workspace | WebRTC peer connections and data channels, with one interface for native and web. Knows nothing about signaling or the game. |
| `transport-ws` | nothing in the workspace | A WebSocket connection to a server, with one interface for native and web. A client only. |
| `crypto` | nothing in the workspace | The networking stack's cryptography: each peer's signing key, the challenge that proves who holds it, and signed statements. |
| `signaling-protocol` | nothing in the workspace | The messages between a peer and the signaling server, and the rules for both. |
| `peer` | `crypto` | How the networking crates name a peer: its id, and which run of its program. |
| `signaling` | `signaling-protocol`, `transport-ws`, `crypto`, `peer` | The client of the signaling server: advertise, list peers, and dial them. |
| `identity` | `crypto`, `transport-rtc` | Two connected peers prove to each other who they are, on a data channel of their own. |
| `mesh` | `crypto`, `peer`, `transport-rtc` | Decides whom to connect to, and knows who is connected to whom and which paths there are. Makes no connections itself. |
| `network` | `crypto`, `identity`, `mesh`, `peer`, `signaling`, `transport-rtc` | Connects this peer to the others in a room, as `mesh` decides, and passes messages. What a game uses. |
| `lobby` | nothing yet | Finding peers and handing out the resulting connections. Empty until networking v3 reaches it. |
| `host` | `sim` | Retired as a separate role. Empty. |
| `signaling-server` | `signaling-protocol`, `crypto` | The signaling server, in `apps/signaling`: lists peers in rooms, and passes messages between them. |
| `web` | `sim`, `transport-rtc` | Browser presentation and input. |
| `native` | `sim`, `transport-rtc` | Native presentation and input. |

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
| net | superseded by netv2 |
| netv2 | being replaced by netv3; its decisions above the transport still stand |
| netv3 | `transport-rtc`, `transport-ws`, `crypto`, `identity`, `mesh`, `network`, `peer`, `signaling`, `signaling-protocol`, `signaling-server` |
| multiplayer | superseded by netv2 |
| presentation | `native` |
| architecture, process | everything |

## Rules that keep the parts independent

1. **`sim` is pure.** No IO, clock, threads, floats, or iteration over hashed
   collections. The compiler and clippy enforce what they can (`crates/sim/clippy.toml`).
   Anything `sim` needs from outside arrives as data.
2. **Networking is game-agnostic.** The transport crates move opaque bytes. Whether they
   run natively or in a browser must not show above them.
3. **Subsystems do not share a data channel.** Each declares its own, with a fixed id
   from [the list](docs/adr/netv3/README.md#data-channels).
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
