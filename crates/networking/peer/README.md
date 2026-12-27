# peer

How the networking crates name a peer.

Decision: [ADR 0054](../../../docs/adr/netv3/0054-network-client.md).

## Responsibilities

- `PeerAddress`: the id of a peer, and which run of its program is meant.
- `SessionId`: names that run by when it started.

These are here so that crates can talk about the same peer without knowing each other.

## Not responsible for

Proving who a peer is, finding it, or how an address looks in a message. Each protocol
defines that for itself.

## Depends on

`crypto`, for `PeerId`.

## Rules

1. **A program makes its `SessionId` once,** when it starts.
2. **One peer can have several addresses at once,** if somebody runs the program twice.
3. **Addresses have an order,** by id and then by session, which is the same everywhere.
