# client

The peer runtime for a game. The referee and turn protocol is described in
[ADR 0030](../../docs/adr/netv2/0030-game-referee-and-leadership-voting.md) and
its [protocol specification](../../docs/adr/netv2/referee-turn-protocol.md).
The `leadership` crate implements the fixed-roster election and referee
lifecycle core; the client crate is still a runtime skeleton.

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
- Driving the single mesh event loop and executing leadership persistence and
  send effects without transferring mesh ownership to the election library.
- Driving the pure [`turnstate`](../networking/turnstate) reducer and executing
  its turn-closing, AI-log, signing, and gossip effects through the existing
  runtime adapters.
- Joining an existing game under its current referee.
- Exposing the local view and events in a form the presentation can draw from.

## Not responsible for

Rendering or input handling (apps), proving engines (`proofs`), or moving bytes
(`net`).

## Depends on

`sim`, `protocol`, `mesh`, `leadership`, `proofs`.

## Interface

The leadership reducer API is documented in
[`crates/networking/leadership`](../networking/leadership/README.md). It
requires the client to provide a fixed roster, signer/verifier, and durable
storage adapter, then execute `SendTo` effects through its existing mesh.
The turn protocol reducer API is documented in
[`crates/networking/turnstate`](../networking/turnstate/README.md); the client
still owns action validation, simulation, signing, clocks, and mesh delivery.
Signed turn results, AI behavior, and successor state recovery remain
unimplemented; see the [referee and turn protocol
specification](../../docs/adr/netv2/referee-turn-protocol.md).

## Testing

Leadership state-machine tests run with `cargo test -p leadership` and do not
require a WebRTC backend. Runtime and turn-protocol integration tests remain
to be added with the client implementation.
