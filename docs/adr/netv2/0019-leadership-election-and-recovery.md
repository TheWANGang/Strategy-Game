# ADR 0019: Leadership: quorum election and encrypted recovery

Status: **Proposed**

See [ADR 0002](../multiplayer/0002-authority-voted-host.md) for the earlier
voted-host decision and [docs/net](../../net/README.md) for the game-agnostic
peer mesh.

## Context

The game uses a peer mesh, but hidden information means that one peer must be
trusted with the complete game state if a peer is to act as the game's
authority. A fixed-priority or reachable-peers-only election can create
competing authorities during a partition. Conversely, requiring a fixed
majority means a game must pause when that majority cannot communicate.

The previous authority direction is indexed as ADR 0010 (verified action log),
but that ADR and the other networking-v2 records are not present in this
checkout. This decision changes that authority direction: a leader is
authoritative for accepted commands and canonical state. It does not change the
mesh transport or claim to implement the protocol.

The previous host-disconnect decision identifies the same availability/privacy
tradeoff: losing the only full-state copy loses the game, while replicating
encrypted state allows recovery but lets a threshold of players collude to
reveal it. This decision chooses encrypted recovery and makes that threshold
explicit.

## Decision

### Authority and fault model

- Each game has at most one **valid active leader** at a time. The leader holds
  the current full state, accepts or rejects commands, and publishes committed
  results. Other peers hold public commit metadata, their own player view, and
  any encrypted recovery data they acknowledge storing.
- This protocol targets crash, restart, message loss, delay, duplication,
  reordering, and network partitions among peers that otherwise follow the
  protocol. It is not Byzantine-fault-tolerant. Signatures attribute messages;
  they do not stop a malicious quorum from signing conflicting statements or a
  trusted leader from cheating.
- A timeout is only a suspicion, not proof that a peer is dead. Safety comes
  from fixed-roster quorums, durable votes, log-freshness checks, and
  quorum-backed commits. Liveness requires a reachable quorum and a sufficiently
  stable network.
- A peer isolated from a newer term may temporarily believe an old leader is
  active. It cannot make globally valid updates without a quorum. Once a peer
  observes a higher certified term, it rejects messages from older terms.

### Session roster and candidates

- Before play starts, the lobby locks a roster of `N` peer identities and a
  session/roster digest. Every seated peer signs the same roster digest. The
  roster remains fixed for the game; a disconnected or departed peer still
  counts as a voter.
- All roster members are voters, whether or not they are candidates. A peer may
  declare itself an eligible candidate if it has the required protocol version,
  signing key, durable term/vote storage, a key share, and enough local storage
  to recover the game state. It need not already hold plaintext state.
  Self-declaration makes it a candidate, not a leader.
- The election quorum is `Q = floor(N / 2) + 1`. The denominator is always the
  locked roster, never the currently reachable or currently eligible peers.
  For two players, both must participate; if a majority is unavailable, the
  game pauses without a leader. For one seated peer, `Q = 1` and that peer is
  the only possible leader.
- Roster changes during a game are not supported by this decision. Adding or
  removing voters requires a future, explicit reconfiguration protocol with
  quorum-overlap guarantees; it must not silently change `N` or `Q`.

### Terms and election

- Each authority period has a monotonically increasing `term`. Every election,
  vote, leader announcement, log entry, acknowledgement, snapshot, and
  client-visible update is bound to the session digest and term. Terms and
  votes are persisted before replies are sent.
- On loss of leader progress, a peer may begin a campaign after a randomized
  timeout/backoff. A candidate proposes a higher term and sends a signed
  `VoteRequest` containing its identity, session/roster digest, term, and last
  log term/index/hash and highest committed index/hash.
- A voter grants at most one vote per term, and only if the request has the
  current session/roster digest, a higher or current permitted term, and a log
  at least as up-to-date as the voter's log under the consensus log-freshness
  rule. The voter compares the full last-log term/index, not only the
  candidate's committed index, and durably records its highest term and vote
  before signing a `Vote`.
- A candidate becomes **elected** only with a certificate containing votes
  from `Q` distinct roster members. Majority intersection, durable one-vote
  rules, and the log-freshness rule prevent two candidates from obtaining
  different certificates for the same term and preserve committed history
  across terms under the stated crash-fault model. If a term has no winner,
  candidates retry in a higher term after randomized backoff. A candidate may
  count its own vote if it is a roster member and has durably recorded it.
- A candidate is not yet an **active leader** when elected. It first recovers a
  valid committed state as described below, then announces `LeaderActivated`
  with its election certificate and recovered log root. It must not accept
  commands or publish state before activation.
- Election timeouts and backoff values are implementation parameters to be
  selected and tested. Heartbeats may help peers detect a lack of progress but
  do not grant authority and do not replace quorum certificates.

### Canonical log and command commits

- The active leader is authoritative for command validation and state
  transitions. A leader signature authenticates the decision; it does not prove
  that a command is legal. Any retained proof-carrying action rules must be
  specified separately and checked in addition to leader authority.
