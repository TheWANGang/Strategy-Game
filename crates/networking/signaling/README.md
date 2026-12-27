# signaling

Client of the signaling server: find peers in a room, and swap messages with them until
there is a connection.

Decision: [ADR 0050](../../../docs/adr/netv3/0050-signaling.md). The messages and the
server's side are in [`signaling-protocol`](protocol/README.md).

## Responsibilities

- Advertise this peer, prove who it is, and keep it listed.
- Ask who is in a room.
- Dial peers, take or reject incoming links, and carry bytes over links.

## Not responsible for

What peers say over a link, checking who is calling, WebRTC
([`transport-rtc`](../transport-rtc/README.md)), reconnecting, or finding peers by gossip.

## Depends on

`signaling-protocol`, [`transport-ws`](../transport-ws/README.md),
[`crypto`](../crypto/README.md) and [`peer`](../peer/README.md).

## Interface

```rust
let config = ClientConfig::new("wss://example.org", key, SessionId::now());
let client = Client::connect(&config, handler).await?;

client.advertise(&room).await?;
client.request_peers(&room)?;            // The answer goes to handler.on_peer_list.

let link = client.dial(&room, address, link_handler).await?;
link.send(offer)?;
```

`SignalingHandler` also gets incoming links:

```rust
fn on_incoming_link(&self, link: IncomingLink) {
    self.keep(link.accept(link_handler));   // or link.reject(Some("busy"))
}
```

A handler that wants to reply on its own link is given it afterwards, for example through a
`OnceLock`. Dropping a `Link` closes it, so keep it.

## Rules

1. **Handler calls** of one client come one at a time and in order, whichever handler they
   are for. They never come from inside a call to this crate, so a handler can send, close,
   or drop its client. It must not block, as every other handler then waits too.
2. **A caller is unknown.** Treat what arrives on a link as coming from anybody, until the
   peers have proved themselves over their own connection.
3. **`dial` returns before the other peer has accepted.** Messages can be sent at once. The
   first one back means it accepted.
4. **Links are short.** The server closes them when their `lifetime` is over.
5. **`send` never waits,** and payloads are at most `MAX_PAYLOAD_BYTES`.
6. **`advertise` lasts** until the client closes or the server refuses. It is renewed after
   three quarters of the time the server gives.
7. **An answer that does not come** within the config's `reply_timeout` is `TimedOut`. If
   it was to a renewal, the connection is dead and is closed. A missing peer list is not
   reported.
8. **`on_close` comes once, then nothing.** When the connection ends, links are told first,
   and the client's own handler last. All of that has happened when `close` returns.

## Testing

`tests/client.rs` plays the server, over a fake socket. It runs natively and on `wasm32`,
there in Node.js. `tests/websocket.rs` uses a real WebSocket, natively. The tests of
[`apps/signaling`](../../../apps/signaling/README.md) use this client with the real server.

```bash
cargo test -p signaling
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test -p signaling --target wasm32-unknown-unknown --test client
```

The second needs the `wasm-bindgen-cli` version that is in `Cargo.lock`.
