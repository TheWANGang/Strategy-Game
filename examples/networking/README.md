# Networking browser demo

This example runs the browser WebRTC transport and peer mesh, then layers the
quorum leadership and turn-state reducers over mesh application messages. The
topology is the local peer's current view; it is not a globally authoritative
graph. Mesh membership is independent of the game roster: new mesh peers are
not game participants until the current roster approves an epoch transition.

Topology snapshots are origin-signed and versioned by process incarnation and
revision. The graph distinguishes locally verified or reciprocally reported
direct links from peer-reported reachability and local relay routes. Reports
expire after three gossip intervals and remain visible as stale claims; this
eventual view is not consensus.

The browser stores an Ed25519 demo identity in origin-local storage so the
peer id survives reloads. Identity slots are selected with the `identity`
query parameter; use different slots for multiple tabs from the same browser,
for example `?identity=player-1` and `?identity=player-2`. This is example-only
key storage, not a secure wallet or production identity system.
Each identity slot also gets a random default player alias, which is saved in
local storage and shared with connected peers. Edit it in the Connection panel;
aliases can contain 1 to 31 characters.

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

Open `http://127.0.0.1:8080` in two or more browser tabs. Use the same signaling
URL and room in each tab, but give each tab a different identity slot, such as
`http://127.0.0.1:8080/?identity=player-1` and
`http://127.0.0.1:8080/?identity=player-2`. Connect the peers, then start a
game from one tab. Each peer can nominate themselves; only self-nominated peers
appear as candidates for other roster members to vote for. Candidates also
cast their own ballot. The elected peer coordinates referee-signed action
bundles, readiness, and turn certificates. Added actions stay in the player's
local ordered buffer during the turn. At turn close, each player submits the
complete bundle to the referee for signature, then broadcasts that signed
bundle; individual actions are never broadcast. The referee-signed turn
certificate also carries the complete signed bundle set, so a certificate
arriving before a bundle broadcast still commits the exact signed actions; a
later matching broadcast is treated as an idempotent duplicate. Peers commit
accepted actions only after verifying the signed turn certificate and checking
its accepted actions against the signed bundles.
To join an already-running game, connect another peer to the same room. The
current leader sends it the signed turn history and a read-only
leadership/turn snapshot, then proposes admission. Each existing member must
explicitly approve; approvals are signed and saved with the browser identity.
Quorum approval does not interrupt the current turn: the roster expands at its
signed turn boundary, carrying the established leader and term into the new
roster. Peers verify the old-roster leadership proof, quorum-certified
admission, and leader-signed turn boundary before accepting that continuity.
Until activated, the joiner cannot act or vote. A missing quorum leaves the
game roster unchanged. A conflicting newer persisted election vote is not
overridden; that peer rejects the leadership state instead.

An identity already in the roster follows a separate recovery path. Roster
peers replicate the leader-signed checkpoint after game-state or leadership
changes. Topology-only events do not advance the checkpoint sequence. The
checkpoint contains the signed completed-turn and roster-transition history,
referee-signed bundles already published for the current turn, readiness, and
the turn-reducer phase. Unsubmitted local action drafts are not part of shared
checkpoints. Transient sends to
unreachable or not-yet-ready peers are coalesced to the latest checkpoint and
retried when the peer becomes reachable. On reconnect, the peer requests a
checkpoint; it restores only after checking the leadership proof, history
chain, roster certificates, checkpoint signature, and its persisted election
vote. This supports mid-turn recovery, including a restarted current leader. A
returning leader publishes a newly signed checkpoint after restore; cached
checkpoints from other peers do not by themselves unpause a game while the
leader is still unreachable. If recovery cannot be verified or no checkpoint
is available, the game remains paused and requires the explicit leadership
recovery path.

When a current leader becomes unreachable, the demo keeps the game paused and
shows a 10-second reconnect countdown. Each roster member starts its timer when
its local mesh emits `PeerUnreachable` for the leader; receiving a replacement
vote alone does not start the countdown. That member must wait 10 seconds from
the mesh's stale decision before nominating or voting. Timer expiry only enables
the manual election controls; it never elects a successor automatically. If
the current leader's state is verified and leadership
returns to Active before a replacement vote starts, that member's countdown is
canceled. Once a replacement vote starts, reconnecting does not cancel it. A
replacement election automatically restarts in a new term after 15 seconds
without quorum. Any election immediately retries when every roster member has
voted but no candidate has a strict majority. Retries rotate to a deterministic
roster member, who self-nominates in the next term; if they do not reconnect,
any roster member can self-nominate to start that retry. Other peers see only
self-nominated candidates and vote for one of them. Every replacement still
needs a strict-majority vote and state recovery before it can resume turns.

Recovery data is held in memory by connected roster peers; it is not durable
game storage. The full history is sent in one mesh message, whose frame limit
is 65,536 bytes. The mesh rejects oversized frames, and this prototype does not
chunk history synchronization, so long-running games may eventually need a
separate chunked-history protocol. Application messages are versioned; all demo
peers must run a compatible revision.
The `signaling` and `room` query parameters prefill the connection fields, for
example `?signaling=wss%3A%2F%2Fsignal.example&room=my-room`. Editing either
field updates the address bar without reloading the page and preserves other
query parameters such as `identity`.

The demo's action resolver accepts every submitted action; it demonstrates
network and reducer flow, not game-rule validation or AI log generation.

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
