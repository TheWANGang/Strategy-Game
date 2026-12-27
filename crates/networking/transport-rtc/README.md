# transport-rtc

WebRTC peer connections and data channels, with one interface for native and web.

Decision: [ADR 0047](../../../docs/adr/netv3/0047-transport-crate.md).

## Responsibilities

- Create offers and answers, and exchange ICE candidates.
- Open data channels, each with its own ordering and reliability.
- Report the fingerprints of both certificates.
- Report what happens to `PeerHandler` and `ChannelHandler`.

## Not responsible for

Carrying offers, answers and candidates to the other peer (signaling), choosing who
offers, reconnecting, splitting large data into messages, or what the bytes mean.

## Depends on

Nothing in the workspace.

## Interface

`src/interface/` has the traits, and `Peer` and `Channel` implement them for the target
being built: `src/native/` on the `webrtc` crate, `src/web/` on the browser's.

```rust
const TURNS: ChannelConfig = ChannelConfig::reliable(1, "turns");

let peer = Peer::connect(&config, peer_handler).await?;
let turns = peer.open_channel(&TURNS, turns_handler).await?;
let offer = peer.create_offer().await?;
// Send the offer, and every candidate the peer handler gets, to the other peer.
peer.accept_answer(answer).await?;
// After turns_handler.on_open():
turns.send(message)?;
```

The other peer opens the same channels and calls `accept_offer`.

A handler that wants to reply on its own channel is given it after `open_channel`
returns, for example through a `OnceLock`. A handler that owns its own `Peer` keeps it
alive, so it has to let go of it for the peer to close.

## Rules

Both backends keep these, and the tests check them on both.

1. **Channels come first.** They are opened before the offer or answer, by both peers,
   with the same settings. Ids go up to `MAX_CHANNEL_ID`.
2. **Candidates can come early.** Those that arrive before the offer or answer are kept.
   Local ones can be reported before `create_offer` returns.
3. **Handler calls** come one at a time and in order for each handler. Different handlers
   have no order between them. They never come from inside a call to this crate, so a
   handler can send, close, or drop its peer. It must not block.
4. **`send` never waits.** `BufferFull` means the message was not sent; `on_writable`
   follows when there is room. Messages are at most `MAX_MESSAGE_BYTES`.
5. **Closing is final.** Closing one channel first sends what is queued. Closing or
   dropping the peer does not. Either way the handler gets `on_close` once, then nothing.
   After its channels, the peer handler gets `PeerState::Closed`. All of that has happened
   when `close` returns.
6. **A description names one certificate.** It has one SHA-256 fingerprint, which can be
   repeated. Any other is refused, as DTLS would accept a certificate that matches any of
   several. `fingerprints` returns the values that the connection is held to.

## Testing

`tests/common` has the scenarios, which run between two peers natively
(`tests/native.rs`) and in a browser (`tests/web.rs`). `tests/interop.rs` connects a
browser to the native peer in `examples/interop.rs`.

```bash
cargo test -p transport-rtc
./scripts/test-transport-rtc-web.sh   # needs a browser; see the script
```

TURN servers are accepted in the settings, but nothing tests one. Natively only IPv4 is
used.
