# Referee and turn protocol

Status: **Proposed semantic design; not a production wire specification**

The networking browser demo implements a prototype late-admission flow above
the mesh. Its JSON messages and browser persistence demonstrate the decisions
below but do not define a production-ready consensus protocol.

This document describes the game-level protocol above the
[game-agnostic mesh transport](../../net/README.md). It records behavior
captured by the current proposal separately from decisions that still need to
be made. It does not define protobuf messages, a cryptographic construction,
or implementation APIs.

The authority decision is in
[ADR 0030](0030-game-referee-and-leadership-voting.md).
Ready votes, final-log collection, turn certificates, and player-to-player
gossip are sketched in the companion
[game log and turn protocol](game-log-turn-protocol.md).

## 1. Scope and vocabulary

The mesh transports game messages as opaque application payloads. Application
messages may travel over direct links or through the transport's relay path;
the mesh does not interpret their meaning. Game-level turn gossip is distinct
from mesh neighbor gossip: it is application traffic, not `PeerAnnounce` or
`PeerGone`.

This proposal uses **referee** for the game role that holds the complete state
and adjudicates turns. The user description also calls this role the **leader**.
This document treats those terms as synonyms; if they are intended to be
separate roles, that distinction must be decided before implementation.

| Term | Meaning in this proposal |
|------|--------------------------|
| Game | One session with its own players, state, turns, and current referee. |
| Player / seat | A participant's identity and place in the game. Membership and identity binding are not yet specified. |
| Referee | The current peer with full-state visibility and authority to validate and sign turn results. |
| Move | A player's submitted action or order for a turn. |
| Turn result | The referee's accepted, rule-checked record of a move or resolved turn. Its precise scope is open. |
| Gossip | Application-layer exchange of authorized turn details among peers. |
| Leadership generation | A conceptual identifier that distinguishes one period of authority from another. Encoding and increment rules are open. |

## 2. Behavior captured by the proposal

The following statements reflect the current design direction:

1. A game has one current referee with access to the entire game state.
2. Referee selection or replacement requires an explicit quorum-based vote
   within the game. There is no automatic election on a timeout or disconnect.
3. If the referee leaves or becomes unavailable, the game pauses until that
   referee returns or players elect a replacement.
4. A player joining an existing game assumes its current referee; joining alone
   does not start an election.
5. Players send their moves to the referee. The referee validates and signs
   turn information, after which players gossip turn details to each other.
6. If a player is absent for an entire turn, the referee simulates an AI action
   for that seat.

These are role and lifecycle statements, not wire-level commitments. The open
questions in this document are intentionally not resolved by implication.

## 3. Safety and trust properties

The protocol should preserve these properties as its detailed rules are
decided:

- **Single recognized authority:** peers accept results only from the referee
  recognized for that game and leadership generation. A replacement must not
  become authoritative merely because one peer cannot reach the current
  referee.
- **Pause means no advancement:** while paused for referee absence, peers do
  not treat newly proposed moves as accepted turn results.
- **Explicit leadership transfer:** an election requires a quorum vote; time
  passing is not a vote.
- **Ordered results:** a signed result must be associated with its game and
  place in turn order so stale or duplicated results can be detected. The
  exact identifiers and duplicate-handling rules are open.
- **Privacy boundaries:** a peer gossips only information it is authorized to
  share. The referee's full-state view is not implicitly a broadcast payload.
- **Honest signature semantics:** a referee signature attributes and protects
  the signed statement; it is not presented as a mathematical proof of
  legality.

This proposal assumes players follow the protocol and trust the elected
referee's adjudication. It does not specify Byzantine-fault tolerance,
protection against a malicious referee, or a way for a quorum to prevent
collusion.

## 4. Lifecycle

The intended high-level transitions are:

```mermaid
stateDiagram-v2
    [*] --> InitialVote
    InitialVote --> Running: quorum selects referee
    Running --> Paused: referee leaves or is unavailable
    Paused --> Running: same referee returns before replacement
    Paused --> LeadershipVote: players explicitly initiate vote
    LeadershipVote --> Paused: no quorum or no usable state
    LeadershipVote --> Running: quorum selects successor and state is restored
```

This diagram does not define timeouts, vote rounds, or the state-recovery
mechanism.

### 4.1 Starting a game

The game must identify the first referee before accepting authoritative turns.
The current proposal uses a quorum-based leadership vote for this selection.
Whether that vote occurs during lobby setup or after entering the game is
unresolved.

Peers need a common understanding of the game identity, participating seats,
and selected referee. The identity/signature mechanism and whether the lobby
locks the electorate are not specified here.

### 4.2 Joining an existing game

