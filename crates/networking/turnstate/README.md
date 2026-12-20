# turnstate

A pure game-level turn protocol reducer above the game-agnostic
[`mesh`](../mesh) client. It owns the network-specific action vocabulary,
ordered turn logs, readiness and closure state, final-log collection, and the
unsigned contents of whole-turn certificates.

## Responsibilities

- Track revisioned ready votes and close a turn when all participants are
  ready or the caller reports that the referee's timer expired.
- Collect one final log per participant and identify seats missing a log at
  the collection deadline.
- Accept referee-generated AI logs for missing seats with explicit
  attribution.
- Hand collected logs to the caller for rule validation and resolution, then
  prepare a certificate body from the caller's resolution.
- Return effects for the caller to announce turn closure, request AI logs,
  sign a certificate, and gossip the signed certificate.
- Capture and validate a reducer checkpoint so a caller can restore a turn
  phase, collected logs, readiness revisions, and any pending certificate.
- Re-emit pending resolution, AI-log, or signing effects after restoration.

## Not responsible for

Game-rule validation or resolution, AI policy, clocks, networking, mesh event
loops, persistence, cryptographic signing, or wire encoding. The action
variants are network protocol data; they are not executable `sim::Action`
values.

## Dependencies

No workspace or external dependencies. The crate deliberately does not depend
on `sim` or `mesh`; the client adapts its effects to those layers.

## Interface

`TurnCoordinator` is a deterministic reducer. The caller broadcasts ready
updates, supplies delivered readiness/timer/log/resolution/signing events to
`handle`, then executes returned `Effect`s. The crate owns no clock or IO.

The certificate body is generic over the caller's resolved result type. A
caller-provided signer returns signature bytes; `turnstate` does not choose an
algorithm or encoding.

`TurnCoordinator::checkpoint` and `TurnCoordinator::restore` preserve the
reducer's turn context and phase, readiness, final logs, AI-log requirements,
and pending certificate. After restoring, the caller should run
`resume_effects` and execute the returned effects; this retries work that was
pending at the checkpoint boundary. Clock deadlines and transport delivery
state belong to the caller and are not stored by the reducer.

The action variants are network-log examples, not current simulation commands:

```rust
use turnstate::{
    Action, GameId, LocationId, SeatId, StructureTypeId, TurnContext, TurnId, TurnLog,
    UnitId, UnitTypeId,
};

let context = TurnContext {
    game_id: GameId::new([1, 2, 3]),
    turn_id: TurnId(12),
    leadership_term: turnstate::LeadershipTerm(4),
};
let log = TurnLog::new(
    context,
    SeatId(1),
    [
        Action::CreateUnit {
            unit_type: UnitTypeId(2),
            at: LocationId(10),
        },
        Action::MoveUnit {
            unit: UnitId(7),
            to: LocationId(11),
        },
        Action::Construct {
            structure: StructureTypeId(3),
            at: LocationId(10),
        },
    ],
);
```

## Testing

Run `cargo test -p turnstate`. Tests use the network-specific pseudo actions
and do not need a mesh or simulation backend.
