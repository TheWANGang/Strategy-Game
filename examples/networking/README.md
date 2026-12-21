# Networking browser demo

This example combines the browser WebRTC mesh, quorum leadership, and turn
state machines. The mesh moves signed application messages; the game logic
decides which peer is leader, which turn is open, and whether a roster change
is allowed.

The protobuf-backed `netclient` implementation is the default. Add
`?legacy=1` to run the earlier JSON prototype for comparison. For example:

```text
http://127.0.0.1:8080/?identity=player-1&legacy=1
```

In the default mode, the library owns mesh processing, leadership, action signing
and relay, readiness, turn certificates, roster admission, and election
timers. The example supplies the browser identity, protobuf codec, durable
vote store, turn resolution, and application game state. The active referee
signs a protobuf snapshot containing the current roster and seats, its quorum
leadership proof, application action history, and generic turn-reducer
checkpoint. Roster peers cache the latest signed snapshot and can relay it to a
restarting peer. The client verifies the full signed history and persisted vote;
it keeps a game paused if the restored referee is unreachable. The 60-second
turn timer and 10-second missing-log timer demonstrate the application-owned
turn timers expected by the client API.

Snapshots contain a monotonic revision, the signed turn and roster history,
and any player-signed batches collected for the active turn. Receivers reject
stale snapshots and validate the history chain before using restored state.
An elected replacement collects cached snapshots from roster peers for up to
two seconds and restores from the newest verified revision received.
The same protobuf protocol is used for turn certificates and admission-boundary
history, including the signed batches needed to continue recovery after a late
roster change.

Use this demo to observe peer discovery and mesh topology, explicit quorum
leadership, ordered player action bundles, referee-signed turns, late-player
admission, leader reconnect grace and replacement elections, and leader-signed
checkpoints.

It is a protocol prototype, not a production multiplayer implementation.
The demo action resolver accepts every submitted action, and checkpoints are
held in memory rather than persisted as durable game storage.

## Identity and display name

The browser stores an Ed25519 demo identity in origin-local storage so the peer
id survives reloads. Select an identity slot with the `identity` query
parameter. Use a different slot for each tab that represents a different
player, for example:

- `?identity=player-1`
- `?identity=player-2`
- `?identity=player-3`

This example-only key storage is not a secure wallet or production identity
system.

Each slot has a random default alias. The alias is saved locally and shared
with connected peers. It can contain 1 to 31 characters. Edit it in the
**Connection** panel and select **Save alias**.

## Topology behavior

The topology diagram is one peer's current view. It is not a globally
authoritative graph.

- **Solid edge:** a directly confirmed and usable `sg` link.
- **Dotted edge:** reachability reported by another peer.
- **Dashed amber edge:** a local relay route.
- **Faded dashed edge:** a stale claim.

Topology snapshots are origin-signed and versioned by process incarnation and
revision. Direct-link claims are distinguished from peer-reported reachability
and relay routes. Gossip reports expire after three gossip intervals and remain
visible as stale claims while their history is retained. Peers do not reach
consensus on this view.

Mesh membership is independent of game membership. A peer can appear in the
topology without being in the game roster. It becomes a game participant only
after the roster approves an epoch transition.

The WebRTC mesh requires a signaling server for discovery and the first
handshake. Once the peer link is established, signaling is not used for game
play. One peer that cannot make a direct link to another can still communicate
through a relay path if it has a route through an intermediate peer.

## Run

Start the signaling service:

```sh
cargo run -p signaling -- --bind 127.0.0.1:9000
```

Build the browser package and serve this directory from localhost:

```sh
wasm-pack build examples/networking --target web --out-dir pkg
python3 -m http.server 8080 --directory examples/networking
```

Open `http://127.0.0.1:8080` in two or more tabs. Give every tab a different
identity slot, for example:

- `http://127.0.0.1:8080/?identity=player-1`
- `http://127.0.0.1:8080/?identity=player-2`

Enter the same signaling URL and room in each tab, then select **Connect**.
The tabs that see peers in the topology are ready to participate in a game.

## Demonstration walkthrough

### 1. Start a game

In one connected tab, select **Lock roster & start election**. This locks the
currently active mesh roster and begins a new game. The roster is the set of
peers that can nominate, vote, act, become leader, or approve admissions.
Peers visible only in the mesh are not automatically game participants.

### 2. Nominate and vote

Each peer can select **Nominate myself** to enter the election. The candidate
selector shows only self-nominated peers. Select a candidate and **Vote for
candidate**.

The browser persists the highest election term and ballot for each identity
before publishing it. A peer cannot vote twice in the same term. Every election
uses a strict majority:

```text
majority = floor(roster size / 2) + 1
```

A candidate needs a strict majority to activate. A tie or no-majority result
does not activate a leader.

The elected peer becomes the referee. It coordinates readiness, action bundles,
turn certificates, and turn progression.

### 3. Play a turn

While the turn is open, each roster member can use the turn form to add actions.
Actions remain in that player's local ordered buffer. They are not sent
individually and are not included in a shared checkpoint until the player
submits a complete bundle.

Select **Ready for next turn** to publish readiness. The referee waits for the
turn's players to submit their bundles and for the readiness state to allow
turn close.

At turn close, each player submits the complete ordered bundle to the referee.
The referee signs that bundle and sends it back, then the bundle is broadcast
as a signed value. Individual actions are never broadcast.

The referee issues a signed turn certificate containing:

- the game and turn context;
- the complete signed bundle set;
- the accepted actions;
- the turn result.

Peers verify the certificate and then verify each accepted action against the
signed bundles. A certificate that arrives before a bundle broadcast still
commits the exact action set. A later matching broadcast is an idempotent
duplicate.