A mesh join does not itself change game membership. The late peer requests a
snapshot containing the game id, current roster and epoch, elected leader and
term, and turn display state. It remains read-only while waiting for an
admission decision; the snapshot is not the referee's hidden state and does
not let the requester submit actions or vote in the current epoch.

The active leader proposes adding exactly one peer. Existing members
explicitly approve the proposed expansion by signing a domain-separated
statement bound to the game, old and next roster epochs, both canonical
rosters, the added peer, and the voter. The application persists one decision
per identity, game, and old epoch before sending an approval. A strict majority
of the old roster must approve; otherwise membership remains unchanged.

Quorum approval does not interrupt an in-progress turn. The old roster
completes and signs that turn, then the signed turn certificate and roster
change certificate activate the expanded roster at the boundary. The game id,
completed turn number, and last result are carried forward; the new epoch
starts with no prior leadership votes. A fresh election must activate before
the next turn opens. The admitted peer may vote in that election, but cannot
submit turn actions before it completes.

The demo coordinates one roster expansion at a time. The mesh remains
game-agnostic, and admission does not transfer complete hidden referee state.

### 4.3 Referee unavailable

When the referee leaves or is unavailable, the safe behavior is to pause turn
advancement. A transport timeout can indicate that a peer is unreachable, but
cannot establish that it has permanently left. The protocol therefore does
not use a timeout to elect a successor. How clients detect and display the
paused condition, and whether a temporary network loss pauses every peer or
only those unable to contact the referee, need further definition.

The networking demo replicates the latest verified, leader-signed checkpoint
to roster peers. It includes signed completed-turn and roster-transition
history, current actions and readiness, and the turn-coordinator checkpoint.
An existing roster member requests it on reconnect and installs it only after
checking the leadership proof, history chain, roster certificates, checkpoint
signature, and its persisted election vote. This restores the current turn
rather than waiting for its boundary.

A restarted current referee restores a verified checkpoint before publishing a
new checkpoint signed in the same term. A follower that receives cached state
while the referee is still unreachable restores its application state but
remains paused; reachability alone does not resume leadership. Without a valid
checkpoint, the game remains paused and uses the explicit election/recovery
path. Work newer than the latest checkpoint may be lost.

This is prototype behavior, not a production checkpoint format. Checkpoints
are replicated in memory, not persisted as durable game saves, and the full
history is sent in one mesh message. The mesh frame limit is 65,536 bytes; the
demo does not yet chunk history synchronization.

### 4.4 Explicit replacement vote

While paused, players may conduct an explicit quorum vote to select a
replacement. If no candidate reaches quorum, the game remains paused. A
replacement may resume only when it has the complete, current state needed to
adjudicate moves. In the demo, a successor can restore a roster peer's
checkpoint before the new-term coordinator resumes. A new leadership
generation should distinguish its messages from any messages from the prior
referee; the precise fencing rule is open.

After replacement, a returning former referee does not regain authority
automatically. A later change again requires an explicit vote.

## 5. Turn submission, validation, and gossip

The following is a semantic flow, not a finalized message sequence. The
companion [game log and turn protocol](game-log-turn-protocol.md) expands it
with ready votes, timer-driven closure, final-log collection, and certificate
gossip.

```mermaid
sequenceDiagram
    participant P as Player
    participant R as Current referee
    participant Q as Another player
    P->>R: Submit move for current game and turn
    R->>R: Validate against full state and game rules
    R-->>P: Signed accepted turn information
    P->>Q: Gossip authorized signed turn details
    Q->>Q: Check signer, game, leadership generation, and turn order
```

### 5.1 Move submission

A player sends its move to the current referee, not directly to another
player as an authoritative result. The request should be bound to the player's
seat, game, and intended turn. Retry identifiers and duplicate-submission
behavior are not specified yet.

The submission may contain private intent. It must not be forwarded to peers
unless the game explicitly permits that information to be shared.

### 5.2 Referee validation and signed information

The referee checks a move against the authoritative state and the game rules.
Invalid moves must not advance canonical state. The companion game-log draft
proposes one certificate for the accepted entries and resolved result of a
whole turn. This is a semantic proposal, not a wire-level decision. Whether
rejected entries or rejection reasons are also recorded remains open.

The signed statement should be bound to enough context to prevent reuse in a
different game, turn, or leadership period. Candidate context includes the
game identity, leadership generation, turn sequence, originating seat, and a
reference to the prior/resulting state. These are semantic design candidates,
not agreed field names or an encoding.

A signature lets a recipient check that the referee signed the received
statement and that it was not altered. It does not let a recipient infer that
the referee's validation was correct. Independent validation would require
the verifier to have the necessary state and rules, or a separately designed
proof.

