# Game log and turn protocol

Status: **Proposed semantic draft; not a wire specification**

This document sketches how players record actions for a turn, signal
readiness, submit their final logs to the referee, and share the referee's
certificate. It is a companion to the [referee and turn
protocol](referee-turn-protocol.md) and [ADR 0030](0030-game-referee-and-leadership-voting.md).
The game-level messages travel as opaque application payloads over the
[peer mesh](../../net/README.md); this document does not define message
encodings, APIs, or cryptographic algorithms.

The pure lifecycle reducer is implemented in
[`crates/networking/turnstate`](../../../crates/networking/turnstate/README.md).
That crate owns a network-specific action vocabulary, separate from the
simulation's executable action type, and leaves mesh delivery and game-rule
validation to the client.

## 1. Scope and vocabulary

The current referee and game participants are determined by the wider game
protocol. This draft focuses on one turn and uses these terms:

| Term | Meaning in this draft |
|------|------------------------|
| Turn log | A player's ordered record of the actions they intend to submit for one turn. It is a proposal until accepted and certified by the referee. |
| Log entry | One action record within a turn log. Its schema and game-specific meaning are not defined here. |
| Ready vote | A player's current signal that they have finished changing their log for this turn. It can be withdrawn before turn closure. |
| Turn closing | The referee's announcement that action entry is over and final logs should be submitted. |
| Turn certificate | The referee-signed record of the accepted logs and resolved result for one whole turn. |

The examples use names such as `turn_id`, `revision`, and `TurnCertificate`
only to explain the semantics. They are not required wire field names.

## 2. Turn lifecycle

```mermaid
stateDiagram-v2
    [*] --> Open
    Open --> Collecting: all participants ready
    Open --> Collecting: referee turn timer expires
    Collecting --> Resolving: all final logs arrive or collection deadline expires
    Resolving --> Certified: referee validates and signs turn certificate
    Certified --> Shared: certificate is gossiped to peers
    Shared --> Open: next turn begins
```

### 2.1 Open turn and readiness

At the start of a turn, each participating player records action entries in
their local turn log. A player may broadcast a ready vote to all game
participants, including the referee. A new ready vote replaces that player's
previous vote for the same turn; a later vote can withdraw readiness.

The referee tracks the latest ready vote it has received from each participant.
It may announce turn closing when it has received a ready vote from every
participant, or when its turn timer expires. The referee's timer and closing
announcement are authoritative: a peer that locally believes everyone is ready
waits for the referee's announcement.

Ready updates should be distinguishable by turn and per-player revision so a
delayed older update cannot overwrite a newer one. Exact ordering, delivery,
and acknowledgement rules are open. A retraction affects the all-ready check
only if it reaches the referee before the referee closes the turn. Once closing
has been announced, readiness changes do not reopen that turn.

### 2.2 Closing and final-log collection

The referee broadcasts a `TurnFinishing` announcement with the turn and a
reason such as `ALL_READY` or `TIMER_EXPIRED`. Players stop adding new actions
to that turn and send their final log snapshots to the referee. A retransmission
may resend the same snapshot, but must not add new actions after closure.

Because final logs are submitted after the closing announcement, this draft
uses a separate final-log collection deadline. The referee can resolve as soon
as it has a final log from every participant; otherwise, it resolves when that
collection deadline expires. The collection interval and retry policy are not
specified.

For this draft, a participant still missing a final log at the collection
deadline receives a referee-generated AI log under the existing absent-player
proposal. The certificate must identify those entries as referee-generated,
not as actions submitted or signed by that player. Missing a final log is not
proof that a player disconnected or was absent for the entire turn; whether
this fallback is fair in that case remains an open game rule.

### 2.3 Validation and whole-turn certification

After log collection, the referee checks submitted entries against the
authoritative game state and the game rules, then resolves the turn according
to those rules. Invalid entries do not become accepted actions. The exact
behavior for a partially invalid log, including whether valid entries from
that log can still be accepted, is not decided here.

The draft uses one certificate for the whole turn, rather than a separate
authoritative signature for every log entry. Semantically, it covers:

- the game, turn, and current leadership context;
- the accepted entries, including clear attribution for referee-generated
  entries;
- a reference to the preceding turn result or state; and
- the resolved result for this turn.

These are semantic contents, not a field list or signing format. The referee
returns the same completed certificate to the participants. A certificate
attests to the referee's statement; its signature does not independently prove
that the referee applied the game rules correctly.

### 2.4 Peer gossip and application

After receiving the certificate, each participant gossips the same certificate
to the other game participants. A peer checks that the signer is the referee
recognized for this game and leadership context, and that the certificate is
for the expected turn and predecessor, before applying it. A duplicate
certificate must not apply the turn twice. Exact duplicate, gap-recovery, and
conflict behavior remain open.

