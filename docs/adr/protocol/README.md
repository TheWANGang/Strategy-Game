# Protocol decisions

The messages peers exchange, how they are encoded, and how mismatched versions are
handled.

## Records

No protocol-specific ADR is stored in this folder yet. The available
networking-v2 authority decision is:

- [0019: Leadership: quorum election and encrypted recovery](../netv2/0019-leadership-election-and-recovery.md)

The root decision index references proposed message, encoding, and cryptography
specifications, but their source documents are absent in this checkout.
ADR 0019 defines semantic message families only; it is not a wire schema.

## Open questions

| Question | Also affects |
|----------|--------------|
| How a future `Envelope.version` is rolled out across a table | netv2 |
