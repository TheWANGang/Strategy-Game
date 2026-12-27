# ICE relay

How a connected peer forwards SDP and ICE so two other peers can try a direct
handshake. This is signaling relay. It is not TURN, and it does not carry
gameplay. After the handshake, bytes use Direct `sg` or
[message relay](relay.md).

## When to use it

When starting ICE toward peer C:

1. If the signaling WebSocket is open and C is on the latest `PeerList`, send
   the handshake as `Dial` / `AcceptDial` / `IceCandidate` / `Finish` through
   the server.
2. Otherwise, if the local graph has a path to C, send ICE via `IceRelay`.
3. Otherwise stay `Signaling` until a peer list, a gossip path, or
   `ICE_TIMEOUT_MS`. On timeout the attempt is `IceFailed`.

Use one setup path per handshake attempt. If signaling is available, do not
also send the same SDP or candidates as `IceRelay`. A direct upgrade is still
only one WebRTC session: ICE gathers candidates and selects the best working
candidate pair.

The setup path and application route are independent. If C is currently
reachable through `MsgRelay`, keep using that route while the direct ICE and
`Hello` handshake runs. Switch to Direct only after `Hello` succeeds; on
failure, retain the relay route and retry after `ICE_RETRY_MS`. A rejoining
client starts its own attempt immediately, and an incoming offer is accepted
even while the normal retry backoff is active. If signaling drops
mid-handshake, the attempt may fail; the later retry can use `IceRelay` if a
graph path remains.

ICE itself still gathers only host and srflx candidates. Relaying SDP does
not create a packet path between A and C. If those candidates cannot connect,
the pair fails ICE even though the handshake messages arrived.

## IceRelay

```
IceRelay {
  origin  // peer that created the inner ICE message
  dest    // peer that must apply it
  ttl
  ice     // offer, answer, or candidate
}
```

The origin sets `ttl = ICE_RELAY_TTL`.

On each hop the outer `Envelope` is:

- `from`: this hop's peer id
- `to`: the next hop's peer id
- `msg_id`: a new id for this hop
- `body`: the `IceRelay` (origin and dest unchanged)

Hop-level `msg_id` deduplicates on each `sg` link as in [wire.md](wire.md).
In addition, each peer remembers `(origin, dest, serialized ice)` for
`SEEN_CACHE_MS` and drops a repeat. That stops a handshake message from
circling if the graph changes while it is in flight.

## Hop rules

A peer that receives `IceRelay` on a Direct `sg` link:

1. Drop if `origin` or `dest` is not 32 bytes, or `ice` is unset.
2. If `dest` is the local peer: apply `ice` to the `RTCPeerConnection` for
   `origin`, creating that connection if needed. Do not forward. The offerer
   rule still uses peer id order of `origin` and `dest`.
3. Else if `ttl <= 1`: drop.
4. Else if this `(origin, dest, ice)` was already seen: drop.
5. Else decrement `ttl` and forward to the next hop on the shortest graph
   path to `dest`. If there is no path, drop.
6. Never send the relay back out the channel it arrived on.

Do not flood ICE to every neighbor. Forward on the directed shortest path
only. One hop (A—B—C) is the common case.

When the local peer is `dest` and the inner body is an offer, it becomes the
answerer if its id is larger than `origin`, which it will be if the offerer
rule was followed. If an offer arrives from a peer that should have answered,
ignore the offer.

Candidates may arrive before the offer. Buffer candidates for `origin` until
the remote description is set, then add them. Drop the buffer if
`ICE_TIMEOUT_MS` expires.

## Sequence: A connects to C through B

A and C have no Direct link. A is Direct to B, B is Direct to C. A's
signaling channel is down. A's peer id is smaller than C's, so A offers.

```mermaid
sequenceDiagram
  participant A
  participant B
  participant C
  A->>B: IceRelay origin A dest C offer ttl 3
  B->>C: IceRelay origin A dest C offer ttl 2
  C->>B: IceRelay origin C dest A answer ttl 3
  B->>A: IceRelay origin C dest A answer ttl 2
  A->>B: IceRelay origin A dest C candidate ttl 3
  B->>C: IceRelay origin A dest C candidate ttl 2
  C->>B: IceRelay origin C dest A candidate ttl 3
  B->>A: IceRelay origin C dest A candidate ttl 2
  Note over A,C: ICE uses host and srflx only
  A->>C: sg opens, Hello both ways
```

Steps:

1. A creates `RTCPeerConnection` for C, creates `sg`, creates an offer, and
   sends `IceRelay { origin: A, dest: C, offer }` to B.
2. B forwards to C with `ttl` 2.
3. C applies the offer, creates an answer, and sends
   `IceRelay { origin: C, dest: A, answer }` to B.
4. B forwards to A.
5. Both sides trickle candidates inside `IceRelay` along the same path.
6. If host or srflx ICE succeeds, `sg` opens and both sides run `Hello` as in
   [connect.md](connect.md). Gossip then proceeds on the new Direct link.
7. If ICE or Hello fails, both sides mark `IceFailed`. If the graph path
   remains, the pair becomes `Relayed`.

B does not open a peer connection to C on A's behalf. B only forwards
`IceRelay` bodies.

## TTL

`ICE_RELAY_TTL` is 3, so a handshake can cross two relays (A—B—D—C) and still
arrive. A table of at most `MAX_PEERS` does not need a longer handshake path
in the common case. If the shortest path is longer than the TTL allows, the
handshake fails and the pair falls back to `Relayed` if a graph path exists
for `MsgRelay` (message relay starts with a larger TTL).

## What ICE relay does not do

- It does not forward application payloads.
- It does not run after the pair is Direct.
- It does not replace STUN.
- It does not help a peer that has zero Direct links, because that peer has
  no `sg` on which to send `IceRelay`.
