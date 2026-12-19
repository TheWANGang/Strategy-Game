# Initial connections

How a player joins a room, how the first WebRTC links are opened, and how
`Hello` binds a key to a DTLS session. Framing is in [wire.md](wire.md).
Handshake path choice when the signaling channel is down is in
[ice-relay.md](ice-relay.md).

## Signaling server

Prototype auth: `room_id` is a shared secret exchanged out of band. There are
no accounts.

The server is untrusted. It can delay, drop, or lie about the roster. Roster
membership is advisory until `Hello` succeeds on `sg`. DTLS protects mesh bytes
from the server. The server never sees `AppPayload`.

The server does not choose the offerer. Clients do, by peer id order.

### Duties

1. Accept a WebSocket. The first message must be `Join`. Any other first body:
   close.
2. Reject `Join` with `JoinReject` and close when:
   - `peer_id` or `public_key` is not 32 bytes, or they differ: `BAD_KEY`
   - the room already has `MAX_PEERS` members: `ROOM_FULL`
   - `peer_id` is already in the room: `DUPLICATE_PEER`
   - anything else the server cannot accept: `UNKNOWN`
3. On success, send `JoinOk` with current members excluding the joiner, then
   broadcast `Roster` (full membership, including the joiner) to every peer in
   the room.
4. Forward a `Signal` envelope only to `Envelope.to`, and only if that peer is
   in the same room as `Envelope.from`. Do not broadcast SDP. Do not rewrite
   SDP. Do not keep SDP after forwarding.
5. Drop any body other than `Join`, `Leave`, and `Signal` from a client.
6. On `Leave` or WebSocket close, remove the peer and broadcast `Roster`.

The server does not carry `MsgRelay` or `AppPayload`.

## Join sequence

Joiner J and seated peer P:

1. J opens the signaling WebSocket and sends `Join` with `room_id`, J's peer
   id, and J's public key.
2. The server sends `JoinOk` listing P (and any other seated peers).
3. For each rostered peer, the lexicographically smaller peer id is the
   offerer. Compare the 32 raw bytes.
4. The offerer creates an `RTCPeerConnection` with the configured STUN servers,
   creates the `sg` data channel, calls `createOffer`, then
   `setLocalDescription`. The offerer sends `Signal { offer }` with `to` set
   to the remote peer, then trickles `Signal { candidate }` as candidates
   appear, then an end-of-candidates marker.
5. The answerer applies the remote offer, creates an answer, trickles its own
   candidates. The answerer does not create the data channel. It waits for the
   remote channel and requires label `sg`.
6. The server unicasts each `Signal` to `Envelope.to`.
7. When `sg` opens, both sides send `Hello` and wait for the remote `Hello`
   (`HELLO_TIMEOUT_MS`).
8. On Hello success the link is `Direct`. Both sides start gossip on that link
   ([gossip.md](gossip.md)).
9. Repeat for every other rostered peer. A partial mesh is allowed: J can
   still reach a peer it cannot ICE if some Direct path exists
   ([relay.md](relay.md)).
10. If ICE or Hello fails for a pair, both sides mark that pair `IceFailed` and
    consult the neighbor graph for a relay path.

While the signaling WebSocket is open and the remote peer is on the latest
`Roster`, handshake ICE uses `Signal`. If the WebSocket is closed, handshake
ICE uses [IceRelay](ice-relay.md) when the local graph has a path.

### Offerer and glare

Only the smaller peer id sends an offer. If the larger id also sends an offer,
the smaller id ignores it. If two offers somehow exist, both sides keep the
connection whose offerer is the smaller id and close the other.

A peer starts at most one handshake at a time toward a given remote id.

### Signaling drop after a partial mesh

If J's WebSocket drops after some Direct links exist, J stays in the mesh.
Remaining or new peers are learned by gossip. Handshakes then use IceRelay.
J does not tear down Direct links because signaling died.

If J never completes ICE with anyone, J is not in the mesh. Relays cannot help
a peer with zero Direct links.

## Hello

After DTLS, the first mesh message on `sg` is `Hello`:

- `peer_id`
- `public_key` (must equal `peer_id`)
- `protocol_version` (must equal `PROTOCOL_VERSION`)
- `dtls_fingerprint`: SHA-256 fingerprint of the sender's local DTLS
  certificate, same form WebRTC puts in SDP

The receiver accepts `Hello` only when all of the following hold:

- `protocol_version == PROTOCOL_VERSION`
- `peer_id` and `public_key` are 32 bytes and equal
- `peer_id` equals the id expected from the signaling roster or from gossip
- `dtls_fingerprint` equals the remote certificate actually negotiated on this
  `RTCPeerConnection`

Until Hello succeeds, drop every other mesh message on that channel.

Hello timeout, a failed check, or a channel that opens with a label other than
`sg`: close the peer connection and treat the attempt as `IceFailed`.

This binds the claimed key to this DTLS session. It does not by itself defeat a
signaling attacker who rewrites SDP fingerprints. A later signature over the
fingerprint is out of scope.

Local `Hello` may be sent as soon as `sg` opens. The two Hellos are
independent; each side waits for the remote one.

## Per-peer state machine

Each local peer keeps one state per remote peer id it knows.

| State | Meaning |
|-------|---------|
| `Unknown` | Not seen |
| `Signaling` | On roster or gossip; handshake not started |
| `Ice` | Offer/answer in flight |
| `HelloWait` | `sg` open; Hello incomplete |
| `Direct` | Hello complete |
| `IceFailed` | ICE or Hello timed out or failed |
| `Relayed` | Not Direct, but the neighbor graph has a path |
| `Unreachable` | Not Direct and no path |

```mermaid
stateDiagram-v2
  [*] --> Unknown
  Unknown --> Signaling: roster or gossip
  Signaling --> Ice: handshake start
  Ice --> HelloWait: sg open
  HelloWait --> Direct: Hello ok
  Ice --> IceFailed: timeout or fail
  HelloWait --> IceFailed: timeout or fail
  IceFailed --> Relayed: graph path exists
  IceFailed --> Unreachable: no path
  Direct --> IceFailed: channel close
  Unreachable --> Relayed: graph gains path
  Relayed --> Unreachable: graph loses last path
  Relayed --> Direct: ICE retry succeeds
```

Transitions:

- Roster or `PeerAnnounce` of a new id: `Unknown` → `Signaling`, then start a
  handshake.
- Handshake start: `Signaling` → `Ice`. Start `ICE_TIMEOUT_MS`.
- `sg` open: `Ice` → `HelloWait`. Start `HELLO_TIMEOUT_MS`.
- Hello ok: `HelloWait` → `Direct`.
- Timeout or fail: `Ice` or `HelloWait` → `IceFailed`. Then `Relayed` if a
  graph path exists, otherwise `Unreachable`.
- Direct channel close: `Direct` → `IceFailed`, then `Relayed` or
  `Unreachable`. Retry ICE after `ICE_RETRY_MS`.
- Graph gains a path: `Unreachable` → `Relayed`.
- Graph loses the last path: `Relayed` → `Unreachable`.
- ICE retry succeeds: `Relayed` → `Direct`. Stop message-relaying to that
  peer.

The layer above may send `AppPayload` only to `Direct` or `Relayed` peers.

## Failure cases

**Room full.** Server sends `JoinReject { ROOM_FULL }` and closes. The joiner
does not start ICE.

**Duplicate peer id.** Server sends `JoinReject { DUPLICATE_PEER }` and closes.
A reconnecting player must wait until the server has removed the old WebSocket
from the room.

**Bad key.** Server sends `JoinReject { BAD_KEY }` and closes.

**Hello mismatch.** Wrong version, key, expected id, or fingerprint: close the
peer connection. The pair becomes `IceFailed`, then `Relayed` or
`Unreachable`.

**ICE timeout.** No usable Direct link within `ICE_TIMEOUT_MS`: close any
half-open connection. Same `IceFailed` follow-up as Hello mismatch.

**Roster lie.** A rostered id that never completes Hello is not Direct. Gossip
and the graph decide relay reachability. The client may still attempt ICE
toward a rostered id while signaling is up.

**Signal to a missing peer.** The server drops `Signal` whose `to` is not in
the room. The sender's `ICE_TIMEOUT_MS` then fires.
