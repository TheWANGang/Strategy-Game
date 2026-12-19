# Protocol decisions

The messages peers exchange, how they are encoded, and how mismatched versions are
handled.

## Records

No protocol-specific ADR is stored in this folder yet. The networking-v2
authority decision and its companion semantic specification are:

- [0030: Game referee and quorum-voted leadership](../netv2/0030-game-referee-and-leadership-voting.md)
- [Referee and turn protocol](../netv2/referee-turn-protocol.md)

The root decision index references proposed message, encoding, and cryptography
specifications, but their source documents are absent in this checkout.
ADR 0030 and the companion specification define semantic message and evidence
concepts only; they are not a wire schema.

## Open questions

| Question | Also affects |
|----------|--------------|
| How a future `Envelope.version` is rolled out across a table | netv2 |
