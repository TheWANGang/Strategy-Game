# Decision records

Significant decisions are recorded here before they are implemented, so that
everyone builds against the same assumptions. The process is in
[ADR 0001](process/0001-record-decisions.md).

Before writing or accepting a record, check [docs/research](../research/README.md)
for notes on what others have written about the same problem.

Records are grouped into categories that follow how the work is divided. Each
category's `README.md` says what belongs in it and lists its open questions.

## Categories

| Category | What it decides | Main crates |
|----------|-----------------|-------------|
| [process](process/README.md) | How we work and make decisions | none |
| [architecture](architecture/README.md) | How the program is divided, and the rules between parts | all |
| [game-design](game-design/README.md) | The game itself, as players experience it: rules, map, turns, winning | none directly; `sim` implements it |
| [sim](sim/README.md) | How the rules are implemented: determinism, state, randomness | `sim` |
| [protocol](protocol/README.md) | Messages between peers, encoding, versioning | `protocol` |
| [net](net/README.md) | Superseded by [netv2](netv2/README.md) | `net` |
| [netv2](netv2/README.md) | Peer mesh, referee authority, turn flow, state synchronization, joiners | `net`, `protocol`, `lobby`, `client`, `proofs` |
| [netv3](netv3/README.md) | The networking rebuild: transport, signaling, mesh, sessions | `transport-rtc`, `transport-ws`, `crypto`, `identity`, `mesh`, `network`, `peer`, `signaling`, `signaling-server` |
| [multiplayer](multiplayer/README.md) | Superseded by [netv2](netv2/README.md) | `lobby`, `host`, `client` |
| [presentation](presentation/README.md) | How the game is drawn and controlled | `native`, `web` |

**game-design** and **sim** are deliberately separate. Game design is about what
the game *is* and can be discussed without any code. `sim` is about how those rules
are built. A rule change goes in game-design; a change in how rules are represented
or computed goes in sim.

## Records

