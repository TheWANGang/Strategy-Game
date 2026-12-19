# client

The peer runtime for a game.

## Responsibilities

- Holding this seat's private witness.
- Building proof-carrying log entries for local actions.
- Verifying every received log entry against signatures, phase, and proofs.
- Applying public results and driving turn phases.
- Tracking entry receipts, commit acks, and turn seals.
- Catching up from the public log after reconnect or join.
- Decrypting this seat's view ciphertexts.
- Exposing the local view and events in a form the presentation can draw from.

## Not responsible for

Rendering or input handling (apps), proving engines (`proofs`), or moving bytes
(`net`).

## Depends on

`sim`, `protocol`, `mesh`, `proofs`.

## Interface

The session plane is implemented in-process for this milestone: no networking,
threads, clocks or IO (only `sim` is linked so far). Mesh transport and the
networking v2 session protocol are added later behind the same API, so
presentation can already talk to it.

### Seat

A `Seat` is one player's runtime. It holds the latest `PlayerView`, the latest
`TurnReport`, the draft order set for the current turn, and a `Phase`
(`Planning`, `Submitted`, `Resolved`). It never exposes the authoritative
`GameState`; the table owns that.

```rust
// Draft while planning.
seat.draft(action);   // bool: false once submitted
seat.undo();
seat.clear();
seat.draft_orders();  // &[Action]

// Check the draft against the rules the session supplied.
seat.check_draft()?;  // sim's check_orders

// Seal it: validates, then commits to the canonical encoding.
let sealed = seat.submit()?; // SealedOrders

// Take in what the authority delivered.
seat.apply_report(report);
seat.apply_view(view);
for event in seat.events() { /* animate */ }
```

- `SealedOrders` carries the `OrderSet` and a `Commitment`: FNV-1a over
  `OrderSet::encode`. The commitment is deterministic and cheap, not
  cryptographic; it catches equivocation, not a forger.
- `SubmitError` is `Empty`, `AlreadySubmitted`, `NotPlanning(Phase)`, or
  `Illegal(ActionError)`.
- `apply_view` for a later turn clears the draft and sealed orders and returns to
  `Planning`. `apply_report` moves to `Resolved` unless the next view already
  arrived, so the order the two are delivered in does not matter.

### LocalTable

`LocalTable` is the in-process authority for tests and the first demo (one
machine, several seats). It owns the `GameState` and a `BTreeMap` of sealed
submissions, and it distributes views and reports.

```rust
let mut table = LocalTable::new(state);
table.join(player_a); // &mut Seat
table.join(player_b);

let sealed = table.seat_mut(player_a).expect("seated").submit()?;
table.submit(sealed)?; // commitment, turn, player, legality

// Only once every joined seat has submitted:
if let Some(resolved) = table.try_resolve() {
    resolved.report();          // the turn's TurnReport
    resolved.update(player_a);  // SeatUpdate { view, report }
}
```

- `submit` refuses unknown players, double submissions, a commitment that does
  not match its order set, orders for a finished turn, and illegal sets, each as
  a `Refusal`.
- `try_resolve` is `None` until every joined seat has submitted. It resolves in
  stable `PlayerId` order (submission order cannot matter), advances the turn,
  refreshes every seat with its own view and the shared report, and returns a
  `ResolvedTurn`.
- The table exposes `turn()` and `state_hash()` for display and desync checks,
  never the state itself.

### Future work behind this API

These are not implemented and do not change the API presentation uses:

- **Mesh transport:** `SealedOrders` and views travel as bytes over `mesh`;
  `LocalTable::submit` and `Seat::apply_view`/`apply_report` stay the entry points.
- **Encrypted views:** view delivery will be HPKE-encrypted per seat; the seat
  still receives a decrypted `PlayerView`.
- **Proofs:** the commitment becomes a cryptographic commitment, and order sets
  carry proofs checked before resolution.
- **Reconnect and catch-up:** a seat is rebuilt from the public log and re-enters
  `Planning` through the same `apply_view`/`apply_report` calls.

## Testing

Against the in-memory transport and scripted peers, including dropped
connections, failed proofs, and catch-up from genesis.

This milestone's tests are in-crate: a two-seat table resolving a turn, double
and stale submissions, illegal and tampered sets, deterministic resolution, and
seat view updates.
