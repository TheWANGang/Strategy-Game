# Networking demo

This browser example is a hands-on demo of the `netclient` Rust library. The
library owns peer networking, leadership, turn coordination, signed action
batches, readiness, and roster admission. The example supplies browser
transport and identity adapters, an example-local protobuf codec, game
actions, turn resolution, and application state.

There is one runtime: the `netclient`-backed protobuf client. The game-specific
protocol lives in `proto/client.proto`; the shared mesh transport remains
game-agnostic. This is a prototype protocol and does not provide compatibility
with older demo builds.

## Run it

Start the signaling service:

```sh
cargo run -p signaling -- --bind 127.0.0.1:9000
```

Build the browser package and serve this directory:

```sh
wasm-pack build examples/networking --target web --out-dir pkg
python3 -m http.server 8080 --directory examples/networking
```

Open the page in two or more tabs. Each tab gets its own identity slot by
default, retained across reloads in that tab. To select a persistent named key,
set the `key` query parameter:

```text
http://127.0.0.1:8080/?key=1
http://127.0.0.1:8080/?key=2
```

Enter the same signaling URL and room in each tab, then select **Connect**.
The `signaling` and `room` query parameters can prefill those fields. The
older `identity` query parameter remains an alias for `key`. The browser
creates and stores an Ed25519 demo identity per key; this storage is for
demonstration only, not a secure wallet or production identity system.

## Walkthrough

1. **Connect peers.** The mesh view shows this browser's local topology.
   Solid lines are direct links, dotted lines are peer-reported reachability,
   dashed amber lines are relay routes, and faded dashed lines are stale
   reports. Mesh peers are not automatically members of a game.
2. **Start a game and elect a referee.** Select **Lock roster & start
   election** to start with the currently connected peers. Players nominate
   themselves and vote for a nominated candidate. The library requires a
   quorum to activate a referee and reports leadership and election timing
   through client events.
3. **Play a turn.** Add ordered actions to your local draft, then set readiness.
   When the turn closes, each player submits the complete action batch to the
   referee. The referee signs and broadcasts the batch, resolves the turn, and
   publishes a signed turn certificate.
4. **Admit a late player.** Connect another identity in the same room. The
   active referee sends an application snapshot and proposes a roster change.
   Existing roster members approve it; activation occurs at the signed turn
   boundary, so the new player joins the next turn.

The demo resolver accepts every submitted action and supplies no game rules.
The referee's example turn timer is 60 seconds; missing-log collection has a
2-second fallback for peers that do not submit. Turns resolve as soon as all
player batches arrive. These are application-level choices, not networking
library policy.

## Recovery and ownership

The application signs protobuf snapshots containing its action history and the
client's restorable game state, including signed turn history, pending signed
batches, leadership proofs, and the generic turn-reducer checkpoint. Roster
peers relay the latest snapshot to reconnecting peers. A newly elected referee
collects peer snapshots for up to two seconds, validates the selected state
with `netclient`, restores the turn reducer, and only then confirms activation.
The client also validates restored leadership against its persisted election
vote.

The browser example owns snapshot format, snapshot signing, and application
history validation. `netclient` owns the networking and turn-state rules and
exposes explicit restore/validation operations; the demo does not duplicate
the library's election or turn coordination logic.

Snapshots are cached in memory by connected peers, not persisted as durable
game storage. Recovery may lose changes newer than the latest replicated
snapshot. The mesh frame limit is 65,536 bytes; this prototype sends history
in a single snapshot and does not chunk large histories.

## Checks

```sh
cargo test -p networking-demo
cargo check -p networking-demo
cargo check -p networking-demo --target wasm32-unknown-unknown
bash scripts/check-architecture.sh
```
