# Networking v3 decisions

The networking stack is being rebuilt from the bottom: transport, signaling, mesh,
sessions, then the game on top. Work is tracked in
[#167](https://github.com/TheWANGang/Strategy-Game/issues/167).

[Networking v2](../netv2/README.md) decisions about referees, turns and recovery still
stand until a record here replaces them.

## Records

- [0047: Transport: one crate, handler traits, declared channels](0047-transport-crate.md)
- [0048: WebSocket transport: a crate of its own](0048-websocket-transport-crate.md)
- [0049: Peer identity: a signing key, and one challenge](0049-peer-identity.md)

## Open questions

- What are the size limits of a WebSocket message and its send buffer?
- What do signaling messages look like, and does the server keep its version 2 design?
- How are messages signed that other peers pass on, such as votes?
- Who offers when two peers want to connect at the same time?
- What happens when a connection fails: restart ICE, or connect anew?
- Do we run a TURN server, or relay through other players?
- Which subsystem has which channel id, and where is that list kept?
