# Decision records

Significant decisions are recorded here before they are implemented, so that
everyone builds against the same assumptions. The process is in
[ADR 0001](process/0001-record-decisions.md).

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
| [multiplayer](multiplayer/README.md) | Superseded by [netv2](netv2/README.md) | `lobby`, `host`, `client` |
| [presentation](presentation/README.md) | How the game is drawn and controlled | `native` |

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
| 0008 | netv2 | Native-only platform (source absent in this checkout) | Proposed | apps, CI |
| 0009 | netv2 | Transport: WebRTC mesh (source absent in this checkout) | Proposed | `net` |
| 0010 | netv2 | Authority: verified action log (source absent in this checkout) | Superseded by 0020 | `lobby`, `client` |
| 0011 | netv2 | Zero-trust proof-carrying messages (source absent in this checkout) | Proposed | `protocol` |
| 0012 | netv2 | Public and private simulation state (source absent in this checkout) | Proposed | `sim` |
| 0013 | netv2 | Hidden state: commitments, proofs, and MPC resolve (source absent in this checkout) | Proposed | `proofs`, `sim`, `client` |
| 0014 | netv2 | Persistence, reconnect, and equivocation (source absent in this checkout) | Proposed | `client`, `protocol` |
| 0015 | netv2 | Session lifecycle, turn acks, and joiners (source absent in this checkout) | Proposed | `lobby`, `client`, `protocol` |
| 0016 | netv2 | Crate boundaries for networking v2 (source absent in this checkout) | Proposed | everything |
| 0017 | netv2 | Wire encoding: protobuf (source absent in this checkout) | Proposed | `protocol` |
| 0018 | netv2 | Zero-knowledge proofs of hidden actions (source absent in this checkout) | Proposed | `proofs`, `sim`, `client` |
| [0020](netv2/0020-game-referee-and-leadership-voting.md) | netv2 | Game referee and quorum-voted leadership | Proposed | `lobby`, `client`, `protocol`, architecture |
| — | netv2 | Protocol schema, checks, and examples (source absent in this checkout) | Proposed | `protocol`, `client`, `lobby` |
| — | netv2 | Cryptography (source absent in this checkout) | Proposed | `protocol`, `proofs`, `client` |
| — | netv2 | Lobby (source absent in this checkout) | Proposed | `lobby` |
| — | netv2 | Crate flow (source absent in this checkout) | Proposed | everything |
| — | netv2 | Zero-knowledge proofs (source absent in this checkout) | Proposed | `proofs`, `sim`, `client` |

## Companion specifications

- [Referee and turn protocol](netv2/referee-turn-protocol.md) (proposed
  semantic design accompanying ADR 0020; not a wire schema)

## Writing a new record

1. Pick the category it belongs to. If it spans several, choose the one whose
   owners must agree to it, and link it from the others' `README.md`.
2. Copy [template.md](template.md) into that category's folder.
3. Number it one higher than the highest number in **any** category. Numbers are
   global, so "ADR 0007" is unambiguous. If two people pick the same number at once,
   the second to merge renumbers.
4. Add it to the table above, and remove any open question it answers from its
   category's `README.md`.