### 5.3 Player-to-player gossip

After receiving signed turn information, players gossip the details to their
peers using game application messages. The transport may relay those messages
when a direct peer link is unavailable, but does not validate or re-sign them.

“Turn details” needs a privacy definition. It could mean public outcomes,
accepted orders, a player's private view, or some combination. The proposal
does not authorize broadcasting the referee's entire state or another
player's private information. A complete design must identify which recipients
may receive each part and how gossip avoids leaking it.

Recipients should check the signer, game, leadership generation, turn order,
and duplicate status before applying a result. What happens when two
different signed results conflict, or a recipient missed an earlier turn,
remains open.

## 6. AI action for an absent player

When a player is absent for an entire turn, the referee simulates an AI action
for that player's seat. The action then passes through the same rule-validation
and signed-result path as other turn information.

The signed record should make clear that the referee generated the action;
it must not appear as though the absent player submitted or signed it. The
referee's signature authenticates that attribution, but does not independently
prove that the selected AI action was fair or optimal.

The design still needs to define:

- what event or deadline means the player was absent for the *entire* turn;
- whether the AI runs once, can be retried, or can be overridden on return;
- which AI policy/version and inputs are used;
- whether AI behavior is deterministic and independently reproducible;
- which information the AI may use (the referee has full state);
- how the AI action and its consequences are shown to other players.

The simulation itself is proposed to be deterministic in
[ADR 0004](../sim/0004-deterministic-sim.md). That property alone does not
define the AI policy or make an AI decision independently reproducible when
other peers do not have the referee's full state.

## 7. Quorum vote semantics

Leadership change is a deliberate game action. A timeout, suspected failure,
or transport-level disconnect is not itself a vote. The protocol needs an
explicit record of who supported which candidate and enough evidence for peers
to verify that the required quorum was reached.

### 7.1 Implemented leadership-library contract

The `crates/networking/leadership` crate implements this limited v1:

- The game/lobby layer supplies a fixed `Roster` and its epoch. Quorum is a
  strict majority, `floor(N / 2) + 1`; an empty roster is invalid.
- All roster members are eligible candidates. A late joiner becomes a voter
  only after an old-roster majority certifies the next-epoch expansion.
- `RosterChangeCertificate` validates signatures from a strict majority of
  the old roster for adding exactly one member in the next epoch. The
  application still owns durable one-decision-per-epoch storage, turn-boundary
  activation, and construction of the new fixed-roster machine.
- A local election command is accepted only before initial leadership or while
  the machine is paused. Unreachability pauses an active referee but never
  starts a vote. The command carries the explicitly selected candidate.
- Each vote is bound to the game id, roster epoch, term, voter, and candidate.
  The caller-provided signer signs a versioned Protobuf statement with a
  leadership-specific domain. The corresponding term and local ballot must be
  durably stored before the library returns a signed vote for publication.
- A certificate contains unique, valid signatures for at least the roster
  quorum. It elects a successor but does not make that peer active; the
  successor must first report that it has restored the complete game state and
  broadcast a signed activation.
- A returning referee resumes only while the local state is still `Paused`.
  Reconnection does not cancel a vote already in progress. A missing quorum
  leaves the machine non-active in `Voting`.

The client owns mesh event processing, durable storage, signing keys, and
effect execution. The crate does not transfer state, validate turns, or
simulate AI. Certificates are term-scoped; the crate is not a consensus log
and does not claim Byzantine-fault tolerance or global single-leader safety
under arbitrary partitions and message delay. See the crate README for its
adapter contract and limitations.

The vote timeout/retry and game-abandonment policy are not implemented. The
game remains non-active if no certificate is reached. The game application
coordinates roster epochs and applies verified roster-change certificates.

## 8. State needed by a successor

Electing a new referee is not enough to continue play: the successor must
obtain the complete current state, including hidden information needed to
validate later moves. The networking demo now demonstrates same-roster
checkpoint recovery and signed-history verification, but it does not define a
production hidden-state transfer or durable storage protocol.

Gossiped turn details may be incomplete, player-specific, or intentionally
exclude hidden state. They must not be assumed to reconstruct the referee's
full state. Before implementation, choose and analyze a recovery model, for
example:

- a state handoff from the existing referee when it is available for a planned
  departure;
- replicated or escrowed state, with explicit storage, encryption, key
  custody, and availability rules;
- replay from a complete authoritative history plus all required initial
  hidden state and randomness; or
- pausing permanently / ending the game if the only full-state copy is lost.

These remain alternatives for production recovery. The demo's current
checkpoints contain its action/readiness/reducer state and signed history; they
are not a model for replicating private production game state. If every peer
loses its in-memory checkpoint, a quorum vote alone cannot recover the game.

