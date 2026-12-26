# transport-ws

A WebSocket connection to a server, with one interface for native and web.

Decision: [ADR 0048](../../../docs/adr/netv3/0048-websocket-transport-crate.md).

## Responsibilities

- Connect to a server, and close the connection.
- Send and receive binary messages, in order.
- Report what happens to `SocketHandler`.

## Not responsible for

Accepting connections (this is a client only), what the messages mean (signaling),
reconnecting, or connections between players
([`transport-rtc`](../transport-rtc/README.md)).

## Depends on

Nothing in the workspace.

## Interface

`src/interface/` has the traits, and `WebSocket` implements `Socket` for the target being
built: `src/native.rs` on the `tokio-tungstenite` crate, `src/web.rs` on the browser's.

```rust
let socket = WebSocket::connect(&SocketConfig::new("wss://example.org"), handler).await?;
socket.send(message)?;
```

A handler that wants to reply is given the socket after `connect` returns, for example
through a `OnceLock`. The first message can arrive before that.

## Rules

Both backends keep these, and the tests check them on both.

1. **`connect` returns once messages can be sent.** If it fails or is given up on, the
   handler is never called. `InvalidConfig` means that trying again will not help.
2. **Handler calls** come one at a time and in order. They never come from inside a call
   to this crate, so a handler can send, or drop its socket. It must not block.
3. **`send` never waits.** `BufferFull` means the message was not sent; `on_writable`
   follows when there is room. At most `MAX_BUFFERED_BYTES` can be waiting.
4. **Messages are binary,** and at most `MAX_MESSAGE_BYTES`. A text message from the
   server is an error, and the connection goes on. One over the limit ends it.
5. **Closing or dropping the socket first sends what is queued,** for at most
   `CLOSE_TIMEOUT`. No more messages are received.
6. **The handler gets `on_close` once, then nothing.** If the connection was lost rather
   than closed, `on_error` comes first. All of that has happened when `close` returns.

## Limits

- Neither backend notices that a silent connection is dead until it sends something, and
  then only after minutes. A protocol that cares needs its own heartbeat, as browsers
  cannot send a ping.
- Browsers do not say why connecting failed.
- Natively, `wss:` trusts the certificate authorities built into the `webpki-roots` crate,
  not those installed on the computer. Proxies are not used.

## Testing

`tests/common` has the scenarios, and a server that misbehaves as they need. They run
natively (`tests/native.rs`) and in a browser (`tests/web.rs`). `src/native/tests.rs` tests
encryption.

```bash
cargo test -p transport-ws
./scripts/test-transport-ws-web.sh   # needs a browser; see the script
```
