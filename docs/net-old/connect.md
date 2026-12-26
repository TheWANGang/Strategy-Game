# Initial connections

How a player advertises into a room, how the first WebRTC links are opened,
and how `Hello` binds a key to a DTLS session. Framing is in [wire.md](wire.md).
Handshake path choice when the signaling channel is down is in
[ice-relay.md](ice-relay.md).

## Signaling server

Prototype auth: `room_id` is a shared secret exchanged out of band. There are
no accounts.

The server is untrusted. It can delay, drop, or lie about the peer list.
Listed membership is advisory until `Hello` succeeds on `sg`. DTLS protects
mesh bytes from the server. The server never sees `AppPayload`.

The server keeps only a live map of `room_id` to currently advertised peers.
It does not store handshake state, SDP, or candidates. The server does not
choose the offerer. Clients coordinate offers using their join state and peer
id order.

### Duties

1. Accept a WebSocket. The first message must be `Advertise`. Any other first
   body: close.
2. Reject the first `Advertise` with `AdvertiseReject` and close when:
   - `peer_id` or `public_key` is not 32 bytes, or they differ: `BAD_KEY`
   - the room already has `MAX_PEERS` members: `ROOM_FULL`
   - `peer_id` is already live in the room on another socket: `DUPLICATE_PEER`
   - anything else the server cannot accept: `UNKNOWN`
3. On success, send `AdvertiseOk`. Later `Advertise` messages from the same
   socket refresh `last_seen`.
4. Drop a peer when the WebSocket closes or `SIGNALING_PEER_TTL_MS` passes
   with no `Advertise`. Drop an empty room.
5. Reply to `ListPeers` with `PeerList` of live members excluding the
   requester. Do not push membership changes.
6. Forward `Dial`, `AcceptDial`, `RejectDial`, `IceCandidate`, `Finish`, and
   `HandshakeError` only to `Envelope.to`, and only if that peer is live in
   the same room as `Envelope.from`. Do not broadcast SDP. Do not rewrite SDP.
   Do not keep SDP after forwarding.
7. Drop any other body from a client.

The server does not carry `MsgRelay` or `AppPayload`.

## Join sequence

Joiner J and seated peer P:

1. J opens the signaling WebSocket and sends `Advertise` with `room_id`, J's
   peer id, and J's public key.
2. The server sends `AdvertiseOk`. J sends `ListPeers` and receives `PeerList`
   listing P (and any other live peers).
3. During initial join, J offers to every listed peer, regardless of peer-id
   order. If both sides offer at once, the smaller peer id's offer wins.
4. The offerer creates an `RTCPeerConnection` with the configured STUN servers,
   creates the `sg` data channel, calls `createOffer`, then
   `setLocalDescription`. The offerer sends `Dial { offer }` with `to` set to
   the remote peer, then trickles `IceCandidate` as candidates appear, then
   `Finish`.
5. The answerer may `RejectDial`. Otherwise it applies the remote offer,
   creates an answer, sends `AcceptDial { answer }`, and trickles its own
   candidates and `Finish`. The answerer does not create the data channel. It
   waits for the remote channel and requires label `sg`.
6. The server unicasts each dial-path message to `Envelope.to`.
7. When `sg` opens, both sides send `Hello` and wait for the remote `Hello`
   (`HELLO_TIMEOUT_MS`).
8. On Hello success the link is `Direct`. Both sides start gossip on that link
   ([gossip.md](gossip.md)).
9. Repeat for every other listed peer. A partial mesh is allowed: J can still
   reach a peer it cannot ICE if some Direct path exists ([relay.md](relay.md)).
10. If ICE or Hello fails for a pair, both sides mark that pair `IceFailed`,
    may send `HandshakeError`, and consult the neighbor graph for a relay path.
11. J repeats `Advertise` every `SIGNALING_ADVERTISE_MS` and polls `ListPeers`
    every `SIGNALING_LIST_MS`.

### Reconnects

