# ADR 0049: Peer identity: a signing key, and one challenge

Status: Proposed

## Context

In version 2 a peer's id was a public key, but nothing asked for proof that the peer held
the key. The signaling server accepted any id. Peers sent each other their DTLS
fingerprint, but did not sign it, so a dishonest signaling server could put itself between
two peers.

Signing a random number is not enough. A dishonest verifier can pass on a challenge it got
from somebody else, and use the answer to pose as the prover there.

## Decision

- **Each peer has an Ed25519 key.** The public half is its id. There are no accounts.
- **One challenge** proves who holds a key, to the signaling server and to other peers. The
  verifier sends a random nonce, and the prover signs it.
- **The signature covers who is asking.** That is the host for the server, and the id for a
  peer.
- **Between peers it also covers the connection:** the fingerprints of both DTLS
  certificates, in the order prover, verifier.
- **The server does not prove itself with a key.** The client relies on TLS.
- **It is in the `crypto` crate,** in the feature `peer-key`, which is on by default. Other
  cryptography for networking can go beside it.
- **Keys are exported as 32 raw bytes.** The app decides where they are kept.

The exact bytes and rules are in the [crate's README](../../../crates/networking/crypto/README.md).

## Consequences

- An id cannot be claimed without its key, and a signaling server that changes offers is
  noticed.
- The connection layer has to supply both fingerprints. `transport-rtc` does
  ([ADR 0052](0052-identity-exchange.md)).
- The signaling server has to know the host name its clients use. A proof is worth nothing
  over `ws:`, except when testing.
- Peers without a connection of their own, which reach each other through a third, cannot
  use this challenge.
- Messages that others pass on, such as votes, are not covered. Signing them needs a
  decision of its own, with labels that keep them apart from challenges
  ([ADR 0053](0053-mesh-topology.md)).
- A lost key means a new identity, and a stolen one cannot be revoked.

## Alternatives considered

- **Only a nonce.** Can be passed on, as above.
- **The fingerprints in sorted order.** Simpler to call, but an attacker that claims your
  own id could send your challenge back to you, and your answer would be accepted.
- **A key for the server too.** Works without TLS, but the key has to reach every client and
  be replaced now and then.
- **`ring`, which is built already.** It has C and assembly code to build for the browser.
  `ed25519-dalek` is only Rust.
- **Keys kept by the browser, which cannot be exported.** Safer, but asynchronous, different
  from native, and a player could not move to another device.
