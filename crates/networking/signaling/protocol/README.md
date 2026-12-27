# signaling-protocol

The messages between a peer and the signaling server, and the limits both sides keep.

Decision: [ADR 0050](../../../../docs/adr/netv3/0050-signaling.md). The client is
[`signaling`](../README.md).

## Responsibilities

- The schema, in `proto/signaling/v1/signaling.proto`, and the types generated from it when
  building. `protoc` is not needed.
- The sizes both sides have to agree on.

## Not responsible for

Sending messages, checking them, or what peers say to each other over a link.

## Depends on

Nothing in the workspace.

## Rules

Each binary WebSocket message is one `ClientMessage` or `ServerMessage`. A message whose
body is missing is of a kind the receiver does not know yet, and is ignored.

### Advertising

1. A peer sends `Advertise` with its room and address. The address is its peer id and a
   session id, so two running programs with the same key are two entries.
2. The server answers with `Challenge`. The peer signs the nonce, as
   [`crypto`](../../crypto/README.md) says for a server, and sends `Prove`.
3. The server answers with `Advertised` or `AdvertiseRejected`.
4. The peer advertises again before `ttl_ms` is over. The server can skip the challenge if
   the same connection has proved the same peer id before.
5. A peer is no longer listed when its time is over or its connection closes.

A connection can be in several rooms. A challenge belongs to one room, and works once.

### Listing and dialing

1. Neither needs an advertisement or a proof. Whoever knows a room's name can use them.
2. `Dial` names a room, a peer and a session. The nonce comes back in the answer.
3. The dialed peer gets `IncomingLink`. **It does not say who is calling,** as the server
   has no proof of that. The peers prove it to each other once they are connected.

### Links

1. The dialing peer can send as soon as it has `Dialed`.
2. The dialed peer accepts by sending a message, and rejects by closing.
3. The server passes payloads on in order, and does not look inside.
4. The server closes a link when its time is over, counted from the dial, or when it has
   carried too much. The first is about 20 seconds. Both are the server's to choose.
5. **Only the two connections at the ends of a link can use its id.** The server ignores
   anybody else's, and ids that are closed.
6. When a connection closes, so do its links.
7. Whoever closes a link gets no `LinkClosed`; the other end does.

### Sizes

| What | Limit |
|------|-------|
| Payload | `MAX_PAYLOAD_BYTES` |
| Reason for closing | `MAX_REASON_BYTES` |
| Name of a room | 1 to `MAX_ROOM_BYTES` |
| Whole message | 64 KiB, as in [`transport-ws`](../../transport-ws/README.md) |
