# mesh

Keeps the connections between the peers of a room: whom to connect to, when to try again,
and when to give up.

Decision: [ADR 0053](../../../docs/adr/netv3/0053-mesh-topology.md).

## Responsibilities

- Aim for a topology: reach a leader, keep between N and M connections, or connect to
  everybody.
- Keep a table of who is there and who is connected to whom, and find paths in it.
- Make connections: find peers with [`signaling`](../signaling/README.md), connect with
  [`transport-rtc`](../transport-rtc/README.md), and learn who they are with
  [`identity`](../identity/README.md).
- Hold back the other subsystems' messages until that is known.
- Connect again after a loss, to peers and to the signaling server.

## Not responsible for

Passing messages on for others, choosing the leader, who belongs to a game, or what messages
mean.

## Depends on

`crypto`, `identity`, `signaling`, `transport-rtc`.

## Interface

```rust
let config = Config::new("wss://example.org", room, key, SessionId::now());
let mesh = Mesh::builder(config)
    .channel(&TURNS, turns_handler)     // Every channel of every subsystem.
    .start(mesh_handler)?;

mesh.send(peer, TURNS.id, message)?;    // Only to directly connected peers.
mesh.table().paths(leader);             // The ways to a peer, best first.
mesh.set_topology(Topology::leader(id))?;
mesh.close().await;
```

`MeshHandler` hears of connections and of changes to the table, and can turn peers away. A
`ChannelHandler` gets the messages of one channel, from every peer. A handler that sends
keeps a `MeshSender`, which does not keep the mesh open.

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

The first two are for the code that uses this crate.

1. **All peers of a mesh open the same channels.** Ids 0 and 1 belong to the networking
   stack. The [list](../../../docs/adr/netv3/README.md#data-channels) has the others.
2. **Handlers must not block.** Calls to `MeshHandler` come one at a time. So do those about
   one peer to all `ChannelHandler`s, and they come between `on_connected` and
   `on_disconnected`.
3. **A peer is an address:** its id and its session. The id is proven. The session is what
   the holder of that id says.
4. **A connection between two others counts if both say that they have it.**
5. **An attempt has 15 seconds.** After a failure the wait is about 1 second, and doubles up
   to about a minute.
6. **A connection without contact is given 5 seconds** to come back. Then a new one is made.
7. **Peers can only be dialed while the signaling server lists them** and can be reached.
   Those heard of from others are in the table, but nobody can introduce them yet.
8. **A peer that is neither listed nor reachable is forgotten** after a minute. The table
   holds `MAX_PEERS`.

## Messages

On the channel `mesh/v1`, which has id 1, each message is one `Message` from
`proto/mesh/v1/mesh.proto`.

- **`Record`** is the list of one peer's direct connections, with a version, signed by that
  peer. It is a statement of [`crypto`](../crypto/README.md) in the context
  `mesh/v1/record`, over these bytes, with numbers big-endian:

  | Bytes | |
  |-------|--|
  | 8 | length of the room's name |
  | | the room's name |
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
- `driver` is the task that tells it what happens, and does what it asks for.
- `connection` is one attempt, from the first message to the end of the connection.
- `introduction` is how two peers talk before they are connected. When peers can introduce
  others, that goes here.

## Testing

The unit tests run many controllers in a simulated network (`src/controller/simulation.rs`),
natively and as wasm in Node.js. `tests/native.rs` uses real connections and the real
signaling server. The second command needs the `wasm-bindgen-cli` version that is in
`Cargo.lock`.

```bash
cargo test -p mesh
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test -p mesh --target wasm32-unknown-unknown --lib
```

Nothing tests the driver in a browser yet.
