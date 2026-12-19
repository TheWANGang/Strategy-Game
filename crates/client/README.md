# client

The peer runtime for a game.

The responsibilities below describe the proposed referee and turn protocol in
[ADR 0020](../../docs/adr/netv2/0020-game-referee-and-leadership-voting.md) and
its [protocol specification](../../docs/adr/netv2/referee-turn-protocol.md);
they are not implemented yet.

## Responsibilities

- As referee, holding the full game state, validating submitted moves, and
  signing authoritative turn information.
- As a player, submitting moves to the current referee and applying signed
  results to this seat's permitted local view.
- Gossiping authorized turn details to peers through the game application
  protocol.
- Simulating and identifying a referee-generated AI action for a player absent
  for an entire turn.
- Pausing local turn progression when the referee is unavailable, and resuming
  only after that referee returns or a replacement is explicitly elected and
  can obtain the required full state.
- Joining an existing game under its current referee.
- Exposing the local view and events in a form the presentation can draw from.

## Not responsible for

Rendering or input handling (apps), proving engines (`proofs`), or moving bytes
(`net`).

## Depends on

`sim`, `protocol`, `mesh`, `proofs`.

## Interface

Not defined yet. See the [referee and turn protocol
specification](../../docs/adr/netv2/referee-turn-protocol.md) for unresolved
questions, including quorum membership, signed-result semantics, and how a
successor obtains complete state.

## Testing

Against the in-memory transport and scripted peers, including dropped
connections, failed proofs, and catch-up from genesis.
