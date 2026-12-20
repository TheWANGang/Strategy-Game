# Transport: WebRTC mesh

How bytes move between peers. Message meaning lives in [wire.md](wire.md). Join
and `Hello` live in [connect.md](connect.md).

## Full mesh

Each seated player opens one WebRTC `RTCPeerConnection` toward every other
seated player they can reach. On a table of `N` players a fully connected peer
holds `N - 1` connections.

The mesh carries two kinds of traffic on the same connections:

- **Control:** `Hello`, gossip, ICE relay, message relay
- **Application:** opaque `AppPayload` bytes from the layer above

Partial meshes are allowed. If A has `sg` to B and B has `sg` to C, but A and C
failed ICE, A and C are still logically connected through B. See
[relay.md](relay.md).

The native client is the current playable target. The protocol uses standard
WebRTC (`RTCPeerConnection`, data channels, ICE, DTLS) so a later web peer can
speak the same messages.

## ICE and STUN

Each peer connection is created with:

- `iceServers`: one or more configured STUN URLs
- no TURN URLs
- `iceTransportPolicy`: `all`

ICE gathers **host** candidates (local interfaces) and **server-reflexive**
candidates (the public mapping reported by STUN). Relay candidates are unused
because no TURN server is configured.

STUN only answers "what public address did you see for me?" It carries no game
traffic and no handshake traffic after the mapping is learned.

Trickle ICE is required. A peer sends each local candidate as soon as it is
gathered, then sends an end-of-candidates marker (`IceCandidate` with
`end_of_candidates = true` and an empty `candidate`). The remote peer adds
candidates as they arrive.

A pair that cannot form a host or srflx path fails ICE. There is no TURN
fallback. The pair then uses [ICE relay](ice-relay.md) only for the handshake
attempt itself if a path exists, and [message relay](relay.md) for application
bytes if the handshake still fails.

When upgrading an existing relayed route to Direct, ICE negotiation does not
interrupt application traffic: keep sending through `MsgRelay` until both
Hellos succeed on the direct `sg` channel. The direct link is preferred only
after that verification; a failed upgrade leaves the relay route usable.

## Signaling channel

The signaling channel is a WebSocket to the signaling server.

Each binary WebSocket message is exactly one protobuf `Envelope`. There is no
length prefix; the WebSocket frame is the boundary.

Allowed bodies on this channel:

- Client to server: `Advertise`, `ListPeers`, `Dial`, `AcceptDial`,
  `RejectDial`, `IceCandidate`, `Finish`, `HandshakeError`
- Server to client: `AdvertiseOk`, `AdvertiseReject`, `PeerList`, and the
  forwarded dial-path bodies above

`Dial`, `AcceptDial`, `RejectDial`, `IceCandidate`, `Finish`, and
`HandshakeError` are unicast to `Envelope.to`. The server keeps only a live
map of room id to currently advertised peers. It does not store offers,
answers, or candidates.

The signaling channel must not carry `Hello`, `PeerAnnounce`, `PeerGone`,
`IceRelay`, `MsgRelay`, or `AppPayload`. The server drops those bodies if it
receives them.

Gameplay never uses this channel. After the mesh is up, a peer keeps
advertising so it stays listed and later peers can dial through the server.
If the WebSocket closes, existing `sg` links stay up. See
[connect.md](connect.md) and [ice-relay.md](ice-relay.md).

The server contract is in [connect.md](connect.md).

## Mesh data channel

The offerer creates the data channel **before** `createOffer`, so the SDP
includes it:

- label: `sg`
- `ordered`: `true`
- reliable: leave `maxRetransmits` and `maxPacketLifeTime` unset

The answerer does not create a channel. It accepts the remote channel and
requires the label `sg`. Any other label is ignored and the connection is
closed.

One `sg` channel carries every mesh `Envelope`. The receiver demultiplexes on
`Envelope.body`. This spec defines no second data channel.

Each data-channel message is one mesh frame:

```
u32 big-endian length || protobuf Envelope bytes
```

`length` is the protobuf size. The whole message, including the 4-byte prefix,
must be at most `MAX_FRAME_BYTES`. Details are in [wire.md](wire.md).

### What rides `sg`

Hop-by-hop on a direct `sg` link (never wrapped in `MsgRelay`):

- `Hello`
- `PeerAnnounce`
- `PeerGone`
- `IceRelay`
- `MsgRelay`

End-to-end application bytes:

- `AppPayload` on the destination's direct `sg`, when the pair is `Direct`
- the same `AppPayload` envelope bytes inside `MsgRelay`, when the pair is
  `Relayed`

Bare `IceOffer` / `IceAnswer` do not travel on `sg` for the connection that
carries them. A first handshake uses `Dial` on the server or `IceRelay` on an
already-open `sg`. Signaling `IceCandidate` is a trickle candidate on an
accepted dial. An open `sg` never negotiates its own SDP.

## When a connection is usable

A remote peer is **Direct** only when all of the following are true:

1. ICE connection state is connected or completed
2. the `sg` data channel is open
3. both sides have sent and accepted `Hello`

Until then that direct channel is not used for gossip, relay, or `AppPayload`.
The only mesh body allowed before `Hello` succeeds is `Hello` itself. If a
separate graph path already reaches the peer, application traffic continues
over that relay while the direct channel is being established.

`ICE_TIMEOUT_MS` runs from the local offer or answer start. If the three
conditions above are not all true when it expires, the attempt is `IceFailed`.

`HELLO_TIMEOUT_MS` runs from `sg` open. If a valid remote `Hello` has not
arrived, the peer closes the connection.

## What the transport delivers upward

The layer above the transport sends and receives opaque bytes addressed to a
peer id.

- Send is allowed only when the destination is `Direct` or `Relayed`.
- On receive, the transport delivers `(from_peer_id, payload_bytes)`.
- For a direct receive, `from_peer_id` is the Hello-bound peer on that `sg`.
- For a relayed receive, `from_peer_id` is `MsgRelay.origin`, after the local
  peer has confirmed it is `MsgRelay.dest`.

The transport does not interpret `AppPayload.payload`. Encoding of game or lobby
messages is a higher layer.

## Failure reporting

The transport reports to the layer above:

- peer became `Direct`
- peer became `Relayed`
- peer became `Unreachable`
- signed topology snapshot changed or became stale
- send failed because the destination is `Unreachable`
- local signaling join was rejected

It does not report STUN mappings or raw ICE candidate lists.
