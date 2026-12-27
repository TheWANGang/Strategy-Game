# Peer gossip

How peers advertise direct links and their local reachability view. The
signaling peer list is not liveness, and topology gossip is not a globally
authoritative map.

The versioned snapshot fields are part of protocol version 1 for this
prototype; clients are expected to upgrade together.

## Peer list versus gossip

The signaling server's `PeerList` answers who currently advertises in this
room. That peer may still fail ICE, or may have closed mesh links while
keeping signaling open.

Each `PeerAnnounce` is an origin-signed, versioned full snapshot containing:

- the origin's Hello-complete direct neighbors
- peers the origin can currently reach through its own topology view
- a random 16-byte process incarnation and monotonically increasing revision

Reachability is the origin's observation, not consensus or proof that a route
will work. Peers may temporarily disagree during partitions or while updates
are in flight.

## Signatures and versions

The origin signs the canonical protobuf body with `signature` cleared,
preceded by the domain string
`sg.net.v1.topology-announce.signature\0`. Forwarders preserve that body and
signature unchanged. `PeerGone` uses the same approach with
`sg.net.v1.topology-gone.signature\0`.

For one incarnation, a receiver accepts only a strictly higher revision.
Duplicate and out-of-order snapshots therefore cannot replace a newer snapshot.
When a different valid incarnation is observed, the previous incarnation is
retired; later messages from already-retired incarnations are ignored. There is
no shared clock or authority that can order an incarnation never previously
observed, so this remains an eventually convergent prototype protocol rather
than consensus.

Snapshots refresh every `GOSSIP_INTERVAL_MS`. A remote snapshot expires after
three gossip intervals (`45,000 ms` with the current constants). Expired
claims remain available to the UI as stale records but no longer contribute
remote edges or routes. A locally Hello-verified Direct link remains active
even if the other peer's topology snapshot expires.

## Local graph

Each peer keeps:

- `direct`: locally Hello-verified links
- the newest accepted topology snapshot for each origin, including its
  incarnation, revision, receive time, and stale state
- `keys`: peer id to public key
- `graph`: an undirected local routing graph

Local `direct` links are authoritative. A remote-to-remote edge is added to the
graph only while both endpoints have fresh snapshots that list each other as
direct neighbors. This reciprocal rule means a newer signed removal on either
side removes an older edge claim rather than allowing a stale positive claim
to keep the route alive.

Reachability reports are displayed as claims and are not themselves used as
direct edges. Routes for `IceRelay` and `MsgRelay` are derived locally from the
fresh direct-edge graph. Equal-length paths prefer the lexicographically
smaller next hop.

## After Hello

When Hello with P succeeds:

1. Add P to local `direct`.
2. Publish a new signed snapshot for self, including current direct neighbors
   and reachable peers.
3. Send P every cached, fresh, origin-signed snapshot.
4. P does the same toward the local peer.

This dump lets a new peer learn existing topology without waiting for the next
gossip interval.

## Direct membership changes

When a direct link is added, immediately publish a full local snapshot.
When a direct link to P closes:

1. Send each remaining Direct peer a signed `PeerGone` from self about P, with
   a higher revision than the prior snapshot.
2. Immediately follow it with a higher-revision full `PeerAnnounce`.

`PeerGone` means only that its origin no longer has a Hello-complete link to
`subject_id`. It does not mean that peer left the game. A receiver applies it
only when its incarnation and revision are newer than the stored origin
snapshot; a delayed removal cannot override a newer snapshot.

## Receiving snapshots

Drop an announce when its origin/key do not match, its incarnation is not 16
bytes, its revision is zero, any peer id is not 32 bytes, its origin signature
is missing or invalid, or the version is duplicate, stale, or retired.

For an accepted announce:

1. Replace the origin's prior direct-neighbor and reachability lists.
2. Learn the origin and direct neighbors for possible connection attempts.
3. Rebuild the graph from local direct links and fresh reciprocal remote
   claims.
4. Recompute `Relayed` / `Unreachable` peer statuses.
5. Forward the same signed snapshot to other Direct peers.
6. Publish a new local snapshot if this update changed local reachability.

Reachability-only ids are shown in the topology map but do not by themselves
start a direct handshake.

## Gossip transport and repair

`PeerAnnounce` and `PeerGone` travel only on Direct `sg` links. They are never
wrapped in `MsgRelay`. Forwarders rewrite the outer `Envelope` and allocate a
new hop `msg_id`, but preserve the origin-signed body.

Every `GOSSIP_INTERVAL_MS`, each peer advances its revision and refreshes its
snapshot to all Direct peers. Receivers forward the newer snapshot onward.
This repairs a missed update and refreshes the lease; it does not make
reachability globally consistent.

## What gossip does not do

- It does not lock a game roster.
- It does not prove a peer is honest or guarantee that a reported route works.
- It does not replace Hello; an announce never creates a Direct link by itself.
- It does not travel through the signaling server.
- It does not alter game roster, leadership, action, or turn protocols.