The demo resolver accepts every submitted action. It demonstrates network and
reducer flow, not game-rule validation or AI log generation.

## Leadership states

| State | Meaning | Available controls |
|---|---|---|
| No game | No active game or game has not been discovered | **Lock roster & start election** after connecting |
| Awaiting election | Initial election has not produced a leader | **Nominate myself** |
| Voting | An election is in progress | Nominate or select a self-nominated candidate and vote |
| Active | The term has a quorum-elected leader | Turn actions and readiness |
| Paused | The current leader is unreachable | Wait for reconnect grace; then nominate manually |
| Elected, restoring | A quorum-elected replacement is validating state | No turn controls until activation |

The initial referee is not selected automatically. It is selected through the
same explicit election mechanism.

### Replacement elections

When the local mesh reports `PeerUnreachable` for the current leader, the demo
enters a paused state and starts a 10-second reconnect countdown. Receiving a
replacement vote alone does not start this timer.

- The timer starts per peer when that peer's mesh reports the leader stale.
- No successor is elected automatically when the timer expires.
- Expiry only enables manual nominate/vote controls.
- If verified leadership returns to Active before voting starts, the countdown
  is canceled.
- Once a replacement vote starts, reconnecting the former leader does not
  cancel it.

All replacement elections still require a strict-majority vote and verified
state before the successor can resume turns.

### Election retries

A replacement election automatically restarts after 15 seconds without quorum.
The timer is term-scoped and starts only for a replacement election, not an
initial election.

An election also retries immediately if every roster member has voted but no
candidate has strict majority. Retry nominations rotate deterministically using
the term and sorted roster. If the rotated candidate does not reconnect, any
roster member can explicitly self-nominate to start the retry.

## Late peer admission

To join an already-running game, connect a new identity in the same room. The
new peer requests a game snapshot.

The current leader sends:

- the signed turn and roster history;
- the current leadership state;
- a read-only turn snapshot;
- a proposal to add exactly one peer.

Every existing roster member must separately approve the proposal. Approval
signatures bind the game, old and new epochs, old and expanded rosters, added
peer, and voter. The browser persists one approval decision per identity,
game, and old epoch before publishing it.

A strict majority of the old roster must approve. With no quorum, the game
roster remains unchanged and the requester remains mesh-only.

An approved admission does not interrupt the current turn:

1. The old roster completes and signs the current turn.
2. The turn certificate carries the quorum roster certificate.
3. The roster expands at that signed turn boundary.
4. The established leader and term carry into the new roster.
5. The joiner is activated only after the boundary and election continuity
   checks pass.

Until activation, the joiner cannot act or vote. Peers reject the change if
they find invalid leadership, roster, or turn continuity. A conflicting newer
persisted election vote is not overwritten; that peer rejects the leadership
state instead.

## Reconnect and checkpoints

Roster peers replicate a leader-signed checkpoint after game-state or leadership
changes. Topology-only events do not advance the checkpoint sequence.

A checkpoint contains:

- the signed completed-turn and roster-transition history;
- referee-signed bundles already published for the current turn;
- readiness and the turn-reducer phase;
- the active leadership proof;
- the roster and roster epoch.

Unsubmitted local action drafts are not in shared checkpoints. Sends to
unreachable or not-yet-ready peers are coalesced to the latest checkpoint and
retried when the peer becomes reachable.

On reconnect, a roster peer requests a checkpoint. It restores only after
verifying the leadership proof, signed history chain, roster certificates,
checkpoint signature, and persisted election vote.

This supports mid-turn recovery, including restart of the current leader:

- A returning leader restores the checkpoint before publishing a newly signed
  checkpoint.
- Cached checkpoints from another peer do not unpause the game while the
  leader is still unreachable.
- If verification fails or no checkpoint is available, the game remains paused
  and requires the explicit replacement leadership flow.

Recovery data is held in memory by connected roster peers. It is not durable
game storage, and work newer than the latest replicated checkpoint can be lost.

The full history is sent in one mesh message whose frame limit is 65,536 bytes.
The mesh rejects oversized frames. This prototype does not chunk history
synchronization, so long-running games can eventually exceed the limit.

Application messages are versioned. All demo peers must run a compatible
revision. Identity, election, action, admission, and checkpoint messages use
the browser demo protocol; this is not a production wire schema.

The default path uses a protobuf game-message envelope. `?legacy=1` selects the
older JSON protocol; do not mix legacy and protobuf tabs in the same room.

## Query parameters

The `signaling` and `room` query parameters prefill the connection fields:

```text
?signaling=wss%3A%2F%2Fsignal.example&room=my-room
```

Editing either field updates the address bar without reloading the page. Other
parameters, such as `identity`, are preserved.

## GitHub Pages

CI publishes this demo for each branch that changes its networking code. Branch
slashes are replaced with hyphens in the published path:

`https://thewangang.github.io/Strategy-Game/networking-demo-<branch-slug>/`

For example, the `netv2` branch is published at
[`networking-demo-netv2`](https://thewangang.github.io/Strategy-Game/networking-demo-netv2/).
The networking workflow stores each build on `gh-pages` and asks the separate
Pages deployment workflow on `main` to publish the complete site. Branch
deletion cleanup runs from the default branch's workflow, so it only applies
once the networking workflow is present there.
The Pages build hosts only the browser app; to connect peers, run or provide a
signaling server reachable by all browsers and enter its WebSocket URL in the
Connection panel.

## Checks

```sh
cargo test -p leadership
cargo test -p mesh
cargo test -p turnstate
cargo test -p networking-demo
cargo check -p networking-demo
cargo check -p networking-demo --target wasm32-unknown-unknown
bash scripts/check-architecture.sh
```
