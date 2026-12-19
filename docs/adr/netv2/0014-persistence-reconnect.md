# ADR 0014: Persistence, reconnect, and equivocation

Status: **Proposed**

Supersedes [ADR 0006](../multiplayer/0006-host-disconnect.md).
See also [ADR 0010](0010-authority-verified-log.md),
[ADR 0015](0015-session-turns-joiners.md), and
[protocol.md](protocol.md).

## Context

There is no host disk that holds the only copy of the game. Public history lives
on the log. Private history lives in each seated player's witness. A blip, a
quit, or a cleared disk now has different effects for public catch-up and for
private proof ability.

## Decision

### Persistence

- Every seated peer stores the public log.
- Every seated player stores its private witness locally, and can export an
  encrypted backup.
- Persist a log entry before treating it as locally committed.
- Persist the latest `TurnSeal` and the witness that matches it.
- Spectators may cache the public log. They never store another player's
  witness.

On-disk layout, logical:

```
games/<game_id>/log          verified public entries, append-only
games/<game_id>/seal         last TurnSeal
games/<game_id>/witness      encrypted private witness, seated player only
games/<game_id>/view         last decrypted view, seated player only
games/<game_id>/openings     salts and openings for unrevealed commitments
```

Witness encryption is in [crypto.md](crypto.md). A save export is a copy of
this directory, with the witness still encrypted.

On-disk entries use the same deterministic protobuf encoding as the wire.

### Reconnect

A returning seated player:

1. Catches up on the public log from any seated peer
2. Re-verifies from genesis
3. Reloads the local private witness
4. Decrypts that seat's view ciphertexts from the log
5. Sends `Have` for its new head

If the witness is missing, the seat cannot prove later moves. The public game
can still continue for the other seats if the rules later define a forfeit. That
rule is still open.

Example: Bob's process crashes after persisting his turn-4 `OrderCommit` and
before Resolve finishes. On restart Bob still has the opening, catches up, and
joins Resolve. If Bob had committed only in memory, the table might already hold
his `OrderCommit` from gossip, but Bob could not open it. Persist before send.

### Equivocation

If one author signs two different log entries for the same slot, honest peers
keep both signatures. The log records the evidence. The forfeit that follows is
part of the same open "player cannot or will not act" question as a missing
commit.

Example: Alice sends Bob `OrderCommit` with orders hash `H1`, and sends Cara
`OrderCommit` with orders hash `H2`, same turn and seq. Bob and Cara gossip.
Both now hold two signed entries for Alice's slot. They keep both, stop
accepting Alice's later play entries, and wait on the forfeit rule.

### Disconnects and splits

- A short disconnect is recovered by catch-up. The table does not invent state
  while waiting.
- Resolve and seal pause until the required commits and confirms are visible.
- A network split must not produce a second official game. Peers continue only
  on the log they can verify, and they do not seal a turn without the required
  confirms.
- Spectators never block a turn seal.
- The mesh continues while the graph stays connected and remaining commits can
  be gathered.

Example: Alice and Bob can still talk, Cara is partitioned. Turn 5 cannot seal,
because Cara's confirm is required. Alice and Bob keep the verified commits and
wait. They do not start turn 6.

### Seat handover

The original player exports the encrypted witness. The replacement imports it
and reconnects as that seat. If the roster key changes, the log records the
identity change after the current players seal it.

## Consequences

- Host migration, host terms, and encrypted full-state backups are unnecessary.
- Local durable storage is required on every seated peer from the first playable
  version.
- Losing a private witness is a seat failure, not a table-wide state loss.
- Save games are the public log plus each player's own witness export.
- Games over days work as long as peers can later serve and verify the public
  log. A player still needs their witness to act.

## Alternatives considered

- **Pause until a missing peer returns, with one machine holding everything:**
  that is the host model this design replaces.
- **Give every peer a copy of every witness:** reconnect becomes easy, and
  hidden information is gone.
- **Trust a public snapshot from the first peer that answers:** fast catch-up,
  no verification.
