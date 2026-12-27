# ADR 0053: Mesh: settings for a topology, and signed lists of connections

Status: Proposed. [ADR 0054](0054-network-client.md) moves making the connections out of `mesh`.

## Context

Transport, signaling and identity can connect two peers. Nothing decided which peers
connect, or what happens when that fails.

Games differ in what they need: everybody connected to a leader, a few connections each, or
everybody to everybody. Some peers cannot connect directly, and have to know through whom
they can reach each other.

## Decision

- **One crate, `mesh`,** decides on the connections of a peer. The other subsystems get
  messages only from peers that have proven who they are.
- **The topology is settings, not modes:** a leader, a minimum, a maximum, and whether to
  join separate parts. Each peer has its own, and can change them.
- **Each peer signs a list of its direct connections,** with a version. Others pass it on
  unchanged. **A connection counts if both ends list it.**
- **Paths are worked out by each peer,** and not sent.
- **`crypto` signs statements,** under another label than challenges, and each kind in a
  context of its own.
- **Whoever wants a connection offers.** If two peers dial each other, both attempts go on,
  and the peer with the smaller address chooses between them.
- **After a failure, peers connect anew.** ICE is not restarted.
- **The decisions are in a part without IO or clock,** which tests run by the dozen.
- **Nothing is passed on for others yet.** Only the signaling server introduces peers. The
  messages with which two peers connect do not belong to signaling, so that peers can carry
  them later.

The exact rules are in the [crate's README](../../../crates/networking/mesh/README.md).

## Consequences

- One end is enough to report a lost connection, so a crash is noticed everywhere at once.
- A dishonest peer can only lie about its own connections. It can deny one, but to invent
  one the other end has to lie too. It can still leave messages out, or fill the table with
  peers that it makes up.
- Everybody in a room can see who is connected to whom.
- Every change reaches every peer. That is fine for a room of up to 256, but not for
  thousands.
- Without the signaling server, no new connections are made, although peers may know of each
  other. Existing ones stay.
- A peer behind a relay knows the path to the leader, but nothing uses it yet.
- If only one of two peers thinks the other should be the leader, it can be refused.

## Alternatives considered

- **Lists without signatures.** Smaller, but any peer could take others' connections apart
  for everybody.
- **Sending paths,** as routers with distance vectors do. Smaller tables, but paths that
  are gone live on for a while, and cannot be checked.
- **The peer with the smaller address always offers.** Never two attempts, but if that
  direction fails, there is no connection.
- **The peer with the smaller address refuses calls while it dials.** The same problem: it
  can turn away a call that works for a dial that hangs.
- **Passing on setup messages, or the game's, right away.** The first needs limits against
  abuse, and the second an order of messages, room in buffers, and encryption between the
  ends. Both are decisions of their own.
