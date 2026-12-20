# ADR 0030: Game referee and quorum-voted leadership

Status: **Proposed**

The detailed lifecycle and turn flow are in
[the referee and turn protocol specification](referee-turn-protocol.md).
The peer mesh remains game-agnostic; see [the transport
specification](../../net/README.md).

## Context

The peer mesh moves opaque application messages. It does not interpret game
actions, decide which peer is authoritative, or validate a game state
transition. Those responsibilities belong to a game-level protocol.

The game contains hidden information. A peer that must validate actions against
the complete state needs access to information that other players should not
necessarily see. The game therefore has a **referee**: one player-selected peer
that can view the entire game state and act as the authority for turn
validation.

Players need a way to replace a referee who leaves, but absence alone must not
silently transfer authority. A timeout cannot distinguish a failed peer from a
partitioned peer. The game should stop advancing while its referee is absent,
then either resume under that referee or change leadership through an explicit
quorum vote made within the game.

## Decision

### Referee and trust

- Each game has one current referee. The referee can view the full game state,
  validate submitted moves, and produce the authoritative turn result.
- Referee selection and replacement use an explicit quorum-based leadership
  vote. Loss of contact, a timeout, or a peer's departure does not by itself
  elect a replacement.
- Each `LeadershipMachine` uses one fixed roster epoch and strict-majority
  threshold (`floor(N / 2) + 1`). A late mesh peer is not a game participant
  until the current roster approves an explicit transition to the next epoch.
  Any roster member may be selected as candidate.
- An election starts only through an explicit command before initial
  leadership or while locally paused. The library persists a voter's term and
  ballot before signing or publishing that ballot.
- A player joining an existing game accepts its current referee; joining alone
  does not trigger a new election.
- The referee is trusted with hidden information and with the authority to
  approve state transitions. A referee may therefore have an informational and
  adjudication advantage over other players.

### Late game admission (networking demo)

- A late peer requests an application-level game snapshot. It receives the
  current game id, roster epoch, elected leader/term, and turn display state;
  this is not a transfer of hidden referee state or authority to act.
- The active leader proposes adding exactly one peer. Each existing member may
  explicitly approve the same transition. Approval signatures bind the game,
  old and next epochs, old and expanded rosters, added peer, and voter. The
  browser demo persists one approval decision per identity, game, and old
  epoch before publishing its signature.
- A strict majority of the old roster must approve. Without quorum, the roster
  remains unchanged and the requester stays a mesh peer only.
- An approved transition does not interrupt the current turn. The old roster
  completes and signs that turn; the turn certificate and quorum proof then
  activate the expanded roster at the boundary. The game id and turn history
  continue, while leadership election state is rebuilt for the next epoch.
- The expanded roster must complete a fresh election before the next turn
  opens. The admitted peer may vote in that election, but cannot submit turn
  actions before leadership is active.

### Turns and signatures

- Players submit their moves to the current referee.
- The referee checks each move against the current game state and rules, then
  signs the resulting accepted turn information.
- Players gossip the signed turn details to one another over the game
  application layer. The transport carries these as opaque application
  payloads.
- The referee simulates an AI move for a player who is absent for an entire
  turn. The resulting record identifies the action as referee-generated rather
  than player-submitted.
- A signature authenticates the referee's statement and detects modification.
  It does **not** by itself prove to another player that the move was legal or
  that the referee followed the rules. Independent verification would require
  additional game-state validation or a separately specified proof mechanism.

The [companion game-log and turn draft](game-log-turn-protocol.md) proposes one
certificate for the accepted entries and resolved result of a whole turn.
That semantic choice is still proposed; the exact signed contents, encoding,
and cryptographic construction are not fixed here.

### Referee absence and replacement

- When the active referee leaves or becomes unavailable, game progression
  pauses. No new turn becomes authoritative while the game is paused.
- The networking demo replicates the latest verified, leader-signed checkpoint
  to roster peers. A returning roster member validates the leadership proof,
  signed turn and roster history, checkpoint signature, and its persisted
  election vote before restoring current actions, readiness, and reducer phase.
- A restarted current referee restores a verified checkpoint before publishing
  a new same-term signed checkpoint. Followers receiving cached state while
  that referee is still unreachable remain paused; reachability alone does not
  resume leadership.
- A replacement takes authority only after an explicit quorum vote. Once a
  replacement is established, the former referee cannot resume authority merely
  by reconnecting; a later change requires another explicit vote.
- The demo's new leader may restore the replicated checkpoint before continuing
  the turn under its new term. The leadership crate still does not acquire or
  validate application state; this recovery behavior belongs to the demo.
- Checkpoints are held in memory, not persisted as durable game saves. The
  full signed history is sent in one mesh message (maximum frame size 65,536
  bytes), and the prototype does not implement chunked history synchronization.
  Work newer than the latest replicated checkpoint may be lost.

The initial referee is also selected through a quorum-based vote. The
`leadership` library exposes the certificate and activation handshake, but it
does not acquire or verify the successor's game state. Its term-scoped
certificates are not a consensus log and do not provide Byzantine-fault
tolerance or global single-leader safety under arbitrary partitions.

## Consequences

- The game can keep hidden information away from most players during ordinary
  play, but all players must trust the referee with full-state access and
  authoritative decisions.
- A referee's departure interrupts play. Availability depends on the referee
  returning or the players reaching quorum and making complete state available
  to a successor.
- Signed results can be attributed to a referee and checked for modification,
  but they are not independent evidence of correctness.
- The game-level protocol needs identities and signatures bound to game
  membership, ordered turn records, quorum-vote semantics, and a policy for
  private versus gossipable turn details. The networking demo implements a
  prototype JSON admission protocol; it is not a production wire schema or
  complete consensus protocol.
- The `leadership` crate implements the election/lifecycle slice only.
  `client` must still execute its persistence and mesh-send effects; turn
  validation, signed turn results, AI behavior, and state recovery remain
  outside the implementation.
- The lobby and client documentation must distinguish mesh membership from
  game leadership and voting membership. The transport's `AppPayload` remains
  opaque.
- AI actions can keep an absent player's seat participating, but their policy,
  reproducibility, and disclosure rules affect fairness and must be specified.

## Alternatives considered

- **Elect a replacement automatically after a timeout:** rejected. A timeout
  indicates suspected absence, not consent to transfer authority; it can also
  split a partition into competing leadership views.
- **Continue turns without an available referee:** rejected. Other peers do not
  have the full state required by this authority model to validate turns.
- **Treat a referee signature as a proof of legality:** rejected as an
  unsupported claim. A signature identifies the signer and signed bytes; it
  does not establish that the signed decision follows the game rules.
- **Replicate production hidden state to every player:** not selected. This
  would simplify failover but expose hidden information. The demo replicates
  its own action/readiness/reducer state and is not a production hidden-state
  model. Any production recovery design must make its privacy and availability
  trade-offs explicit.
- **Use a fully peer-validated protocol with no trusted referee:** not selected
  by this proposal. It would require a separate design for validating actions
  when no individual peer has all the information.

## Open questions

The linked [protocol specification](referee-turn-protocol.md#open-decisions)
tracks unresolved details, including production hidden-state recovery,
signed-result semantics, player privacy during gossip, and AI behavior. The
demo's checkpoint and roster-transition behavior is a prototype decision, not
a substitute for resolving production membership, persistence, and partition
semantics.