| ADR | Category | Title | Status | Affects |
|-----|----------|-------|--------|---------|
| [0001](process/0001-record-decisions.md) | process | Record decisions before building on them | Proposed | everything |
| [0002](multiplayer/0002-authority-voted-host.md) | multiplayer | Authority: a voted host | Superseded by 0010 | `lobby`, `host`, `client` |
| [0003](net/0003-transport-webrtc-star.md) | net | Transport: WebRTC in a star around the host | Superseded by 0009 | `net` |
| [0004](sim/0004-deterministic-sim.md) | sim | The simulation is deterministic and pure | Proposed | `sim` |
| [0005](architecture/0005-crate-boundaries.md) | architecture | Crate boundaries and dependency rules | Proposed | everything |
| [0006](multiplayer/0006-host-disconnect.md) | multiplayer | When the host disconnects | Superseded by 0014 | `host`, `client`, `lobby`, `protocol` |
| [0007](game-design/0007-design-pillars.md) | game-design | Design pillars: power through logistics | Proposed | `sim`, `protocol`, apps |
| 0008 | netv2 | Native-only platform | Withdrawn: the mesh transport runs natively (`transport-native`) and in the browser (`transport-web`) | apps, CI |
| 0009 | netv2 | Transport: WebRTC mesh (source absent in this checkout) | Superseded in part by 0047 | `net` |
| 0010 | netv2 | Authority: verified action log (source absent in this checkout) | Superseded by 0030 | `lobby`, `client` |
| 0011 | netv2 | Zero-trust proof-carrying messages (source absent in this checkout) | Proposed | `protocol` |
| 0012 | netv2 | Public and private simulation state (source absent in this checkout) | Proposed | `sim` |
| 0013 | netv2 | Hidden state: commitments, proofs, and MPC resolve (source absent in this checkout) | Proposed | `proofs`, `sim`, `client` |
| 0014 | netv2 | Persistence, reconnect, and equivocation (source absent in this checkout) | Proposed | `client`, `protocol` |
| 0015 | netv2 | Session lifecycle, turn acks, and joiners (source absent in this checkout) | Proposed | `lobby`, `client`, `protocol` |
| 0016 | netv2 | Crate boundaries for networking v2 (source absent in this checkout) | Proposed | everything |
| 0017 | netv2 | Wire encoding: protobuf (source absent in this checkout) | Proposed | `protocol` |
| 0018 | netv2 | Zero-knowledge proofs of hidden actions (source absent in this checkout) | Proposed | `proofs`, `sim`, `client` |
| [0019](game-design/0019-generated-geography.md) | game-design | Generated, realistic geography | Proposed | `sim`, `host`, apps; possibly a new crate |
| [0020](game-design/0020-ancient-to-modern.md) | game-design | From the ancient era to the modern | Proposed | `sim`, apps |
| [0021](game-design/0021-length-winning-and-staying-in.md) | game-design | Game length, winning, and staying in the game | Proposed | `sim`, `host`, `lobby`, apps |
| [0022](game-design/0022-logistics-model.md) | game-design | Logistics: production, resources and supply | Proposed | `sim`, apps |
| [0023](architecture/0023-worldgen-and-sim-boundary.md) | architecture | World generation, terrain representation, and the simulation boundary | Proposed | `worldgen` (new), `sim`, `host`, apps |
| [0024](presentation/0024-rendering-generated-worlds.md) | presentation | Rendering generated worlds | Proposed | `web`, `native`, world viewer |
| [0025](game-design/0025-deforestation-and-forestry.md) | game-design | Deforestation and forestry | Proposed | `sim`, `worldgen`, presentation |
| [0026](game-design/0026-scale-time-and-units.md) | game-design | Scale: distance, time and units | Proposed | `sim`, `worldgen`, presentation, multiplayer |
| [0027](game-design/0027-tiers-of-play-and-timescales.md) | game-design | Tiers of play and timescales | Proposed | `sim`, presentation, `worldgen`, multiplayer |
| [0028](presentation/0028-world-representation-and-rendering.md) | presentation | World representation and rendering | Accepted | `worldgen`, `sim`, presentation |
| [0029](presentation/0029-cdlod-floating-origin-renderer.md) | presentation | Multi-scale CDLOD, 2.5D volume substrate, view-ray art-pixel surfacer, and demodulated radiance | Proposed | `worldgen`, `web`, `native`, world viewer |
| [0030](netv2/0030-game-referee-and-leadership-voting.md) | netv2 | Game referee and quorum-voted leadership | Proposed | `lobby`, `client`, `protocol`, architecture |
| [0031](sim/0031-entity-component-state.md) | sim | Game state is one entity-component table | Proposed | `sim` |
| [0032](game-design/0032-core-gameplay-loop.md) | game-design | The core gameplay loop: supply, demand and progress | Proposed | `sim`, presentation |
| [0033](game-design/0033-civic-life-leisure-and-belief.md) | game-design | Civic life, leisure, and belief | Proposed | `sim`, presentation |
| [0034](presentation/0034-fog-of-war-and-high-ground.md) | presentation | Soft fog boundaries and exposed high ground | Proposed | presentation, game-design, `sim` |
| [0035](presentation/0035-railways-as-a-drawn-layer.md) | presentation | Railways as a drawn layer over the world | Proposed | world viewer |
| [0036](sim/0036-parcel-tree.md) | sim | Parcels are stored as a tree, by difference | Proposed | `sim`, presentation, game-design |
| [0041](game-design/0041-town-building.md) | game-design | Town building: needs, classes, jobs and buildings | Proposed | `sim`, presentation |
| [0042](presentation/0042-what-to-pre-bake-cache-or-draw-live.md) | presentation | What to pre-bake, cache or draw live | Accepted | world viewer |
| [0043](game-design/0043-the-hall-and-its-keeper.md) | game-design | The guild hall and its keeper | Proposed | `sim`, presentation |
| [0044](game-design/0044-wading-rivers-costs-food.md) | game-design | Wading a river costs food | Proposed | `sim`, presentation |
| [0045](game-design/0045-trade-routes-by-land-and-water.md) | game-design | Trade routes by land and water | Proposed | `sim`, presentation |
| [0047](netv3/0047-transport-crate.md) | netv3 | Transport: one crate, handler traits, declared channels | Proposed | `transport-rtc`, apps |
| [0048](netv3/0048-websocket-transport-crate.md) | netv3 | WebSocket transport: a crate of its own | Proposed | `transport-ws` |
| [0049](netv3/0049-peer-identity.md) | netv3 | Peer identity: a signing key, and one challenge | Proposed | `crypto`, `transport-rtc`, `signaling` |
| [0050](netv3/0050-signaling.md) | netv3 | Signaling: adverts, and short links between peers | Proposed | `signaling`, `signaling-protocol`, `signaling-server` |
| [0051](netv3/0051-signaling-server.md) | netv3 | Signaling server: connections share a directory and mailboxes | Proposed | `signaling-server` |
| [0052](netv3/0052-identity-exchange.md) | netv3 | Identity exchange: a channel of its own, and one call | Proposed | `identity`, `transport-rtc` |
| [0053](netv3/0053-mesh-topology.md) | netv3 | Mesh: settings for a topology, and signed lists of connections | Proposed | `mesh`, `crypto` |
| [0054](netv3/0054-network-client.md) | netv3 | Network client: the mesh decides, its caller connects | Proposed | `mesh`, `network`, `peer`, `signaling` |
| — | netv2 | Protocol schema, checks, and examples (source absent in this checkout) | Proposed | `protocol`, `client`, `lobby` |
| — | netv2 | Cryptography (source absent in this checkout) | Proposed | `protocol`, `proofs`, `client` |
| — | netv2 | Lobby (source absent in this checkout) | Proposed | `lobby` |
| — | netv2 | Crate flow (source absent in this checkout) | Proposed | everything |
| — | netv2 | Zero-knowledge proofs (source absent in this checkout) | Proposed | `proofs`, `sim`, `client` |

## Companion specifications

- [Referee and turn protocol](netv2/referee-turn-protocol.md) (proposed
  semantic design accompanying ADR 0030; not a wire schema)
- [Game log and turn protocol](netv2/game-log-turn-protocol.md) (proposed
  semantic draft for ready votes, log collection, turn certification, and
  gossip; not a wire schema)

## Writing a new record

1. Pick the category it belongs to. If it spans several, choose the one whose
   owners must agree to it, and link it from the others' `README.md`.
2. Copy [template.md](template.md) into that category's folder.
3. Number it one higher than the highest number in **any** category. Numbers are
   global, so "ADR 0007" is unambiguous. If two people pick the same number at once,
   the second to merge renumbers.
4. Add it to the table above, and remove any open question it answers from its
   category's `README.md`.
