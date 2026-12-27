# network

Connects this peer to the others in a room. This is the crate that a game uses.

Decision: [ADR 0054](../../../docs/adr/netv3/0054-network-client.md).

## Responsibilities

- Find peers with [`signaling`](../signaling/README.md), and connect to that server again
  after a loss.
- Make the connections that [`mesh`](../mesh/README.md) asks for with
  [`transport-rtc`](../transport-rtc/README.md), and close those it does not want.
- Learn who the other peers are with [`identity`](../identity/README.md).
- Open the channels of the other subsystems, and hold their messages back until the other
  peer is known.

## Not responsible for

Deciding whom to connect to: that is up to `mesh`. Passing messages on for others, choosing
the leader, who belongs to a game, or what messages mean.

## Depends on

`crypto`, `identity`, `mesh`, `peer`, `signaling`, `transport-rtc`.

## Interface

```rust
let config = Config::new("wss://example.org", room, key, SessionId::now());
let network = Network::builder(config)
    .channel(&TURNS, turns_handler)     // Every channel of every subsystem.
    .start(network_handler)?;

network.send(peer, TURNS.id, message)?; // Only to directly connected peers.
network.table().paths(leader);          // The ways to a peer, best first.
network.set_topology(Topology::leader(id))?;
network.close().await;
```

`NetworkHandler` hears of connections and of changes to the table, and can turn peers away.
A `ChannelHandler` gets the messages of one channel, from every peer. A handler that sends
keeps a `NetworkSender`, which does not keep the network open.

## Rules

The first two are for the code that uses this crate.

1. **All peers in a room open the same channels.** Ids 0 and 1 belong to the networking
   stack. The [list](../../../docs/adr/netv3/README.md#data-channels) has the others.
2. **Handlers must not block.** Calls to `NetworkHandler` come one at a time. So do those
   about one peer to all `ChannelHandler`s, and they come between `on_connected` and
   `on_disconnected`.
3. **A connection without contact is given 5 seconds** to come back. Then the mesh is told
   that it is gone.
4. **Without the signaling server, connections stay,** but no new ones are made.

## Connecting

The peer that dials sends the first message, over a link of the signaling server. Each
message is one `Setup` from `proto/network/v1/setup.proto`:

1. **`Offer`,** with the caller's address, which is not to be believed yet.
2. **`Answer`,** or **`Refuse`** if the mesh does not take the call.
3. **`Candidate`s,** both ways, until the connection stands.

Then both prove who they are, and tell the mesh. If two peers dial each other, the mesh
decides which connection stays.

## Inside

- `driver` is the task that carries out what the mesh decides, keeps the signaling client,
  and calls the `NetworkHandler`.
- `connection` is one attempt, from the first message to the end of the connection.
- `introduction` is how two peers talk before they are connected. When peers can introduce
  others, that goes here.
- `gate` holds messages back.

## Testing

`tests/native.rs` uses real connections and the real signaling server. The unit tests also
run as wasm in Node.js, which needs the `wasm-bindgen-cli` version that is in `Cargo.lock`.

```bash
cargo test -p network
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test -p network --target wasm32-unknown-unknown --lib
```

Nothing tests the driver in a browser yet.