## 9. Failure and recovery cases

| Situation | Behavior captured by this proposal | Still to define |
|-----------|------------------------------------|-----------------|
| Referee leaves during play | Pause turn advancement. | How departure is distinguished from transient loss; treatment of pending moves. |
| Same referee returns before replacement | Restore a verified checkpoint; resume only when the referee is reachable and the checkpoint is valid. | Durable recovery if all peer copies are lost; handling of work newer than the checkpoint. |
| Players vote for a replacement | Change authority only after an explicit quorum vote. | Electorate, threshold, candidate rules, state transfer, fencing. |
| Vote cannot reach quorum | Remain paused; do not elect automatically. | Whether/how players can retry or abandon the game. |
| Ordinary player misses an entire turn | Referee simulates and signs an AI action for that seat. | Absence deadline, AI policy, override and review behavior. |
| New mesh peer joins an active game | It receives signed history with a read-only leadership/turn snapshot; old-roster quorum approval and a signed turn boundary admit it for the next epoch, followed by a fresh election. | Production hidden-state transfer and recovery after missed activation. |
| Existing roster member reconnects | It requests and verifies the latest replicated checkpoint, including mid-turn reducer state. | Durable checkpoint storage and chunking history beyond one mesh frame. |
| Duplicate or reordered gossip | Recipients need to identify duplicates and respect turn order. | Exact IDs, buffering, retransmission, stale-message policy. |
| Conflicting signed results | A signature alone does not resolve which result is valid. | Whether to halt, investigate, validate, or apply a deterministic conflict rule. |
| Network partition | No timeout-based election. | Whether a reachable subset may continue with the referee, or the whole game pauses. |
| Old referee returns after replacement | It does not regain authority automatically. | Exact generation/fencing evidence and later re-election process. |

## 10. Identity, privacy, and limits

Game-level signatures must be associated with a game participant identity.
The mesh's `Envelope.from` identifies a transport message sender; it is not by
itself a signature over the game action or turn result. The identity binding,
signature algorithm, key lifecycle, and signed encoding require a separate
protocol/cryptography decision.

The referee's full-state access is an explicit trust choice. This proposal does
not hide that state from the referee, prove that the referee followed the
rules, or prevent a malicious referee from signing an incorrect result.
Nor does it specify encryption, secret sharing, zero-knowledge proofs, or
Byzantine-fault tolerance.

Turn gossip must respect the game's public/private information boundary. The
fact that a referee can see a value does not imply every peer is authorized to
receive it.

## 11. Open decisions

| Area | Question to resolve | Why it matters |
|------|---------------------|----------------|
| Initial selection | When is the first referee selected, and which players may vote? | No authoritative turn may start before peers agree on the referee. |
| Role naming | Are “referee” and “leader” synonyms? | Message and UI language must describe one consistent authority model. |
| Membership recovery | How should production clients recover if they miss the signed activation, or if leadership changes during an in-flight admission? | The demo supports one prototype transition at a time; it does not provide a replicated consensus log or activation retransmission protocol. |
| Election | Who may invoke the local election command, and what retry or abandonment policy applies when no quorum is reached? | The v1 library permits a command only before initial leadership or while locally paused, but does not manage UI authorization, timeouts, or retries. |
| Absence | What detects referee/player absence, and what deadlines apply? | Separates temporary network issues from a full-turn absence or departure. |
| Pause | What happens to pending submissions and partial turn work? | Prevents peers from disagreeing about which actions were accepted. |
| State recovery | How should production clients transfer or reconstruct complete hidden state? | The demo checkpoints are in-memory and do not define production privacy or durability. |
| Signed object | Does the companion draft's whole-turn certificate have the right scope, and should it include rejected entries or rejection reasons? | Determines what a signature claims and what peers gossip. |
| Verification | Do peers trust the referee's signature, independently replay actions, or verify another proof? | A signature does not establish rule validity. |
| Gossip/privacy | Which turn details are public, private to one player, or referee-only? | Prevents peer gossip from leaking hidden information. |
| AI | Which policy, inputs, determinism, attribution, and return/appeal behavior apply? | Affects fairness, reproducibility, and player expectations. |
| Partition | Can peers connected to the referee continue while others are paused, and what stronger consensus guarantees are required? | The v1 election reducer does not claim global single-leader safety under arbitrary partitions or delayed messages. |
| Reconnect | How do production clients catch up and reject stale results? | The demo implements signed checkpoint/history recovery for roster members, but not durable storage or chunked history. |

Resolve these decisions before defining wire messages or claiming that
signatures independently prove turn validity.
