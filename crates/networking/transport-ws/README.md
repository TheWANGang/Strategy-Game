# transport-ws

A WebSocket connection to a server, with one interface for native and web.

**A skeleton.** The interface is a first draft, and `WebSocket::connect` always returns
`Error::NotImplemented`.

Decision: [ADR 0048](../../../docs/adr/netv3/0048-websocket-transport-crate.md).

## Responsibilities

- Connect to a server, and close the connection.
- Send and receive binary messages, in order.
- Report what happens to `SocketHandler`.

## Not responsible for

What the messages mean (signaling), reconnecting, or connections between players
([`transport-rtc`](../transport-rtc/README.md)).

## Depends on

Nothing in the workspace.

## Interface

`src/interface/` has the traits. `WebSocket` implements them for the target being built,
in `src/native.rs` or `src/web.rs`.

```rust
let socket = WebSocket::connect(&SocketConfig::new("wss://example.org"), handler).await?;
socket.send(message)?;
```

## To do

- The native backend, and the browser one.
- Limits for the size of a message and of the send buffer.
- Whether this crate also accepts connections, for the signaling server.
- Tests that run the same scenarios on both backends, as `transport-rtc` has.

## Testing

```bash
cargo test -p transport-ws
```
