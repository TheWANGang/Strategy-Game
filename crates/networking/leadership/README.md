# leadership

Game-level quorum leadership and referee selection above the game-agnostic
[`mesh`](../mesh) client. This crate owns election messages and the
leadership state machine; it does not own a mesh driver.

## Responsibilities

- Hold a fixed voter roster per machine and calculate strict-majority quorum.
- Require candidates to nominate themselves and cast their own ballot before
  other votes can count toward electing them.
- Accept only explicit leadership votes; mesh reachability can pause the
  current referee but cannot resume it or start an election by itself.
- Verify signed votes, aggregate a term-scoped quorum certificate, and reject
  lower-term messages after a higher term has been observed locally.
- Require the caller to durably store the local term and vote before the vote
  is signed and broadcast.
- Expose a state-ready activation gate for the elected referee.
- Export and verify signed active-leadership proofs for application recovery.
- Validate a strict-majority certificate that adds exactly one member in the
  next roster epoch.

## Not responsible for

Turn validation, signing turn results, AI behavior, complete game-state
recovery, cryptographic key storage, or driving `Mesh::next_event()`.

## Integration

The client owns `Mesh` and its event loop. It passes mesh events and local
commands to `LeadershipMachine::handle`, then performs the returned effects:

- `PersistState` must complete durably before being passed back as
  `Input::StoragePersisted`. Restore that saved state when rebuilding the
  machine; a saved ballot can be re-signed and retransmitted, but not changed.
- `SendTo` is sent with `Mesh::send`.
- `StateChanged` is exposed to the UI/game layer.
- `CandidateNominated` identifies a roster member's self-nomination.
- `ElectionSplit` is emitted when every roster member voted in an election
  and no candidate has a strict majority. The designated retry
  candidate must self-nominate in the next term with
  `Input::RestartElection`; timeout policy remains with the caller.
- The elected peer calls `Input::StateRestored` only after it has recovered the
  full game state. A paused current referee calls
  `Input::CurrentRefereeRestored` only after its same-term state checkpoint is
  verified and installed.

While a persistence effect is outstanding, the caller must queue other inputs
until it reports `StoragePersisted` or `StorageFailed`. The reducer does not
buffer mesh events internally. Failed `Mesh::send` calls are surfaced to the
caller; retry policy is also the caller's responsibility.

Election messages use this crate's versioned Protobuf schema and travel as
opaque application payload bytes. The concrete signer and verifier are
provided by the caller; this crate does not select a cryptographic algorithm.
The roster epoch is supplied by the game/lobby layer. A
[`RosterChangeCertificate`](src/membership.rs) validates domain-separated
signatures from a strict majority of the old roster for adding one peer in
exactly the next epoch. `LeadershipMachine::install_roster` applies an
already-certified one-peer expansion while preserving the active referee and
term; its caller must durably save the vote-free baseline for the new epoch
before installation. The generic reducer does not sequence the transition or
know about turn boundaries. The `client` crate owns that sequencing and the
durable roster-approval contract. Standalone callers must persist one approval
decision per game and old epoch before publishing a signature, as the browser
demo does. Persisted election state carries and validates both the game id and
roster epoch, so storage must return the record for that exact scope.

Elections can be started only before initial leadership or while locally
paused. `StartElection` and `RestartElection` require the local peer as the
candidate, so those inputs always self-nominate. During an election, a peer may
cast its one ballot for itself or for a peer returned by
`nominated_candidates()`. Votes for a candidate do not count toward a quorum
until that candidate has self-nominated. Certificates must include the
candidate's signed self-nomination. An unreachable referee never starts an
election. Reachability alone does not resume a paused referee; the caller must
first restore and verify application state, then send `CurrentRefereeRestored`
for the same term. Once a vote has started, reconnecting does not cancel that
vote. A vote without a certificate remains in the non-active `Voting` state.
The caller may restart a fully split election or an expired replacement
election with `Input::RestartElection`, which persists the next term and local
self-vote before sending it.

## Safety limits

Strict-majority certificates require an authenticated fixed roster and durable
one-vote-per-term records. Roster-change certificates prove only that the old
roster approved one membership expansion; durable one-decision-per-epoch
storage remains the application's responsibility. Quorum guarantees are
term-scoped: this crate is not a consensus log, does not provide
Byzantine-fault tolerance, and does not prove global single-leader safety
under arbitrary partitions or delayed messages. Applications must not treat
it as Raft or as protection from a malicious referee. An election certificate
only elects a successor; it does not activate that peer until the caller
confirms state recovery. The crate neither transfers nor validates the hidden
game state. `active_proof` and `verify_active_proof` expose the existing
activation certificate for applications that implement their own signed
checkpoint and history-recovery protocol.

## Minimal reducer flow

The client remains the sole owner of the mesh loop and executes effects in
order. Persistence is acknowledged only after the storage adapter confirms a
durable write:

```rust,ignore
let effects = machine.handle(Input::MeshEvent(event), &signer, &verifier)?;
for effect in effects {
    match effect {
        Effect::PersistState(state) => {
            storage.save(&state).await?;
            let follow_up = machine.handle(
                Input::StoragePersisted(state),
                &signer,
                &verifier,
            )?;
            queue_effects(follow_up);
        }
        Effect::SendTo { peer, payload } => mesh.send(peer, &payload).await?,
        Effect::StateChanged(state) => publish_state(state),
        Effect::CandidateNominated { term, candidate } => publish_nominee(term, candidate),
        Effect::ElectionSplit { term } => restart_split_election(term)?,
        Effect::ElectionCertified(certificate) => publish_certificate(certificate),
    }
}
```

## Testing

Run `cargo test -p leadership`. The state-machine tests use fake signing and
storage adapters and do not require WebRTC.
