# Decision records

Significant decisions are recorded here before they are implemented, so that
everyone builds against the same assumptions. The process is in
[ADR 0001](process/0001-record-decisions.md).

## Records

| ADR | Title | Status | Affects |
|-----|-------|--------|---------|
| [0001](process/0001-record-decisions.md) | Record decisions before building on them | Proposed | everything |
| [0002](multiplayer/0002-authority-voted-host.md) | Authority: a voted host | Proposed | `lobby`, `host`, `client` |
| [0003](net/0003-transport-webrtc-star.md) | Transport: WebRTC in a star around the host | Proposed | `net` |
| [0004](sim/0004-deterministic-sim.md) | The simulation is deterministic and pure | Proposed | `sim` |
| [0005](architecture/0005-crate-boundaries.md) | Crate boundaries and dependency rules | Proposed | everything |
| [0006](multiplayer/0006-host-disconnect.md) | When the host disconnects | Proposed | `host`, `client`, `lobby`, `protocol` |

## Open questions without a record yet

Each of these blocks work on the crates listed. Write an ADR before building
something that depends on the answer.

| Question | Blocks |
|----------|--------|
| Live sessions only, or games that run over days? | `host`, `client`, `lobby` |
| Does the host play, or can a non-playing friend host? | `lobby`, `host` |
| Simultaneous orders or alternating turns? | `sim`, `host`, `protocol` |
| Wire encoding (for example postcard, bincode) and how messages are versioned | `protocol` |
| Where signaling, STUN and TURN run, and who pays for them | `net` |
| Where save games and replays are kept | `host` |
| Presentation technology (for example Bevy, macroquad, a DOM framework) | `web`, `native` |
| The game rules themselves | `sim` |
