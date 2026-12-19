# leadership

Game-level quorum leadership and referee selection above the game-agnostic
[`mesh`](../mesh) client. This crate owns election messages and the
leadership state machine; it does not own a mesh driver.

## Responsibilities

- Hold a fixed voter roster and calculate strict-majority quorum.
- Let every roster member stand as a candidate; the caller explicitly chooses
  the candidate when starting or joining a vote.
- Accept only explicit leadership votes; mesh reachability changes pause or
  resume the current referee but never start an election.
- Verify signed votes, aggregate a term-scoped quorum certificate, and reject
  lower-term messages after a higher term has been observed locally.
- Require the caller to durably store the local term and vote before the vote
  is signed and broadcast.
- Expose a state-ready activation gate for the elected referee.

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
- The elected peer calls `Input::StateRestored` only after it has recovered the
  full game state.

While a persistence effect is outstanding, the caller must queue other inputs
until it reports `StoragePersisted` or `StorageFailed`. The reducer does not
buffer mesh events internally. Failed `Mesh::send` calls are surfaced to the
caller; retry policy is also the caller's responsibility.

Election messages use this crate's versioned Protobuf schema and travel as
opaque application payload bytes. The concrete signer and verifier are
provided by the caller; this crate does not select a cryptographic algorithm.
The roster epoch is supplied by the game/lobby layer. Membership changes are
not supported inside this crate; a new roster requires a new machine and a
separately designed transition. Persisted state carries and validates both the
game id and roster epoch, so storage must return the record for that exact
scope.

Elections can be started only before initial leadership or while locally
paused. An unreachable referee never starts an election. If that referee
returns while still paused, it resumes; once a vote has started, reconnecting
does not cancel that vote. A vote without a certificate remains in the
non-active `Voting` state.

## Safety limits

Strict-majority certificates require an authenticated fixed roster and durable
one-vote-per-term records. Quorum guarantees are term-scoped: this crate is not
a consensus log, does not provide Byzantine-fault tolerance, and does not
prove global single-leader safety under arbitrary partitions or delayed
messages. Applications must not treat it as Raft or as protection from a
malicious referee. A quorum certificate only elects a successor; it does not
activate that peer until the caller confirms state recovery. The crate neither
transfers nor validates the hidden game state.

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
        Effect::ElectionCertified(certificate) => publish_certificate(certificate),
    }
}
```

## Testing

Run `cargo test -p leadership`. The state-machine tests use fake signing and
storage adapters and do not require WebRTC.
