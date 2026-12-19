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
| `from` | bytes | Sender peer id. Empty only on server-originated `JoinOk`, `JoinReject`, and `Roster` |
| `to` | bytes | Unicast destination. Empty when the signaling server is the destination |
| `msg_id` | uint64 | Unique per sender. Zero is allowed if the sender never reuses it |
| `body` | oneof | Exactly one body must be set |

On a Direct `sg` channel, `from` must equal the peer id accepted in `Hello`.
A mismatch closes the channel. During `HelloWait`, the only accepted body is
`Hello`, and `Hello.peer_id` is the expected id (see [connect.md](connect.md)).

`to` on a mesh hop is the next-hop peer id. For `IceRelay` and `MsgRelay`, the
end-to-end destination is inside the body (`dest`), which may differ from
`Envelope.to`.

## Bodies

### Signaling

**`Join`** — first client message after the WebSocket opens.

- `room_id`: shared room secret
- `peer_id`, `public_key`: both 32 bytes and equal

**`JoinOk`** — server reply. `peers` is the current membership excluding the
joiner.

**`JoinReject`** — server reply, then the server closes the WebSocket.

- `JOIN_REJECT_ROOM_FULL`
- `JOIN_REJECT_DUPLICATE_PEER`
- `JOIN_REJECT_BAD_KEY`
- `JOIN_REJECT_UNKNOWN`

**`Roster`** — full current signaling membership, including the recipient. Sent
after a successful join and whenever membership changes.

**`Leave`** — client asks to leave `room_id`. Closing the WebSocket has the
same effect.

**`Signal`** — unicast ICE. `Envelope.to` is the remote peer. Inner `ice` is
exactly one of `IceOffer`, `IceAnswer`, `IceCandidate`.

### Mesh control

**`Hello`** — first body on `sg`. See [connect.md](connect.md).

**`PeerAnnounce`** — subject id, subject key, and that subject's current
Hello-complete neighbors. See [gossip.md](gossip.md).

**`PeerGone`** — the sender no longer has a Hello-complete link to
`subject_id`. This is not a claim that the subject left the game.

**`IceOffer` / `IceAnswer`** — SDP blob in `sdp`. Used inside `Signal` or
`IceRelay`.

**`IceCandidate`** — trickle candidate. When `end_of_candidates` is true,
`candidate` is empty and the other fields are ignored.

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
   Server-originated messages with empty `from` are not deduplicated this way.
7. Mesh body other than `Hello` before Hello succeeds: drop.
8. `IceRelay` or `MsgRelay` whose `origin` is not 32 bytes: drop.
9. `JoinOk`, `JoinReject`, `Roster` with non-empty `from`: drop. The client
   accepts those bodies only on the signaling channel.
10. Mesh `from` after Hello that does not match the Hello peer id: close.

Drop means ignore this message and keep the channel. Close is reserved for
framing, version, decode, and identity mismatch on a live channel.

## Size

`AppPayload.payload` must leave room for the `Envelope` wrapper and, when
relaying, the `MsgRelay` wrapper and the outer mesh `Envelope`. An
implementation must reject an upward send whose encoded direct frame would
exceed `MAX_FRAME_BYTES`, and must also reject a send whose encoded `MsgRelay`
frame would exceed that limit, so a payload that fits direct also fits the
relay path used for the same table.

## Worked examples

Peer ids below are written as short labels. On the wire they are 32 raw bytes.
SDP is abbreviated.

### Join

Client J opens the WebSocket and sends:

```
Envelope {
  version: 1
  from: J
  to: (empty)
  msg_id: 1
  join: { room_id: "table-7", peer_id: J, public_key: J }
}
```

Server replies:

```
Envelope {
  version: 1
  from: (empty)
  to: J
  msg_id: 1
  join_ok: { room_id: "table-7", peers: [ { peer_id: P, public_key: P } ] }
}
```

Server then broadcasts `Roster` to the room, including J and P.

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
