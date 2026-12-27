# mesh

Decides which peers this one connects to, and knows who is connected to whom.

It makes no connections itself. The code that uses it does, when the mesh asks. In this
project that is [`network`](../network/README.md).

Decisions: [ADR 0053](../../../docs/adr/netv3/0053-mesh-topology.md) for the topology,
[ADR 0054](../../../docs/adr/netv3/0054-network-client.md) for the split.

## Responsibilities

- Aim for a topology: reach a leader, keep between N and M connections, or connect to
  everybody.
- Decide whom to dial, whose calls to take, when to try again, when to give up, and which
  connections to close.
- Keep a table of who is there and who is connected to whom, and find paths in it.
- Tell the other peers, on a data channel of its own.

## Not responsible for

Finding peers, connecting to them, or proving who they are. Other subsystems' channels and
messages, passing messages on for others, or choosing the leader.

## Depends on

`crypto`, `peer`, and the traits of `transport-rtc`.

## Interface

```rust
let mesh = Mesh::start(Config::new("room", key, session), handler)?;

mesh.set_online(true);                  // Peers can be dialed at all.
mesh.set_peers(addresses);              // These ones.
let attempt = mesh.accept(from).await?; // Somebody calls. Should the call be taken?

mesh.table().paths(leader);             // The ways to a peer, best first.
mesh.set_topology(Topology::leader(id))?;
mesh.close().await;
```

`MeshHandler` is what the mesh asks for: `on_dial` with an `Attempt`, and
`on_peers_wanted`. It also hears of connections and of changes to the table.

An `Attempt` stands for one connection, whichever side called. Whoever holds it makes the
connection:

| The caller | The mesh |
|------------|----------|
| | asks for an attempt with `on_dial`, or grants one with `accept` |
| calls `attempt.open(&connection)`, before the offer or answer | opens its channel |
| connects, and finds out who the other peer is | |
| calls `attempt.proven()` | decides whether to use this connection, then `on_connected` |
| closes the connection when `attempt.closed()` returns | can want that at any time |
| drops the attempt if it failed or the connection is lost | `on_disconnected`, and tries again later |

## Topology

There are no modes, only settings, and each peer has its own. They can change at any time.

| Aim | `leader` | `min` | `max` | `heal` |
|-----|----------|-------|-------|--------|
| A leader, `Topology::leader` | yes | 0 | 4 | no |
| Some peers, `Topology::partial` | if wanted | N | M | yes |
| Everybody, `Topology::full` | if wanted | no limit | no limit | yes |

What is missing is dialed in this order, at most 4 at once:

1. **The leader.** After 3 failures, a peer that has a path to it. The leader is still tried
   now and then.
2. **With `heal`, a listed peer that no path leads to,** so that the mesh becomes one piece.
3. **Peers until there are `min`,** those furthest away first.

`max` is for peers that call. It does not hold for a leader. Two kinds of peers are let in
even so, and a connection that is not needed is closed for them: those that cannot be
reached any other way, and those that have fewer connections than the peer that has to go. A
connection that is needed is never closed, so a peer can stay above `max`.

## Rules

The first three are for the code that uses this crate.

1. **Call `proven` only when the other peer has proven its id,** and the connection is ready
   for use. The mesh believes what arrives after that.
2. **Drop the attempt when the connection is gone.** The mesh sees a closed channel, but not
   that contact is lost.
3. **Handlers must not block.** Calls come one at a time and in order.
4. **A peer is an address:** its id and its session. The id is proven. The session is what
   the holder of that id says.
5. **A connection between two others counts if both say that they have it.**
6. **An attempt has 15 seconds.** After a failure the wait is about 1 second, and doubles up
   to about a minute.
7. **Only peers from the last `set_peers` are dialed.** Those heard of from others are in the
   table, but nobody can introduce them yet.
8. **A peer that is neither in that list nor reachable is forgotten** after a minute. The
   table holds `MAX_PEERS`.

## Messages

On the channel `mesh/v1`, which has id 1, each message is one `Message` from
`proto/mesh/v1/mesh.proto`.

- **`Record`** is the list of one peer's direct connections, with a version, signed by that
  peer. It is a statement of [`crypto`](../crypto/README.md) in the context
  `mesh/v1/record`, over these bytes, with numbers big-endian:

  | Bytes | |
  |-------|--|
  | 8 | length of the mesh's name |
  | | the mesh's name |
  | 40 | author: id, then session (8) |
  | 8 | version |
  | 40 each | the peers, in ascending order |

- **`TableRequest`** says which records the sender has, and is answered with those that are
  newer or missing.

Both peers send their own record as soon as they are connected, and then a request. After a
change, a peer sends a new record to all it is connected to. Whoever gets one that is new
passes it on, but not to peers that the record lists, as they get it from its author. In a
full mesh nothing is passed on.

A record that is not valid closes the connection it came over. Each peer checks records
before passing them on, so an honest one never sends such a record.

## When two peers dial each other

Neither refuses, as only one of the two attempts may work. If both do, **the peer with the
smaller address chooses:** it keeps the first connection on which the other has proven who
it is, sends its record there, and closes the other one. For the peer with the larger
address, a connection counts once that record arrives.

A call that comes after the connection stands replaces it, as the caller must have lost it.

## Inside

- `controller` makes all decisions. It has no IO and no clock, so tests can run whole
  meshes of them.
- `driver` is the task that tells it what happens, and passes on what it decides.
- `attempt` is one connection, as the mesh and its user share it.
- `table` and `record` are what is known of the others, and `wire` the messages.

## Testing

The unit tests run many controllers in a simulated network (`src/controller/simulation.rs`),
and whole meshes on connections in memory (`src/tests.rs`). They run natively and as wasm in
Node.js. The second command needs the `wasm-bindgen-cli` version that is in `Cargo.lock`.

```bash
cargo test -p mesh
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test -p mesh --target wasm32-unknown-unknown --lib
```
