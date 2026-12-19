# Networking v2 cryptography

Proposed with the netv2 ADRs. This note pins the primitives the protocol
assumes. Changing one of them is a protocol version break.

See [0011](0011-zero-trust-messages.md), [0013](0013-hidden-state-proofs-mpc.md),
[0018](0018-zk-proofs.md), [proofs.md](proofs.md), and [protocol.md](protocol.md).

## Primitives

| Use | Algorithm |
|-----|-----------|
| Identity and signatures | Ed25519 |
| Hash | BLAKE3-256 |
| Commitment | BLAKE3-256 of domain, slice bytes, and salt |
| Hidden-action proofs | zkVM or circuit proofs, statements in ADR 0018 |
| View and witness encryption in transit | HPKE: X25519, HKDF-SHA256, ChaCha20-Poly1305 |
| Local witness at rest | XChaCha20-Poly1305 with a key from the player's backup secret |
| Transport hop encryption | WebRTC DTLS, as provided by the stack |

BLAKE3 output is 32 bytes. Ed25519 public keys are 32 bytes. Signatures are 64
bytes. Salts are 32 random bytes.

## Identity

Each installation has a long-term Ed25519 keypair. The public key is the
`Identity`.

The same installation also has an X25519 HPKE keypair. `LobbyHello` carries the
HPKE public key and an Ed25519 signature over that key, so peers bind both keys
to one identity.

A fingerprint in `LobbyHello` is the DTLS certificate fingerprint from the
WebRTC stack, signed by the Ed25519 identity.

Do not reuse the Ed25519 key as an X25519 key.

## Domains

Every hash and signature starts with an ASCII domain tag from
[protocol.md](protocol.md), then a zero byte, then the payload.

```
BLAKE3( domain || 0x00 || payload )
Ed25519_sign( domain || 0x00 || payload )
```

## Commitments

```
commitment = BLAKE3(
  "sg/v1/orders" || 0x00 || slice_bytes || salt
)
```

Use `sg/v1/view` for view commitments, `sg/v1/public-state` for public-state
hashes, and the matching domain for other slices. `slice_bytes` come from `sim`.
The salt never goes on the public log.

Opening a commitment means presenting `slice_bytes` and `salt` that hash to the
published value.

## Signatures

`SignedLogEntry.sig` covers `LogEntry`, not the outer signed wrapper:

```
sig = Ed25519(
  author_secret,
  "sg/v1/entry" || 0x00 || deterministic_protobuf(LogEntry)
)
```

`SignedSync.sig` covers `Sync` the same way with domain `sg/v1/sync`.

`LobbyHello.identity_sig` covers the DTLS fingerprint with domain `sg/v1/lobby`.
A second lobby signature covers the HPKE public key, also `sg/v1/lobby`.

`RosterLock` signatures cover the lock with `game_id` and `signatures` cleared,
domain `sg/v1/roster`.

## Entry hash

```
entry_hash = BLAKE3(
  "sg/v1/entry" || 0x00 || deterministic_protobuf(SignedLogEntry)
)
```

The hash includes the signature, so two encodings of the same entry cannot both
be valid.

## HPKE boxes

A `CipherBox` is HPKE sealed to the recipient's X25519 key. Associated data is:

```
game_id || turn || author || recipient
```

so a box cannot be replayed onto another turn or recipient.

Resolve writes one box per seated player. The box contains that player's view
update and any private openings that player is entitled to keep. Spectators get
no boxes.

## Local witness encryption

The witness file is encrypted at rest. The backup export uses the same
construction with a player-chosen secret. Losing both the disk copy and the
export loses the seat's ability to prove later moves.

## What cryptography does not do

- DTLS does not make a gossiped entry authentic. The Ed25519 signature does.
- A valid signature does not make a move legal. The proof or the public rules
  check does.
- HPKE does not hide that a box exists, or who it is addressed to.
- Commitments hide openings. They do not hide that a player committed.

## Example

Alice commits orders:

1. `sim` encodes Alice's private orders as `slice_bytes`.
2. Alice draws a 32-byte salt and stores it in the witness.
3. Alice publishes `orders_commitment = BLAKE3(...)`.
4. Alice signs the `LogEntry`.
5. Bob hashes the `SignedLogEntry`, verifies Alice's signature, verifies the
   proof against `orders_commitment`, and never sees `slice_bytes` or the salt.
