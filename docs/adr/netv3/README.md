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
- [0050: Signaling: adverts, and short links between peers](0050-signaling.md)
- [0051: Signaling server: connections share a directory and mailboxes](0051-signaling-server.md)
- [0052: Identity exchange: a channel of its own, and one call](0052-identity-exchange.md)

## Data channels

Each subsystem's crate declares its channel. Both peers must use the same ids, so a new
channel takes the next free one, and an incompatible version of a subsystem takes a new one
too.

| Id | Label | Crate |
|----|-------|-------|
| 0 | `identity/v1` | [`identity`](../../../crates/networking/identity/README.md) |

## Open questions

- Which store do several instances of the signaling server share?
- What do peers send over a signaling link, and how is it encrypted?
- How are messages signed that other peers pass on, such as votes?
- Who offers when two peers want to connect at the same time?
- What happens when a connection fails: restart ICE, or connect anew?
- Do we run a TURN server, or relay through other players?
