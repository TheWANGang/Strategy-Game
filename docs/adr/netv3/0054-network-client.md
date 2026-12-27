# ADR 0054: Network client: the mesh decides, its caller connects

Status: Proposed

## Context

[ADR 0053](0053-mesh-topology.md) put everything about connections into one crate, `mesh`:
the decisions, the signaling server, WebRTC, identity, and the channels of the other
subsystems. The decisions could not be used or tested without all the rest.

## Decision

- **`mesh` decides, and owns only its own data channel.** It keeps the topology, the table
  and the gossip. It knows nothing of servers, offers or proofs.
- **Its caller makes the connections.** The mesh hands out an `Attempt` for each. The caller
  opens the mesh's channel on it, says when the other peer has proven who it is, and closes
  the connection when the mesh wants that.
- **`network` is that caller.** It joins signaling, WebRTC, identity and the mesh, and is
  what a game uses. The messages with which two peers connect belong to it.
- **`peer` names peers.** `PeerAddress` and `SessionId` move there from `signaling`, so that
  the mesh does not depend on it.

The rules of the mesh and the bytes that peers send stay the same.

## Consequences

- Tests of the mesh connect whole meshes in memory, also as wasm.
- Another way to find or connect peers needs no change to the mesh, as long as it can open a
  data channel.
- A caller can break the rules of an `Attempt`. If it calls `proven` too early, the mesh
  believes a stranger.
- There are two more crates, and two tasks for each network instead of one.

## Alternatives considered

- **The mesh asks an interface to introduce peers, and still connects them itself.** Smaller
  change, but WebRTC, identity and all channels stay in the mesh.
- **Only the logic, without a task or a channel.** Even more separate, but then the caller
  has to keep time and pass on the mesh's messages, and can get both wrong.
- **`PeerAddress` in `crypto`.** One crate less, but an address is not cryptography.
