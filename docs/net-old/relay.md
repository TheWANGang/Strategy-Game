# Message relay

How application bytes reach a peer when direct ICE failed, using other mesh
members as hops. Handshake relay is [ice-relay.md](ice-relay.md). States are
in [connect.md](connect.md).

## Direct, Relayed, Unreachable

For each remote peer id:

- **`Direct`:** Hello-complete `sg` exists. Send `AppPayload` on that channel.
- **`Relayed`:** no Direct link, but the gossip graph has a path of Direct
  links. Send `MsgRelay`.
- **`Unreachable`:** no Direct link and no graph path. The send fails.

The layer above may send only to `Direct` or `Relayed` peers. During `Ice` or
`HelloWait` the transport does not accept an application send to that peer.

Direct always wins. When a pair becomes `Direct`, stop originating `MsgRelay`
to that peer.

## Sending

When the local peer sends opaque bytes to dest:

1. If dest is `Direct`, send:

   ```
   Envelope { from: me, to: dest, app_payload: { payload }, signature: sign(me) }
   ```

   on that `sg`. Do not wrap.

2. If dest is `Relayed`, first build that same `AppPayload` envelope as if
   the channel were Direct (`from: me`, `to: dest`). Then send to the next
   hop:

   ```
   Envelope {
     from: me
     to: next_hop
     msg_relay: {
       origin: me
       dest: dest
       ttl: MSG_RELAY_TTL
       payload: protobuf(origin-signed AppPayload envelope)
     }
     signature: sign(me, this hop's outer envelope)
   }
   ```

3. If dest is `Unreachable`, fail the send to the layer above.

The next hop is the first peer on the shortest graph path to dest. Ties go to
the lexicographically smaller peer id, matching [gossip.md](gossip.md).

## Hop rules

A peer that receives `MsgRelay` on a Direct `sg` link:

1. Verify the outer envelope signature against the direct peer in
   `Envelope.from`; an invalid or missing signature closes that direct link.
2. Drop if `origin` or `dest` is not 32 bytes.
3. If `dest` is the local peer: decode `payload` as an `Envelope`. Require
   `version == PROTOCOL_VERSION`, `from == origin`, `to == dest`, body
   `AppPayload`, and a valid origin signature. Deliver
   `AppPayload.payload` upward as from `origin`. Do not forward. Invalid inner
   messages are dropped.
4. Else if `ttl <= 1`: drop.
5. Else if dest is unknown to the local graph: drop.
6. Else if this `(origin, dest, inner Envelope msg_id)` was already seen
   inside `SEEN_CACHE_MS`: drop.
7. Else decrement `ttl` and forward to the next hop toward dest. Set outer
   `from` to self, outer `to` to the next hop, and a new outer `msg_id`.
   Preserve the inner payload byte-for-byte and sign the new outer envelope
   with this hop's key.
8. Never send the relay back out the channel it arrived on.

The signature input is the domain-separated canonical `Envelope` encoding
with its `signature` field omitted; see [wire.md](wire.md#message-signatures).

Relays treat `payload` as opaque. They may decode the inner envelope only
far enough to read `msg_id` for the seen-cache, or they may hash `payload`
instead. They do not interpret `AppPayload.payload`.

## Sequence: A sends to C through B

A and C failed ICE. A is Direct to B. B is Direct to C. C is `Relayed` at A.

```mermaid
sequenceDiagram
  participant AppA as A upper layer
  participant A
  participant B
  participant C
  participant AppC as C upper layer
  AppA->>A: send bytes to C
  A->>B: MsgRelay origin A dest C ttl 8
  B->>C: MsgRelay origin A dest C ttl 7
  C->>AppC: deliver bytes from A
```

1. A's upper layer sends bytes addressed to C.
2. A signs the `AppPayload` envelope from A to C, then wraps it in a
   `MsgRelay` with `ttl` 8 and signs that outer envelope for next hop B.
3. B verifies A's hop signature, decrements TTL, forwards to C, and signs the
   updated outer envelope as B.
4. C verifies B's hop signature and A's inner signature, then delivers the
   opaque bytes to C's upper layer as from A.

The reverse direction is the same: C wraps for dest A, B forwards.

## Switching back to Direct

While a peer is `Relayed`, retry Direct ICE every `ICE_RETRY_MS`, using
signaling if it is up, otherwise [IceRelay](ice-relay.md). If the retry
reaches Hello, the state becomes `Direct` and new sends go on `sg` unwrapped.

In-flight `MsgRelay` messages may still arrive after the Direct link opens.
The transport may deliver the same application bytes twice: once relayed and
once direct. Deduplication of game messages is a higher-layer job, using ids
inside `AppPayload.payload`. This spec deduplicates only mesh `msg_id` values
hop by hop.

## TTL and loops

`MSG_RELAY_TTL` starts at 8, which covers any simple path on a table of
`MAX_PEERS`. Each hop decrements TTL. A message that cannot reach dest before
TTL hits 1 is dropped. The seen-cache and the "never return on the arrival
channel" rule stop loops if the graph is briefly inconsistent.

## Hostile NATs

STUN lets many NAT pairs open a direct host or srflx path. Some pairs still
fail: both sides behind symmetric NAT, or a firewall that drops the probes.

Without TURN, those two peers cannot send packets to each other. They can
still play if each has a Direct link to some third peer (or a chain of such
peers). Application bytes then hop on `MsgRelay`. Relays see only opaque
payload bytes.

Example: A and C both fail ICE with each other. A is Direct to B. C is Direct
to B. A and C become `Relayed` and exchange `AppPayload` through B.

## Limitation

A peer that ICE-fails to **every** other peer has no Direct `sg` link. It
cannot send `MsgRelay`, because relay rides on Direct links. Gossip cannot
reach it. ICE relay cannot reach it. Without TURN, that peer is unreachable
and cannot join the mesh.

Peer relay repairs a hole in the mesh. It does not replace a first successful
ICE connection to at least one member.

## What message relay does not do

- It does not carry `Hello`, gossip, or `IceRelay`.
- It does not send through the signaling server.
- It does not encrypt `AppPayload`. Confidentiality of game bytes is a later
  layer. Relays already cannot read DTLS on someone else's Direct link; they
  do see the `MsgRelay.payload` bytes they forward.
