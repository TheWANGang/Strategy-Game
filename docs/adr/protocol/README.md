# Protocol decisions

The messages peers exchange, how they are encoded, and how mismatched versions are
handled.

## Records

None in this folder yet. Networking v2 sets the message model:

- [0011: Zero-trust proof-carrying messages](../netv2/0011-zero-trust-messages.md)
- [0015: Session lifecycle, turn acks, and joiners](../netv2/0015-session-turns-joiners.md)
- [0017: Wire encoding: protobuf](../netv2/0017-protobuf-encoding.md)
- [Protocol schema, checks, and examples](../netv2/protocol.md)
- [proto/sg/v1/protocol.proto](../netv2/proto/sg/v1/protocol.proto)
- [Cryptography](../netv2/crypto.md)

## Open questions

| Question | Also affects |
|----------|--------------|
| How a future `Envelope.version` is rolled out across a table | netv2 |
