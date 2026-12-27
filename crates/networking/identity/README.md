# identity

Two connected peers prove to each other who they are, on a data channel of their own.

Decision: [ADR 0052](../../../docs/adr/netv3/0052-identity-exchange.md). The keys and the
challenge are from [`crypto`](../crypto/README.md).

## Responsibilities

- Exchange peer ids and proofs over the channel `identity/v1`, which has id 0.
- Return the other peer's id once it is proven.
- Notice somebody who sits between the two peers.

## Not responsible for

Storing keys, names or profiles, deciding who may join, time limits, holding back the other
channels, or closing the connection.

## Depends on

`crypto`, `transport-rtc`.

## Interface

```rust
let identity = Identity::open(&peer).await?;    // before the offer or answer
// Swap the offer, the answer and the candidates.
let remote = identity.exchange(&peer, &key, Some(dialed)).await?;
```

A peer that dialed somebody passes their id. A peer that was dialed passes `None`, and
decides whether the id it gets is welcome.

## Rules

The first four are for the code that uses this crate.

1. **Until `exchange` returns, the other peer is a stranger.** Other channels can open and
   deliver messages earlier. Do not act on those.
2. **On an error, close the connection.** Nothing here does, and it is how the other peer
   finds out.
3. **Set a time limit.** A peer that stays silent keeps `exchange` waiting. Dropping the
   future ends it.
4. **`Ok` says who the other peer is, not that it accepts this one.** If it does not, it
   closes the connection, perhaps a moment later.
5. **Both ends can have the same id.** One player can run the game twice.

## The exchange

Both peers do the same, whichever of them offered. The messages are in
`proto/identity/v1/identity.proto`, and each channel message is one `Message`.

1. When the channel opens, send `Hello`: this peer's id, and a random nonce.
2. When the other `Hello` arrives, check that the id is the expected one, if there is one.
   Answer with `Proof`: a signature as `crypto` describes it for a peer.
3. When the other `Proof` arrives, check it.

Anything else, such as a message out of order, ends the exchange with an error. Messages
after it are ignored.

The signature covers the fingerprints of both certificates. Each peer takes those from its
own connection, never from a message. That is also why it can sign for an id that is not
proven yet: the proof is worth nothing on another connection.

The label of a channel is not sent to the other peer, so the `v1` in it is only for people.
A version that cannot talk to this one needs another channel id.

## Testing

`tests/exchange.rs` plays honest and dishonest peers over a fake connection, natively and
as wasm in Node.js. `tests/native.rs` uses two real peers. The second command needs the
`wasm-bindgen-cli` version that is in `Cargo.lock`.

```bash
cargo test -p identity
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test -p identity --target wasm32-unknown-unknown --test exchange
```
