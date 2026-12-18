# host

The authority for a game. Runs inside the voted player's client.

## Responsibilities

- Holding the full game state and the random seed.
- Receiving commands, checking them with `sim`, applying them in a single order.
- Sending each player only what they are allowed to see.
- Bringing reconnecting players back up to date.
- Keeping the record needed for save games and replays.

## Not responsible for

Choosing the host (`lobby`) or showing anything (apps).

## Depends on

`sim`, `protocol`, `net`.

## Interface

Not defined yet. Waiting on [ADR 0002](../../docs/adr/multiplayer/0002-authority-voted-host.md) and
[ADR 0006](../../docs/adr/multiplayer/0006-host-disconnect.md).

## Testing

Against the in-memory transport and scripted fake clients. Must never send a player
information outside their view.
