# protocol

The messages peers send each other, and how they are encoded.

## Responsibilities

- Message definitions for each phase: lobby (discovery, voting) and game (commands,
  acknowledgements, rejections, views, events, snapshots, state hashes).
- Encoding and decoding.
- Versioning, so mismatched builds fail clearly instead of misbehaving.

## Not responsible for

Deciding what to send or when (`lobby`, `host`, `client`), or how bytes travel (`net`).

## Depends on

`sim`, for the game types that appear inside messages.

## Interface

Not defined yet. Waiting on the encoding and versioning decisions (see the
[protocol decisions](../../docs/adr/protocol/README.md)), and on
[ADR 0006](../../docs/adr/multiplayer/0006-host-disconnect.md) for host terms, command IDs and handover.

## Testing

Every message survives an encode/decode round trip. Golden encodings catch accidental
wire changes.