This draft treats the gossiped certificate as the shared turn record. It does
not authorize broadcasting hidden referee state or private player information.
If an accepted log contains information not visible to every peer, the game
must omit or represent that information safely in the universally gossiped
certificate, and define a separate authorized delivery policy if peers need
the private payload.

## 3. Pseudocode examples

The examples omit authentication checks, transport retries, encoding, and
game-specific log validation.

### 3.1 Ready votes and turn closing

```text
player_vote_ready(turn, ready):
    local_revision += 1
    update = ReadyUpdate(
        turn_id = turn,
        player = self,
        revision = local_revision,
        ready = ready
    )
    gossip_to_all(update)

referee_on_ready_update(update):
    if phase != OPEN or update.turn_id != current_turn:
        ignore_as_stale(update)
    else if update.revision <= latest_revision[update.player]:
        ignore_as_duplicate_or_old(update)
    else:
        latest_revision[update.player] = update.revision
        latest_ready[update.player] = update.ready
        if every_participant_is_ready():
            close_turn(ALL_READY)

referee_on_turn_timer_expired():
    if phase == OPEN:
        close_turn(TIMER_EXPIRED)

close_turn(reason):
    phase = COLLECTING
    freeze_new_actions_for(current_turn)
    broadcast_to_all(TurnFinishing(current_turn, reason))
    start_final_log_collection_deadline()
```

A later `ReadyUpdate(..., ready = false)` withdraws that player's readiness
only while the turn is still open. If the referee has already entered
`COLLECTING`, the update does not reopen the turn.

### 3.2 Final logs, validation, and certificate

```text
player_on_turn_finishing(turn):
    final_log = snapshot_local_log(turn)
    send_to_referee(FinalTurnLog(turn, self, final_log))

referee_on_final_log(message):
    if phase != COLLECTING or message.turn_id != current_turn:
        reject_as_wrong_turn_or_late(message)
    else:
        record_final_log(message.player, message.log)
        if every_participant_has_a_final_log():
            resolve_turn()

referee_on_final_log_deadline():
    for player in participants_without_final_logs():
        record_final_log(
            player,
            referee_generated_ai_log(player),
            attribution = REFEREE_GENERATED
        )
    resolve_turn()

resolve_turn():
    phase = RESOLVING
    accepted_entries, result = validate_and_resolve(
        authoritative_state,
        collected_logs
    )
    certificate = TurnCertificate(
        game = current_game,
        leadership = current_leadership,
        turn = current_turn,
        previous_result = previous_turn_result,
        accepted_entries = accepted_entries,
        result = result
    )
    certificate.signature = sign_as_current_referee(certificate)
    phase = CERTIFIED
    return_certificate_to_participants(certificate)
```

The certificate's canonical encoding, exact signature coverage, and whether it
also records rejected entries are unresolved.

### 3.3 Certificate gossip

```text
player_on_turn_certificate(certificate):
    verify_referee_signature(certificate)
    verify_game_and_leadership_context(certificate)
    verify_expected_turn_and_predecessor(certificate)

    if already_applied(certificate):
        ignore_duplicate(certificate)
    else:
        apply_shared_turn_result(certificate)
        gossip_to_other_participants(certificate)
```

In this draft, the player gossips the referee's certificate unchanged; peers
do not re-sign it. What a peer should do with a valid certificate for a future
turn, a missing predecessor, or a conflicting certificate needs a separate
recovery rule.

## 4. Decisions still needed

Before turning this draft into a wire protocol or implementation contract,
decide:

- which seats participate in a turn, and how roster changes take effect;
- turn timer and final-log collection durations, plus what acknowledgements or
  retries guarantee delivery;
- how revisions, duplicate logs, stale submissions, and conflicting messages
  are identified and handled;
- whether one invalid log entry rejects the whole log or only that entry, and
  whether rejected entries or reasons appear in the signed certificate;
- the canonical ordering/resolution rule for multiple players' entries;
- which certificate contents are public, private, or referee-only, and which
  peers are authorized to receive each payload;
- AI policy, inputs, deterministic behavior, and whether failure to submit is
  an acceptable proxy for absence;
- the exact certificate encoding and signature construction, and what checks
  recipients perform beyond verifying the referee's signature; and
- catch-up behavior for peers that miss a certificate, plus handling of
  conflicting signed results.

This is a design sketch, not a consensus protocol. It assumes the current
referee is trusted to adjudicate the turn and does not provide Byzantine-fault
tolerance or prove action legality to recipients.
