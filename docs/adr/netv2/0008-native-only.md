# ADR 0008: Native-only platform

Status: **Proposed**

## Context

Networking v2 needs a peer mesh that every player can join as an equal node.
The earlier design assumed a browser client as well as a native one. Browser
pages cannot open the same class of peer sockets that a native process can, and
keeping both targets would force a second transport and a second set of
connection failures.

This record drops the browser constraint so the rest of networking v2 can assume
a native process on each machine.

## Decision

- The game is a **native** application.
- Multiplayer peers are native processes.
- `apps/web`, the wasm32 CI job, and the wasm toolchain target are retired when
  this record is accepted.
- Presentation work targets `apps/native`.

## Consequences

- Transport can assume native sockets, local files, and a long-lived process.
- One networking stack serves every player.
- Persistence in [ADR 0014](0014-persistence-reconnect.md) can use ordinary
  files for the public log and the encrypted witness.
- Browser play is out of scope until a later record restores it.
- [README.md](../../../README.md), [ARCHITECTURE.md](../../../ARCHITECTURE.md),
  CI, and crate contracts must stop treating the browser as a required target.

Example: a player can close the laptop, keep `games/<game_id>/` on disk, and
later catch up from another seated peer. A browser tab with cleared storage
would have been a weaker place for the witness.

## Alternatives considered

- **Keep browser and native:** wider reach, but two transports and two failure
  modes before the mesh, log, and proof path exist.
- **Browser-only:** rejects the native client this record keeps.
