# Wire format

All signaling and mesh messages use protobuf3, package `sg.net.v1`. The schema
is [proto/sg/net/v1/transport.proto](proto/sg/net/v1/transport.proto).

Channel rules (which body may appear where) are in [transport.md](transport.md).

## Framing

### Signaling (WebSocket)

One binary WebSocket message is one `Envelope`. There is no length prefix. A
text frame is a protocol error: close the WebSocket.

The encoded `Envelope` must be at most `MAX_FRAME_BYTES` bytes.

### Mesh (`sg` data channel)

One data-channel message is one frame:

```
0               4                              4+length
+---------------+--------------------------------+
| length (u32be)| Envelope protobuf              |
+---------------+--------------------------------+
```

- `length` is the protobuf byte count, not including the prefix.
- The data-channel message size must equal `4 + length`.
- `4 + length` must be `<= MAX_FRAME_BYTES`.
- `length == 0` is invalid.

WebRTC data channels preserve message boundaries, so a receiver never
reassembles a frame across messages. The prefix still lets the receiver reject
truncation and oversize frames before protobuf decode.

## Envelope

| Field | Type | Rule |
|-------|------|------|
| `version` | uint32 | Must equal `PROTOCOL_VERSION` |
| `from` | bytes | Sender peer id. Empty only on server-originated `AdvertiseOk`, `AdvertiseReject`, and `PeerList` |
| `to` | bytes | Unicast destination. Empty when the signaling server is the destination |
| `msg_id` | uint64 | Unique per sender. Zero is allowed if the sender never reuses it |
| `signature` | bytes | 64-byte Ed25519 signature on mesh `AppPayload` and `MsgRelay`; empty otherwise |
| `body` | oneof | Exactly one body must be set |

On a Direct `sg` channel, `from` must equal the peer id accepted in `Hello`.
A mismatch closes the channel. During `HelloWait`, the only accepted body is
`Hello`, and `Hello.peer_id` is the expected id (see [connect.md](connect.md)).

`to` on a mesh hop is the next-hop peer id. For `IceRelay` and `MsgRelay`, the
end-to-end destination is inside the body (`dest`), which may differ from
`Envelope.to`.

## Message signatures

Direct mesh `AppPayload` envelopes and every outer `MsgRelay` envelope require
a 64-byte Ed25519 signature. Sign the byte sequence
`sg.net.v1.mesh-envelope.signature\0` followed by the canonical protobuf
encoding of the `Envelope` with `signature` omitted. The 4-byte mesh frame
length prefix is not signed. The `from`, `to`, `msg_id`, version, and complete
body are authenticated.

Verify a direct `AppPayload` against the public key in `Envelope.from` and
require `Envelope.to` to be the receiving peer. Verify a received `MsgRelay`
against the direct neighbor in its outer `Envelope.from` and require `to` to be
the receiving hop. When forwarding, a peer updates the outer route, TTL, and
message id, then signs that new outer envelope. The origin-signed inner
`AppPayload` envelope remains byte-for-byte unchanged and is verified by the
destination against `MsgRelay.origin` before delivery. Signatures do not cover
signaling or other mesh control messages. `PeerAnnounce` and `PeerGone` carry
separate origin signatures over their canonical protobuf bodies (with the
signature field omitted), prefixed by
`sg.net.v1.topology-announce.signature\0` and
`sg.net.v1.topology-gone.signature\0`, respectively. These signatures do not
include the hop-specific outer `Envelope`, so intermediaries can forward the
origin's claim without being able to modify it.

## Bodies

### Signaling

**`Advertise`** — first client message after the WebSocket opens, then every
`SIGNALING_ADVERTISE_MS`.

- `room_id`: shared room secret
- `peer_id`, `public_key`: both 32 bytes and equal

**`AdvertiseOk`** — server reply to the first successful `Advertise`.

**`AdvertiseReject`** — server reply, then the server closes the WebSocket.

- `ADVERTISE_REJECT_ROOM_FULL`
- `ADVERTISE_REJECT_DUPLICATE_PEER`
- `ADVERTISE_REJECT_BAD_KEY`
- `ADVERTISE_REJECT_UNKNOWN`

**`ListPeers`** — client asks for live members of `room_id`.

**`PeerList`** — server reply. `peers` is the live membership excluding the
requester. The server does not push membership changes.

**`Dial`** — unicast offer. The dialer is the offerer. `Envelope.to` is the
remote peer.

**`AcceptDial`** — callee accepts and returns the SDP answer.

**`RejectDial`** — callee refuses the dial.

**`IceCandidate`** — trickle candidate on an accepted dial.

**`Finish`** — end of candidates for this handshake.

**`HandshakeError`** — the sender aborted or failed the handshake.

### Mesh control

**`Hello`** — first body on `sg`. See [connect.md](connect.md).

**`PeerAnnounce`** — origin id/key, random process incarnation, monotonic
revision, the origin's Hello-complete direct neighbors, its currently
reachable peers, and its origin signature. The full snapshot replaces the
origin's previous snapshot when its version is newer. See [gossip.md](gossip.md).

**`PeerGone`** — a versioned, origin-signed claim that the origin no longer has
a Hello-complete link to `subject_id`. This is not a claim that the subject
left the game.

**`IceOffer` / `IceAnswer`** — SDP blob in `sdp`. Used inside `Dial`,
`AcceptDial`, or `IceRelay`.

**`IceCandidate`** — trickle candidate on signaling or inside `IceRelay`. On
the mesh relay path, `end_of_candidates` true means `candidate` is empty and
the other fields are ignored. On signaling, end of candidates is `Finish`.

