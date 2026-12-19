# ADR 0009: Transport: WebRTC mesh

Status: **Proposed**

Supersedes [ADR 0003](../net/0003-transport-webrtc-star.md).
See also [ADR 0008](0008-native-only.md), [ADR 0010](0010-authority-verified-log.md),
and [protocol.md](protocol.md).

## Context

- There is no host. Every seated player must be able to send log entries to every
  other seated player, and to keep going if one link fails.
- Turn-based play cares about reliable, ordered delivery more than latency.
- Peers still need help crossing NAT. That help must not become game authority.
- `net` stays game-agnostic: it moves opaque messages.

## Decision

- Peers connect with **WebRTC data channels**, configured reliable and ordered.
- Connections form a **full mesh** among seated players. Every roster member
  opens a channel to every other roster member.
- Spectators may attach to one or more seated peers and pull the public log.
  They do not have to join the full mesh.
- All transport code lives in `net`, behind an interface that carries opaque
  messages. Nothing above `net` knows which transport is in use.
- `net` also provides an in-memory transport for tests.
- Each peer has a long-term Ed25519 identity. During lobby, that identity is
  bound to the peer's WebRTC DTLS fingerprint, so a data-channel peer is a known
  key.
- Evaluate a native WebRTC stack such as `webrtc-rs` before writing transport
  internals.

Connectivity uses the usual WebRTC path:

1. Signaling exchanges SDP and ICE candidates.
2. STUN discovers public addresses.
3. ICE tries a direct path.
4. TURN relays packets when a direct path fails. TURN cannot read DTLS payloads.

Signaling, STUN, and TURN are helpers. They do not store official game state.

### Mesh formation

For a roster of Alice, Bob, and Cara:

1. Each peer creates an identity key and a WebRTC certificate.
2. Each peer sends `LobbyHello`, signing its DTLS fingerprint and HPKE public
   key with the identity key. See [lobby.md](lobby.md).
3. Signaling carries offers, answers, and ICE candidates for every pair:
   Alice-Bob, Alice-Cara, Bob-Cara.
4. When a data channel opens, each side checks that the DTLS fingerprint matches
   the signed `LobbyHello` for that identity.
5. After all three channels are up, the roster can lock.

If Alice-Cara fails ICE, they retry through TURN. If Bob-Cara is up, Alice can
still receive Cara's later log entries by gossip through Bob. Gossip is an
application rule, not a substitute for trying to complete the mesh.

A spectator, Dev, opens one channel to Alice. Dev does not dial Bob or Cara
unless Alice is gone and Dev needs another public-log source.

### What `net` reports upward

- peer connected, with the verified identity
- peer disconnected
- one opaque message received from a peer
- send failure

`net` does not inspect `LogEntry` or `OrderCommit`.

## Consequences

- A missing link does not isolate a player, as long as the remaining mesh stays
  connected. Log entries can travel by gossip across the other hops.
- Connection count grows with the square of the roster. Version 1 caps seated
  players at 8, so a full mesh is 28 channels.
- WebRTC still needs infrastructure:
  - a **signaling** path so peers can exchange connection details;
  - **STUN**, so peers can discover their public address;
  - **TURN**, so players behind strict NAT can still connect.
- Because transport is hidden behind `net`, replacing the WebRTC crate later
  affects only `net`.
- Application messages are still signed, because a gossiped entry may arrive
  from a forwarder rather than from its author. See
  [ADR 0011](0011-zero-trust-messages.md).

## Alternatives considered

- **Star around one peer:** fewer connections, but that peer becomes a choke
  point and a natural authority. Rejected with the host model.
- **WebSocket or TURN-only relay for every message:** always connects, but every
  game then depends on a live relay for play, not only for NAT fallback.
- **Quinn / QUIC mesh:** a good native fit, but this design keeps WebRTC for
  ICE, DTLS, and TURN.

## Open questions

1. Where do signaling, STUN and TURN run, and who maintains them?
2. Which native WebRTC crate should `net` use?
