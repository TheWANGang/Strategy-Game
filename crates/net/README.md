# net

Moves bytes between peers. Knows nothing about the game.

## Responsibilities

- Establishing connections between peers, including whatever signaling the transport needs.
- Reliable, ordered message delivery per connection.
- Reporting connects, disconnects and errors.
- One interface that works in the browser and natively.
- An in-memory implementation, so crates above can be tested without a network.

## Not responsible for

Message meaning or encoding (`protocol`), or who is host (`lobby`).

## Depends on

Nothing in the workspace.

## Interface

Not defined yet. Waiting on [ADR 0003](../../docs/adr/net/0003-transport-webrtc-star.md).

## Testing

Each transport tested against the same behavioural tests (ordering, disconnects,
large messages).