**`IceRelay`** — mesh-carried handshake. See [ice-relay.md](ice-relay.md).

**`MsgRelay`** — mesh-carried application bytes. `payload` is the protobuf
encoding of the `AppPayload` `Envelope` the origin would have sent on a direct
channel. See [relay.md](relay.md).

**`AppPayload`** — opaque `payload` for the layer above. This spec does not
define those bytes.

## Decode rules

Apply in order. "Close" means close the WebSocket or the `sg` channel that
delivered the frame.

1. Mesh frame longer than `MAX_FRAME_BYTES`, truncated, or with a length
   mismatch: close.
2. Signaling WebSocket message longer than `MAX_FRAME_BYTES`, or a text frame:
   close.
3. Protobuf decode failure, or `body` unset: close.
4. `version != PROTOCOL_VERSION`: close.
5. Unknown `body` field number (future arm): drop the message, keep the
   channel.
6. Duplicate `msg_id` from the same `from` inside `SEEN_CACHE_MS`: drop.
   When a fresh ICE offer is accepted, the client clears that peer's cached
   hop ids because a restarted client may begin its message ids again.
   Server-originated messages with empty `from` are not deduplicated this way.
7. Mesh body other than `Hello` before Hello succeeds: drop.
8. `IceRelay` or `MsgRelay` whose `origin` is not 32 bytes: drop.
9. `AdvertiseOk`, `AdvertiseReject`, `PeerList` with non-empty `from`: drop.
   The client accepts those bodies only on the signaling channel.
10. Mesh `from` after Hello that does not match the Hello peer id: close.
11. A mesh `AppPayload` or `MsgRelay` with a missing, wrong-sized, or invalid
    hop signature: close the delivering `sg` channel. A `MsgRelay` whose inner
    origin signature is invalid is dropped without delivering the payload.
12. A topology claim with an invalid origin signature, malformed identity,
    duplicate revision, stale revision, or retired incarnation: drop the
    claim; do not close the delivering `sg` channel.

Drop means ignore this message and keep the channel. Close is reserved for
framing, version, decode, and identity mismatch on a live channel.

## Size

`AppPayload.payload` must leave room for the `Envelope` wrapper and, when
relaying, the origin signature, `MsgRelay` wrapper, per-hop signature, and
outer mesh `Envelope`. An
implementation must reject an upward send whose encoded direct frame would
exceed `MAX_FRAME_BYTES`, and must also reject a send whose encoded `MsgRelay`
frame would exceed that limit, so a payload that fits direct also fits the
relay path used for the same table.

## Worked examples

Peer ids below are written as short labels. On the wire they are 32 raw bytes.
SDP is abbreviated.

### Advertise and list

Client J opens the WebSocket and sends:

```
Envelope {
  version: 1
  from: J
  to: (empty)
  msg_id: 1
  advertise: {
    room_id: "table-7"
    peer_id: J
    public_key: J
  }
}
```

Server replies:

```
Envelope {
  version: 1
  from: (empty)
  to: J
  msg_id: 1
  advertise_ok: { room_id: "table-7" }
}
```

J then sends `ListPeers`. The server replies with `PeerList` of live peers
other than J. J repeats `Advertise` every `SIGNALING_ADVERTISE_MS`.

### Hello

After `sg` opens, J sends:

```
Envelope {
  version: 1
  from: J
  to: P
  msg_id: 2
  hello: {
    peer_id: J
    public_key: J
    protocol_version: 1
    dtls_fingerprint: "sha-256 AA:BB:..."
  }
}
```

P sends the same shape with P's id and fingerprint. Each side checks the
fingerprint against the remote DTLS certificate on this connection.

### Gossip

After Hello, J announces itself to P:

```
Envelope {
  version: 1
  from: J
  to: P
  msg_id: 3
  peer_announce: { subject_id: J, subject_key: J, neighbors: [ P ] }
}
```

If J is also Direct to Q, a later announce lists `neighbors: [ P, Q ]`.

### ICE relay

A wants a handshake with C. A is Direct to B, B is Direct to C, and A's
signaling channel is down. A is the offerer (A's id is smaller than C's).

A sends to B:

```
Envelope {
  version: 1
  from: A
  to: B
  msg_id: 10
  ice_relay: {
    origin: A
    dest: C
    ttl: 3
    offer: { sdp: "v=0 ..." }
  }
}
```

B decrements TTL and forwards to C:

```
Envelope {
  version: 1
  from: B
  to: C
  msg_id: 44
  ice_relay: {
    origin: A
    dest: C
    ttl: 2
    offer: { sdp: "v=0 ..." }
  }
}
```

C applies the offer to a new `RTCPeerConnection` for origin A and answers with
`IceRelay` toward A. Candidates trickle the same way.

### Message relay

A and C failed ICE. A is Direct to B, B is Direct to C. A sends application
bytes to C.

A first builds the direct envelope it would have sent:

```
inner = Envelope {
  version: 1
  from: A
  to: C
  msg_id: 20
  app_payload: { payload: <opaque bytes> }
}
```

A then wraps it:

```
Envelope {
  version: 1
  from: A
  to: B
  msg_id: 21
  msg_relay: {
    origin: A
    dest: C
    ttl: 8
    payload: protobuf(inner)
  }
}
```

B forwards to C with `ttl: 7` and a new hop `msg_id`. C sees `dest == C`,
decodes `payload` as an `Envelope` with `app_payload`, and delivers the opaque
bytes upward as from A.
