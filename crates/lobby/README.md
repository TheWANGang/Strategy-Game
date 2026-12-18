# lobby

Gets a group of players from "we want to play" to "connected, with an agreed host".

## Responsibilities

- Joining a game room and discovering peers.
- Running the host vote, visible to all players.
- Producing the result: who the host is, and the open connections each role needs.

## Not responsible for

Anything after the game starts. The app passes the lobby's result to `host` or
`client`; the lobby never depends on them.

## Depends on

`protocol`, `net`.

## Interface

Not defined yet. Waiting on [ADR 0002](../../docs/adr/multiplayer/0002-authority-voted-host.md) (including how votes
are counted) and [ADR 0006](../../docs/adr/multiplayer/0006-host-disconnect.md) (voting a new
host during a game).

## Testing

Against the in-memory transport: several simulated peers complete a vote, including
peers that leave or join midway.
