# ADR 0051: Signaling server: connections share a directory and mailboxes

Status: Proposed

## Context

[ADR 0050](0050-signaling.md) needs a server. One instance that keeps everything in memory
is enough for now. Later there should be several, for updates without interruption and for
more players. Two peers that want to meet can then be on different instances.

The version 2 server had one locked table that held each peer's socket, which only works in
one process.

## Decision

- **Each connection is a task with its own state:** links, challenges, adverts and limits.
- **Each end of a link belongs to its connection.** The ends send each other events, and
  each closes by itself when the time is up. No table of links is shared.
- **Connections share two things, behind the trait `Backend`:** a directory of which
  connection has which address in a room, and a mailbox for each connection.
- **Delivering never waits.** If a mailbox is full or gone, the link is closed.
- **Ids of connections and links are random,** so instances need not agree on them.
- **Backends can lose things.** Entries in the directory have a time of expiry, and links
  end by themselves, so what a dead instance leaves behind goes away.
- **The backend is `Memory` for now.** Which store several instances share is still open.
- **HTTP is `axum`'s,** not our own.

## Consequences

- Several instances need a new backend, and no change to connections. Clients can be sent
  to any instance.
- A test runs two instances on one `Memory`, so the split stays honest.
- When a dialed peer has too many links, the caller first gets a link, which then closes.
  Asking first would make each dial wait for the other connection.
- With `Memory`, an update still disconnects everybody. Clients then have to connect anew,
  which they do not do by themselves.

## Alternatives considered

- **Redis from the start.** Something more to run, for a server that few use yet.
- **A trait for storing links too.** Every message would need the store, to look up where
  it goes.
- **Sending all peers of a room to the same instance.** Needs no shared state, but the
  proxy would have to know the room, which is inside the WebSocket.
