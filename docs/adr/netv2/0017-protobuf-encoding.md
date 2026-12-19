# ADR 0017: Wire encoding: protobuf

Status: **Proposed**

See also [ADR 0011](0011-zero-trust-messages.md),
[protocol.md](protocol.md), and
[proto/sg/v1/protocol.proto](proto/sg/v1/protocol.proto).

## Context

Hashes, signatures, gossip, and proofs all need one byte representation of each
message. The earlier protocol note left the codec open. Protobuf gives a named
schema, field numbers that can grow, and Rust support through `prost`.

Protobuf's default encoding is not automatically canonical. Maps, unknown
fields, and arbitrary field order would let two encodings of one logical
message produce two hashes.

## Decision

- Application messages on a data channel are **protobuf proto3**, schema
  `sg.v1`, rooted at `Envelope`.
- The source of truth is
  [proto/sg/v1/protocol.proto](proto/sg/v1/protocol.proto).
- Encode and decode with deterministic protobuf serialization. In Rust, that is
  `prost` with deterministic encoding.
- Do not use protobuf `map` fields. Repeated identity lists, signatures, cipher
  boxes, and confirm hashes are sorted as [protocol.md](protocol.md) says.
- Version 1 decoders **reject unknown fields**. A newer peer that needs a new
  field bumps `Envelope.version` or waits until every seated player runs a build
  that knows the field.
- After decode, re-encode deterministically. If the received bytes differ from
  the re-encoded bytes, reject the message. Gossip forwards the accepted bytes
  unchanged.
- On a data channel, each protobuf `Envelope` is sent as one WebRTC message.
  If a future payload exceeds the channel limit, fragmentation belongs in
  `net` and must still deliver one complete `Envelope` upward.
- Reject an `Envelope` larger than 2 MiB before decode.
- A signature is over `domain_tag || deterministic_bytes(unsigned body)`.
  `SignedLogEntry.sig` is not part of those unsigned bytes.
- An entry hash is `Hash(sg/v1/entry || deterministic_bytes(SignedLogEntry))`.
- `sim` slice bytes used in commitments may later be protobuf messages too.
  Until those `.proto` files exist, `sim` still emits the deterministic slice
  bytes from [ADR 0012](0012-public-private-state.md).

`Envelope.version` is `1` for this schema. A receiver that does not support the
version closes the channel and applies nothing.

Adding a field uses a new field number. Never reuse a number. Never change the
meaning of an existing number.

## Consequences

- `protocol` owns the `.proto` files, generated types, encode, decode, and
  version checks.
- Golden tests compare deterministic bytes, not only decoded values.
- Cross-language peers are possible later, if they follow the same deterministic
  rules.
- `prost` becomes a `protocol` dependency. `sim` still takes no protobuf
  dependency until slice messages are added there, and even then only through
  the allowlist if needed. Prefer keeping generated slice types in `protocol`
  and converting at the boundary.
- Players on different `Envelope.version` values cannot share a game.

## Alternatives considered

- **postcard or bincode:** compact and easy to make deterministic in Rust, but
  weaker as a long-lived schema with numbered fields.
- **JSON:** easy to inspect, unstable to hash, larger on the wire.
- **Protobuf without the deterministic and unknown-field rules:** convenient,
  and unsafe for signatures.
