# crypto

The cryptography of the networking stack. Each part is a module behind a feature of its own.

| Feature | Default | Module | What it is |
|---------|---------|--------|------------|
| `peer-key` | yes | `peer_key` | A signing key for each peer, and the challenge that proves who holds it |

Decision: [ADR 0049](../../../docs/adr/netv3/0049-peer-identity.md).

## Responsibilities

- Make, load and export a peer's key.
- Give each peer an id that others can check.
- Make challenges, answer them, and check the answers.
- Sign statements that other peers pass on, and check them.

## Not responsible for

Storing keys, carrying challenges and proofs (signaling, and the peer layer), deciding who
may join, encryption (TLS and DTLS do that), or what a statement means.

## Depends on

Nothing in the workspace.

## Interface

`PeerKey` is the secret, and `PeerId` is its public half and the peer's name. The side that
asks is the *verifier*, and the side that answers is the *prover*.

```rust
// Verifier                                  // Prover
let challenge = Challenge::new(audience)?;
send(challenge.nonce());
                                             let proof = key.prove(&nonce, &audience);
                                             send(key.id(), proof);
challenge.verify(&id, &proof)?;
```

A client does this once with the signaling server as the verifier. Two peers do it once in
each direction, which [`identity`](../identity/README.md) does.

A statement is signed once, and anybody can check it. [`mesh`](../mesh/README.md) uses them.

```rust
let signature = key.sign_statement("mesh/v1/record", &bytes);
key.id().verify_statement("mesh/v1/record", &bytes, &signature)?;
```

## Rules

The first three are for the code that uses this crate, which cannot check them.

1. **Each side builds the `Audience` from what it knows itself,** never from what the other
   side sent. A client takes the host from the URL it connected to, and the server takes it
   from its settings. Fingerprints are those of the certificates the connection really uses.
   The one exception is the id of a peer that asks, which only that peer can tell. The
   fingerprints make up for it: the proof is no use on any other connection.
2. **The server is reached over `wss:`.** The client does not challenge the server; TLS is
   what tells it that it has the right one.
3. **Challenges do not expire by themselves.** Drop one that is not answered in time.
4. **A challenge works once,** whether or not the proof was right.
5. **A proof says who is there now, on this connection.** It does not cover messages that
   follow, or that another peer passes on.
6. **Exported keys are not encrypted.** Whoever reads the 32 bytes can be that peer. A lost
   key cannot be replaced or revoked: the player becomes a new peer.
7. **Each kind of statement has its own context,** and says itself when, where or for whom it
   counts. A signature stays valid for ever, and anybody can repeat it.

## The signed message

Ed25519, over these bytes:

| Bytes | Server | Peer |
|-------|--------|------|
| 26 | `strategy-game/peer-key/v1` and a zero byte | the same |
| 1 | `0` | `1` |
| 32 | nonce | nonce |
| 32 | id of the prover | id of the prover |
| rest | host, in lower case | id of the verifier, fingerprint of the prover, fingerprint of the verifier (32 each) |

And for a statement:

| Bytes | |
|-------|--|
| 32 | `strategy-game/peer-statement/v1` and a zero byte |
| 32 | id of the author |
| 8 | length of the context, big-endian |
| rest | context, then the statement |

A change to either needs a new label, as old and new versions cannot check each other.

## Testing

`tests/peer_key.rs` runs natively and on `wasm32`, there in Node.js. The second needs the
`wasm-bindgen-cli` version that is in `Cargo.lock`.

```bash
cargo test -p crypto
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test -p crypto --target wasm32-unknown-unknown --test peer_key
```