- A log record is bound to the session/roster digest, term, sequence number,
  previous record hash, command/event identifier, and encrypted payload hash.
  Client command IDs make retries idempotent. Peers reject records with a stale
  term, wrong previous hash, or conflicting committed prefix.
- State-bearing log payloads are encrypted. The leader sends a proposed record
  to peers; each peer verifies the public metadata and term, durably stores the
  ciphertext, then returns a signed `AppendAck` for that exact record hash.
  The leader advances the commit index according to the Raft-style rule: a
  current-term record stored by `Q` distinct roster members commits that record
  and its preceding prefix. Copies of an older-term record alone do not make
  that record committed.
- Clients treat an entry as accepted only when a valid commit certificate
  covers its index. The certificate identifies the committed index and prefix
  hash, and includes the `Q` distinct signed acknowledgements for the
  current-term record that advanced the commit index.
- The replication/election rules follow a crash-fault consensus protocol with
  Raft-style log matching and current-term commit rules; they are not an
  independent “vote, then trust the newest log” scheme. An implementation must
  specify the precise append, conflict-repair, and commit-index transitions
  before encoding the wire messages.
- A peer without quorum may retain a proposed record locally, but it is
  uncommitted: clients must not display it as accepted or advance canonical
  game state from it. A new leader preserves the committed prefix and may
  discard conflicting uncommitted suffixes.
- The rule for compacting or archiving commit certificates must retain enough
  evidence to validate reconnects and recovery.

### Encrypted backups and recovery

- Peers durably store encrypted committed log records. The leader also emits
  periodic encrypted snapshots at committed indices to reduce recovery time.
  Each snapshot binds the session/roster digest, term, committed index, log
  root, schema version, ciphertext hash, and key epoch.
- The initial game state must also be recoverable: the game does not begin
  accepting commands until the initial encrypted snapshot and recovery shares
  have durable acknowledgements from a quorum. This genesis checkpoint is the
  initial committed state, not a game command.
- A log record or snapshot is considered recoverably replicated only after
  `Q` peers acknowledge durable storage of its exact ciphertext hash. A
  committed entry is not accepted before its encrypted payload has this
  replication evidence. This synchronous replication can increase latency and
  make the game pause sooner, but ensures that an election quorum intersects
  the stored copy set.
- The full-state encryption key is protected by a `Q-of-N` threshold share
  scheme, with one share durably stored per roster member. Recovery shares are
  sent only to the leader named by a valid election certificate and are
  encrypted to that candidate. Peers must verify the certificate, session,
  term, candidate, and requested checkpoint before responding.
- The threshold protects against fewer than `Q` shares being combined. It does
  **not** prevent `Q` colluding players from reconstructing the key outside the
  protocol or revealing the hidden state. Share-release rules constrain honest
  clients; they are not a cryptographic barrier against a quorum that chooses
  to collude. Key rotation and the concrete encryption/secret-sharing
  construction require cryptographic review before implementation.
- Recovery proceeds only from an authenticated checkpoint and committed log
  tail. The elected candidate fetches ciphertext from peers, obtains enough
  shares, decrypts and verifies integrity, restores the snapshot, replays the
  committed tail, and checks the resulting log root. Only then may it announce
  activation and begin issuing updates.
- The snapshot and log replication quorums, election quorum, and key threshold
  are all based on the same fixed roster. Durable acknowledgements ensure an
  election quorum intersects each committed record's storage quorum. If storage
  or key shares have been lost, the candidate cannot activate; the game remains
  paused rather than silently falling back to an older state.
- Normal updates from the active leader are still filtered: public results go
  to all peers, while private views go only to their respective players. The
  full decrypted snapshot is never a normal broadcast.

### Message families and state flow

These are semantic message families, not a finalized protobuf schema. They
travel as game-level application payloads over the opaque mesh; the mesh itself
does not interpret or authorize them.

| Message family | Purpose | Required binding/evidence |
|----------------|---------|---------------------------|
| Roster lock | Establish the fixed electorate before play | Session digest, roster digest, signatures from every seated peer |
| Candidate ready | Declare willingness and required local capabilities | Session/roster digest, candidate identity, signature |
| Vote request / vote | Elect a candidate for a higher term | Term, candidate, last committed log identity, voter signature |
| Leader certificate | Prove election quorum | `Q` distinct signed votes for one term and candidate |
| Append / append acknowledgement / commit notice | Replicate encrypted log records and prove commitment | Term, index, previous hash, ciphertext hash, and `Q` durable acks |
| Snapshot offer / storage acknowledgement | Advertise a recoverable checkpoint | Checkpoint metadata, ciphertext hash, committed index, durable receipt |
| Recovery share request / response | Release key material to a certified successor | Leader certificate, candidate, session, term, checkpoint; response encrypted to candidate |
| Leader activation | Announce successful state restoration | Election certificate, recovered committed index and log root, candidate signature |

### Handoff, reconnect, and pause behavior

