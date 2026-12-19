# protocol

The messages peers send each other, and how they are encoded.

## Responsibilities

- Message definitions for each phase: lobby (discovery, roster lock) and game
  (log entries, sync messages, acks, catch-up).
- Encoding and decoding protobuf `sg.v1` messages.
- Versioning, so mismatched builds fail clearly instead of misbehaving.

## Not responsible for

Deciding what to send or when (`lobby`, `client`), or how bytes travel (`net`).

## Depends on

`sim`, for the game types that appear inside messages.

## Interface

Not defined yet. Waiting on the encoding and versioning decisions (see the
[protocol decisions](../../docs/adr/protocol/README.md)), and on
[ADR 0011](../../docs/adr/netv2/0011-zero-trust-messages.md),
[ADR 0015](../../docs/adr/netv2/0015-session-turns-joiners.md),
[ADR 0017](../../docs/adr/netv2/0017-protobuf-encoding.md), and
[protocol.md](../../docs/adr/netv2/protocol.md) and
[crypto.md](../../docs/adr/netv2/crypto.md) for protobuf log entries, sync
messages, acks, and catch-up.

## Testing

Every message survives a protobuf encode/decode round trip. Decode rejects
unknown fields and non-deterministic bytes. Golden encodings catch accidental
wire changes.
