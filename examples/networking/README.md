# Networking browser demo

This example runs the browser WebRTC transport and peer mesh, then layers the
quorum leadership and turn-state reducers over mesh application messages. The
topology is the local peer's current view; it is not a globally authoritative
graph. Mesh peers may connect or disconnect while the game electorate remains
fixed for the active game.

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
game from one tab. Other roster members can vote for the proposed candidate.
The elected peer coordinates action logs, readiness, and turn certificates.

The demo's action resolver accepts every submitted action; it demonstrates
network and reducer flow, not game-rule validation or AI log generation.

## GitHub Pages

CI publishes this demo for each branch that changes its networking code. Branch
slashes are replaced with hyphens in the published path:

`https://thewangang.github.io/Strategy-Game/networking-demo-<branch-slug>/`

For example, the `netv2` branch is published at
[`networking-demo-netv2`](https://thewangang.github.io/Strategy-Game/networking-demo-netv2/).
The Pages build hosts only the browser app; to connect peers, run or provide a
signaling server reachable by all browsers and enter its WebSocket URL in the
Connection panel.

## Checks

```sh
cargo test -p mesh
cargo test -p networking-demo
cargo check -p networking-demo
cargo check -p networking-demo --target wasm32-unknown-unknown
bash scripts/check-architecture.sh
```