- A graceful handoff uses the same election and recovery rules as crash
  recovery. The current leader stops committing at a certified log index; the
  successor catches up, recovers state, and activates under a higher term.
  The old leader cannot reclaim authority merely by reconnecting.
- A reconnecting peer reports its last committed term/index/hash. It catches up
  only from certified committed records or an authenticated snapshot, rejects
  lower-term updates, and resubmits only commands that lack a commit receipt.
- When a quorum is unavailable, no candidate can become active and no new
  command can become committed. The UI reports a paused/recovering state and
  distinguishes pending commands from accepted ones.
- If an elected candidate cannot retrieve a quorum-replicated checkpoint or
  enough key shares, it remains inactive. It may retry recovery from another
  certified checkpoint; if it cannot recover, a later election is required.
  There is no unverified rollback or automatic restoration from one peer's
  private copy.

## Identity and security requirements

- Every roster lock, vote, log acknowledgement, commit certificate, snapshot
  receipt, and recovery-share response must be authenticated by a key bound to
  the roster identity. Signatures cover the session/roster digest and all
  term/index/hash fields relevant to the message.
- The current [mesh wire specification](../../net/wire.md) says transport
  messages are not signed and notes that signaling can rewrite SDP/DTLS
  fingerprints. The identity binding and end-to-end signature requirements
  for gameplay consensus must be resolved before relying on peer IDs for
  election safety. A claimed `from` field or DTLS channel alone is insufficient.
- The protocol assumes honest crash-fault peers and a trusted elected leader.
  It does not protect against a malicious leader changing outcomes, a
  malicious quorum signing conflicting data, or a majority colluding to reveal
  hidden state. Stronger Byzantine guarantees require a separate consensus and
  game-verification design.

## Consequences

- The hostless verified-log authority direction indexed as ADR 0010 is
  superseded by an elected authoritative leader. The old voted-host ADR remains
  historical; its trust tradeoff still applies.
- The `client` runtime owns follower and leader behavior after the lobby locks
  the roster. A separate `host` crate is not required.
- `lobby` must produce one authenticated, immutable session roster. It does not
  run elections after handing the roster to the client runtime.
- The game protocol needs signed election, append, commit, backup, recovery,
  and activation messages. The existing transport `Envelope` remains opaque to
  game authority messages; this decision does not change the mesh transport.
- Every committed state update incurs quorum replication, increasing latency
  and reducing availability during partitions. Losing quorum pauses the game.
- Peers that acknowledge replication hold encrypted state; every roster
  member holds a key share. Fewer than `Q` shares do not reveal the key, but
  `Q` colluding peers can decrypt it. The active leader also sees all hidden
  information and may cheat.
- Durable term/vote storage and encrypted backup storage are required on every
  peer that is to vote or serve as a recovery source.

## Alternatives considered

- **Elect from currently reachable peers:** improves local availability but
  allows disjoint partitions to elect independent leaders. Rejected.
- **Select a leader by peer-ID priority without quorum:** deterministic but
  cannot distinguish a failed peer from a partition and does not fence an old
  leader. Rejected.
- **Replicate plaintext state to every peer:** easy failover, but exposes all
  hidden information to every player. Rejected.
- **Keep only a leader's plaintext state and transfer it manually:** preserves
  secrecy but cannot recover after an unplanned loss of that leader. Rejected.
- **Use a dedicated coordinator or lease service:** can serialize leadership
  but adds an always-available trusted service and bounded-clock/lease concerns.
  Rejected for the current peer-hosted game.
- **Byzantine-fault-tolerant consensus:** could tolerate some malicious peers,
  but requires a different quorum model and substantially more protocol work.
  Out of scope for this decision.

## Open questions before implementation

1. What election timeout/backoff values work for the supported transports and
   platforms?
2. Which reviewed cryptographic construction and implementation provide
   authenticated encryption, per-peer share protection, and `Q-of-N` recovery?
   How are keys rotated after compromise?
3. What durable-storage guarantees can browser and native clients make, and
   what UI/repair path applies when a peer loses its term, vote, ciphertext, or
   key share?
4. How do the missing proposed ADRs for verified logs, hidden-state proofs,
   persistence, and turn rules compose with leader authority?
5. Is crash-fault consensus sufficient for this friends-only trust model, or
   does the game require a separate Byzantine/malicious-leader threat model?

## Implementation acceptance criteria

- Model tests show that disjoint roster subsets cannot both obtain a strict
  majority, that each voter durably votes at most once per term, and that
  concurrent candidates cannot commit conflicting histories.
- A leader cannot acknowledge an update as accepted without a commit
  certificate containing `Q` durable acknowledgements for its ciphertext hash.
- Election and recovery simulations cover leader loss, partitions, stale
  reconnects, conflicting uncommitted suffixes, unavailable snapshots,
  missing shares, and interrupted recovery.
- Protocol tests reject altered signatures, wrong roster/session digests,
  stale terms, replayed share requests, duplicate acknowledgements, corrupt
  ciphertext, and uncommitted log entries.
- A documented review confirms the exact fault assumptions and cryptographic
  limitations above before any production implementation.
