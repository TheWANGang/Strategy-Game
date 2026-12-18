# Protocol decisions

The messages peers exchange, how they are encoded, and how mismatched versions are
handled.

## Records

None yet. [ADR 0006](../multiplayer/0006-host-disconnect.md) sets requirements
for this category: host term numbers, command IDs, reconnecting by sequence number,
and handover messages.

## Open questions

| Question | Also affects |
|----------|--------------|
| Wire encoding (for example postcard, bincode, or a self-describing format) | sim |
| How messages are versioned, and what happens when two players run different builds | multiplayer |
