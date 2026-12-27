# ADR 0050: Signaling: adverts, and short links between peers

Status: Proposed

## Context

Peers need a server to find each other and to swap offers, answers and candidates until
they have a WebRTC connection. In version 2 the server knew each of those messages, and
accepted any peer id without proof.

In version 3 the server is only for the first few peers. After that, peers find each other
by gossip, and signal over the connections they have.

## Decision

- **Peers advertise in a room,** for a time the server chooses, and again before it ends.
  The server asks for proof ([ADR 0049](0049-peer-identity.md)).
- **An address is a peer id and a session id,** the time the program started. Several
  sessions of one peer can be listed, and a dial names one.
- **A dial opens a link,** which carries bytes both ways. The server passes them on and
  does not know what they are. It only limits their size and the life of the link, about 20
  seconds from the dial, accepted or not.
- **The first message back accepts a link,** and closing it rejects it.
- **Listing and dialing need no proof.** An incoming link therefore does not say who is
  calling. Peers prove themselves to each other once connected.
- **Links and adverts belong to one connection to the server.** The client does not
  reconnect by itself.
- **The messages are a crate of their own,** `signaling-protocol`, in protobuf. The client
  is `signaling`, in the style of the transport crates.

The exact rules are in the READMEs of the
[protocol](../../../crates/networking/signaling/protocol/README.md) and the
[client](../../../crates/networking/signaling/README.md).

## Consequences

- What peers say while connecting can change without changing the server, and can be
  encrypted later. Until then the server can read and change it.
- Whoever knows a room's name can see who is there and dial them. The server needs limits
  for each connection, and a peer cannot refuse a caller by name.
- After a crash, the old session can stay listed until its time ends. Dialing it fails.
- An offer, its answer and all candidates have to fit in the life of a link.
- The server in `apps/signaling` is rebuilt ([ADR 0051](0051-signaling-server.md)).

## Alternatives considered

- **The newest session replaces the others.** No stale entries, but one key could not be
  online twice.
- **An advert before listing or dialing.** The server could say who is calling, but every
  peer that only looks would have to be listed.
- **A message for accepting.** The first message says the same.
- **A server that knows offers and answers,** as in version 2. It gains nothing from it.