A restarted client keeps the same peer id. It lists the room and immediately
starts a new connection attempt to each listed peer; it does not need to tell
other clients that its process changed. This lets a rejoining peer initiate
even when its id would normally make it the answerer.

An incoming offer for a peer id that already has a link replaces that old link.
The new link is not considered Direct until both sides complete `Hello`.
Incoming offers are accepted even while the normal `ICE_RETRY_MS` backoff is
active, so a reconnect does not wait for that timer. The server still rejects
a duplicate peer id while its old signaling socket is live.

If a usable graph route exists, the peer remains `Relayed` while a direct
connection is negotiated; application bytes continue over `MsgRelay`.

While the signaling WebSocket is open and the remote peer is on the latest
`PeerList`, handshake ICE uses the dial messages. If the WebSocket is closed,
handshake ICE uses [IceRelay](ice-relay.md) when the local graph has a path.

### Offerer and glare

A newly joined client offers to each peer in its first `PeerList`, even when
its id is larger. If both sides offer simultaneously, the smaller-id offer
wins: the smaller peer ignores the competing offer, and the larger peer
switches to answering it. After initial join, ordinary retries use the
smaller-id peer as offerer.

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
- `peer_id` equals the id expected from the signaling peer list or from gossip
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
| `Signaling` | On the peer list or gossip; handshake not started |
| `Ice` | Offer/answer in flight |
| `HelloWait` | `sg` open; Hello incomplete |
| `Direct` | Hello complete |
| `IceFailed` | ICE or Hello timed out or failed |
| `Relayed` | Not Direct, but the neighbor graph has a path |
| `Unreachable` | Not Direct and no path |

```mermaid
stateDiagram-v2
  [*] --> Unknown
  Unknown --> Signaling: peer list or gossip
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

- Peer list or `PeerAnnounce` of a new id: `Unknown` → `Signaling`, then start
  a handshake.
- Handshake start: `Signaling` → `Ice`. Start `ICE_TIMEOUT_MS`.
- `sg` open: `Ice` → `HelloWait`. Start `HELLO_TIMEOUT_MS`.
- Hello ok: `HelloWait` → `Direct`.
- Timeout or fail: `Ice` or `HelloWait` → `IceFailed`. Then `Relayed` if a
  graph path exists, otherwise `Unreachable`.
- Direct channel close: `Direct` → `IceFailed`, then `Relayed` or
  `Unreachable`. Retry ICE after `ICE_RETRY_MS`.
- A new client immediately offers to listed peers. An incoming offer clears
  any retry deadline and replaces a stale link; the new link becomes Direct
  only after Hello succeeds.
- Graph gains a path: `Unreachable` → `Relayed`.
- Graph loses the last path: `Relayed` → `Unreachable`.
- ICE retry succeeds: `Relayed` → `Direct`. Stop message-relaying to that
  peer.

The layer above may send `AppPayload` only to `Direct` or `Relayed` peers.

## Failure cases

**Room full.** Server sends `AdvertiseReject { ROOM_FULL }` and closes. The
joiner does not start ICE.

**Duplicate peer id.** Server sends `AdvertiseReject { DUPLICATE_PEER }` and
closes when the old socket is still live. A reconnecting player must wait
until the server has dropped the old advertisement.

**Bad key.** Server sends `AdvertiseReject { BAD_KEY }` and closes.

**Hello mismatch.** Wrong version, key, expected id, or fingerprint: close the
peer connection. The pair becomes `IceFailed`, then `Relayed` or
`Unreachable`.

**ICE timeout.** No usable Direct link within `ICE_TIMEOUT_MS`: close any
half-open connection. Same `IceFailed` follow-up as Hello mismatch.

**Peer list lie.** A listed id that never completes Hello is not Direct.
Gossip and the graph decide relay reachability. The client may still dial a
listed id while signaling is up.

**Dial to a missing peer.** The server drops a dial-path message whose `to` is
not live in the room. The sender's `ICE_TIMEOUT_MS` then fires.

**Silent peer.** A peer that stops advertising is dropped after
`SIGNALING_PEER_TTL_MS`. Other peers learn that on the next `ListPeers`.
