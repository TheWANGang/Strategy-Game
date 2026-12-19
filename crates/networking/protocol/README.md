# protocol

Protobuf messages for signaling and the mesh, package `sg.net.v1`. Knows
nothing about the game.

Spec: [docs/net/wire.md](../../../docs/net/wire.md) and
[docs/net/proto/sg/net/v1/transport.proto](../../../docs/net/proto/sg/net/v1/transport.proto).
The crate schema is a copy of that proto file.

## Responsibilities

- Generated `Envelope` types and bodies, including signaling advertise, list,
  and dial messages.
- Spec constants (`PROTOCOL_VERSION`, `MAX_FRAME_BYTES`, timeouts, TTLs).
- Signaling size checks and mesh length-prefix framing.

## Not responsible for

When to send a message (`mesh`), how bytes travel (`transport`), or game and
lobby message meaning.

## Depends on

Nothing in the workspace.

## Interface

`protocol::v1` holds the generated types. `protocol::frame` encodes and
decodes mesh frames. Constants are re-exported at the crate root.

## Testing

Mesh frame encode/decode, including truncated and oversize frames. Envelope
encode/decode round trips.
