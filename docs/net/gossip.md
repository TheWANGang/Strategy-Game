# Peer gossip

How peers advertise live `sg` neighbors so the mesh can learn who is actually
reachable. The signaling peer list is not liveness. Connection states are in
[connect.md](connect.md).

## Peer list versus gossip

The signaling server's `PeerList` answers: who currently advertises in this
room. That peer may still fail ICE, or may have closed mesh links while
keeping signaling open.

Gossip answers: who has Hello-complete `sg` links, and with whom. A listed
peer with no Direct link and no graph path is `Unreachable`.

A peer whose signaling advertisement expired but still has Direct mesh links
remains in the gossip graph until those links close.

## Local state

Each peer keeps:

- `direct`: the set of peer ids in state `Direct`
- `graph`: an undirected adjacency map of Hello-complete links, built from
  local `direct` plus received `PeerAnnounce.neighbors`
- `keys`: peer id → public key

Local `direct` is authoritative for the local peer's own edges. Remote
announces fill in edges the local peer cannot see.

When rebuilding `graph`:

- For self, neighbors are exactly `direct`.
- For subject S, neighbors are the last accepted `PeerAnnounce.neighbors` from
  a Direct peer, keyed by subject. An announce whose `subject_id` is the
  sender is the usual case. An announce that repeats a third party's last
  known neighbor list is accepted as a dump after Hello (see below).

A shortest path on `graph` is the route for `IceRelay` and `MsgRelay`. If
several paths have the same length, pick the next hop with the
lexicographically smaller peer id so every peer routes the same way.

## After Hello

When Hello with P succeeds:

1. Add P to `direct`.
2. Send P a `PeerAnnounce` for self: `subject_id = me`, `subject_key = me`,
   `neighbors = direct`.
3. Send P a `PeerAnnounce` for every other id already in `direct`, using that
   subject's last known neighbor list (or, if unknown, at least the fact that
   the subject is Direct to self).
4. P does the same toward the local peer.

The dump lets a joiner learn the far side of the mesh in one round, without
waiting for the next interval.

## When Direct membership changes

When `direct` gains or loses a peer:

- Send every remaining Direct peer a fresh `PeerAnnounce` for self.
- On close of P, send every remaining Direct peer `PeerGone { subject_id: P }`.

`PeerGone` means: the **sender** no longer has a Hello-complete link to
`subject_id`. It does not mean `subject_id` left the game. P may still be
Direct to other peers.

## Interval dump

Every `GOSSIP_INTERVAL_MS`, send each Direct peer a `PeerAnnounce` for self.
This repairs a missed update. It is not a substitute for the immediate
announce on change.

## Receiving PeerAnnounce

Drop the message when:

- it arrives on a channel that is not Direct
- `subject_key` is not 32 bytes
- `subject_id != subject_key`
- any neighbor entry is not 32 bytes
- `neighbors` contains `subject_id` (a peer is not its own neighbor)

Otherwise:

1. Record `keys[subject_id] = subject_key`.
2. If the announced neighbor list is identical to the list already stored for
   that subject, stop. Do not forward a duplicate.
3. Replace that subject's neighbor list with the announced list.
4. Update `graph`.
5. For `subject_id`, and for every id listed in `neighbors`, if the id is not
   self and not already Direct, move `Unknown` → `Signaling` and start a
   handshake ([connect.md](connect.md), [ice-relay.md](ice-relay.md)).
6. Recompute `Relayed` / `Unreachable` for every known peer that is not
   Direct.
7. If `subject_id` is not self, forward the same `PeerAnnounce` body to every
   Direct peer except the neighbor that delivered it. Rewrite the outer
   `Envelope.from` to self, `Envelope.to` to that peer, and `msg_id` to a new
   value.

A later valid announce for the same subject replaces the earlier neighbor
list. There is no merge. Forwarding is how an edge change two hops away
reaches the rest of the table. Identical-list suppression stops the forward
from circling.

## Receiving PeerGone

On `PeerGone` from Direct neighbor N about subject S:

- Remove the edge N—S from the local graph, if the sender is N.
- Do not mark S gone.
- If S is Direct locally, keep S Direct.
- If S is not Direct locally and no remaining path exists, S becomes
  `Unreachable`.

If N later sends `PeerAnnounce` that again lists S as a neighbor, restore the
edge.

## Gossip stays hop-by-hop

`PeerAnnounce` and `PeerGone` travel only on Direct `sg` links. They are never
wrapped in `MsgRelay`. A peer learns a far neighbor because Direct neighbors
announce their own lists, dump third-party lists after Hello, and forward a
changed third-party announce to their other Direct neighbors.

A peer does not gossip to a `Relayed` destination. If A and C are only
logically connected, they do not exchange gossip until a Direct link exists.
They can still exchange `AppPayload` through `MsgRelay`.

## Learning a new peer

Example: A is Direct to B. C joins, completes Hello with B, and B announces
itself with `neighbors` including C. A also receives B's dump
`PeerAnnounce { subject: C, neighbors: [ B, ... ] }`.

A then:

1. Adds C to `keys` and `graph`.
2. Sets C to `Signaling` and starts ICE toward C (signaling if available,
   otherwise IceRelay through B).
3. Leaves C in `Ice` until Hello succeeds or `ICE_TIMEOUT_MS` fires. The layer
   above does not send `AppPayload` to C while the state is `Ice`.
4. If ICE succeeds, C becomes `Direct`. If ICE fails and the graph still has a
   path through B, C becomes `Relayed` and later sends use `MsgRelay`.

## What gossip does not do

- It does not lock a game roster.
- It does not prove a peer is honest.
- It does not replace Hello. An announce never creates a Direct link by
  itself.
- It does not travel through the signaling server.
