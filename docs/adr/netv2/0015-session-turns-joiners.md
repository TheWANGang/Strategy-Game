# ADR 0015: Session lifecycle, turn acks, and joiners

Status: **Proposed**

See also [ADR 0007](../game-design/0007-design-pillars.md),
[ADR 0011](0011-zero-trust-messages.md),
[ADR 0013](0013-hidden-state-proofs-mpc.md),
[ADR 0014](0014-persistence-reconnect.md), and
[protocol.md](protocol.md).

## Context

Simultaneous turns need a shared sense of "this turn is finished" without a host
ack. Players also drop, watch, and return. A newcomer must be able to catch up
on public history. They must not be handed someone else's private state.

## Decision

Every honest peer advances a phase only when the verified log contains the
entries the rules require. No peer announces that it is the clock.

Field lists and the phase table are in [protocol.md](protocol.md).

### Session phases

1. **Lobby.** Peers form the mesh, bind identity to DTLS fingerprints, and agree
   roster, rules hash, and map spec. The roster locks when every seated player
   signs `RosterLock`. The full sequence is in [lobby.md](lobby.md).
2. **Setup.** Entropy commit-reveal, then each player publishes initial
   private-state commitments plus a ZK proof that the start is legal.

Setup, in order:

1. Every seated player publishes `ENTROPY_COMMIT`.
2. After every commit is present, every seated player publishes
   `ENTROPY_REVEAL`.
3. The public seed is the XOR of revealed entropies in roster order.
4. Every seated player publishes `START_COMMIT` with a start proof.
5. Play turn 1 begins in Plan.

If a reveal does not open its commit, that entry is rejected and setup waits.
3. **Play.** Turns repeat until a finish condition in the rules is on the log.
4. **Finished.** The log records the result derived from public state. Private
   witnesses may be exported for audit.

### Turn phases

Pillar 7: everyone plans, then the turn resolves.

1. **Plan.** Each seated player chooses orders locally. Planning produces no log
   entry. The UI may show who is still planning. It must not show their orders.
2. **Commit.** The player persists the opening, appends signed `OrderCommit`,
   and gossips it.
3. **Commit barrier.** The turn stays in Commit until the local verified log
   contains a valid `OrderCommit` from every seated player still required to
   act. Required actors come from the roster and any forfeit already on the log.
4. **Resolve.** Seated players run MPC as in [ADR 0013](0013-hidden-state-proofs-mpc.md).
5. **Seal.** Each seated player publishes
   `TurnConfirm { turn, public_state_hash, view_commitment }`. The turn is
   acknowledged when the log contains a matching `TurnConfirm` from every
   required seated player. Peers then accept `TurnSeal { turn, public_state_hash }`.
6. **Observe.** Each player decrypts its view ciphertexts, updates the local
   witness, and shows what the rules allow. Then the next Plan phase begins.

If confirms disagree, the turn is not acknowledged. Peers halt, keep the
evidence, and do not start the next turn.

What happens when a required player never commits stays a game-design question.
The protocol only exposes which identities the table is waiting on.

### Acknowledgements

Three acks exist. None of them is a host accepting a move.

- **Entry receipt.** After verifying a log entry, a peer sends signed
  `Have { entry_hash, log_head }`. The author treats the entry as table-visible
  when every currently connected seated peer has `Have` for it. Validity still
  comes from the proof, not from `Have`.
- **Commit ack.** The local player has persisted its `OrderCommit`. The UI can
  show "committed." The turn is not complete yet.
- **Turn ack.** Matching `TurnConfirm` entries, then `TurnSeal`. The UI can show
  the resolved turn.

`Have` is progress information. A missing `Have` means "not yet seen here."
Catch-up uses `Want`. A timeout does not invent state.

UI states that follow from those acks:

- Planning
- Committed, waiting on named players
- Resolving
- Sealed
- Halted, confirms disagree
- Catching up

### Catch-up

Any seated peer can serve the public log. A joiner never asks another peer for a
private witness.

1. Joiner connects and sends
   `Hello { game_id, identity, log_head, role }` where role is `player`,
   `reconnect`, or `spectator`.
2. The serving peer replies with
   `Head { roster, rules_hash, turn, phase, log_head, seal_hash }`.
3. Joiner sends `Want` for missing public entries.
4. Any connected seated peer may answer with `Entries`.
5. Joiner verifies from genesis: signatures, proofs, phase order, seals. A
   claimed public snapshot is only a hint. The joiner still checks it against
   the verified log.
6. A seated joiner fills the mesh, then sends `Have` for its head.

The first version verifies the full public log. A later optimisation may add
succinct proofs of a sealed prefix. Until then, catch-up cost grows with game
length, which is acceptable for a turn-based game.

A joiner that cannot verify the log disconnects. It does not adopt a peer's
unverified snapshot.

### Joiner kinds

- **Spectator.** Syncs the public log and watches public facts. Receives no view
  ciphertexts and no private witness. May attach mid-turn and may lag without
  blocking the table.
- **Lobby player.** Joins before `RosterLock`, then takes part in setup.
- **Reconnect.** Same identity as a seated player. Follows
  [ADR 0014](0014-persistence-reconnect.md). May finish catch-up during Plan or
  Commit. Does not enter Resolve until its log head matches the current sealed
  turn.
- **New seated player mid-game.** Closed until game design allows it. If that
  rule appears, join only at a turn boundary, after current players seal a
  `RosterAdd`. The new player then publishes starting commitments and a legality
  proof.
- **Seat handover.** Encrypted witness export, as in
  [ADR 0014](0014-persistence-reconnect.md).

### Example: three-player turn

Alice, Bob, and Cara are in turn 2 Plan.

1. Alice commits first. Bob and Cara `Have` Alice's entry. The barrier is not
   met.
2. Cara commits. Still waiting on Bob.
3. Bob commits. Every peer that has all three commits enters Resolve.
4. MPC runs. Suppose Alice's public hash is `P` and Bob's is `P`, but Cara's is
   `Q`. No seal. The UI shows halted.
5. If all three produce `P`, each sends `TurnConfirm` for `P`. After all three
   confirms, `TurnSeal` is accepted and turn 2 is acknowledged.

Spectators watching Alice see the three commits and the seal. They never see
orders or unspotted fleets.

## Consequences

- `protocol` needs log kinds for roster lock, setup, commits, confirms, seals,
  and roster changes, plus the sync messages above.
- `client` owns the phase machine, ack tracking, and catch-up.
- `lobby` ends at mesh formation and `RosterLock`.
- UI can show planning, committed, waiting on names, resolving, and sealed.
- Mid-game nation join stays closed, which keeps the first protocol smaller.

## Alternatives considered

- **Host ack after each command:** simple UI, rejected with the host.
- **Advance when a timer fires:** can skip missing proofs and split the table.
- **Send joiners a full snapshot, including hidden state:** fast, and leaks.
- **Let spectators join the player mesh as equals:** extra connections, and
  spectators would be asked for seals they cannot produce.
