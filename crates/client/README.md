# client

The peer runtime for a game.

## Responsibilities

- Holding this seat's private witness.
- Building proof-carrying log entries for local actions.
- Verifying every received log entry against signatures, phase, and proofs.
- Applying public results and driving turn phases.
- Tracking entry receipts, commit acks, and turn seals.
- Catching up from the public log after reconnect or join.
- Decrypting this seat's view ciphertexts.
- Exposing the local view and events in a form the presentation can draw from.

## Not responsible for

Rendering or input handling (apps), proving engines (`proofs`), or moving bytes
(`net`).

## Depends on

`sim`, `protocol`, `mesh`, `proofs`.

## Interface

Not defined yet. Waiting on [ADR 0010](../../docs/adr/netv2/0010-authority-verified-log.md),
[ADR 0014](../../docs/adr/netv2/0014-persistence-reconnect.md), and
[ADR 0015](../../docs/adr/netv2/0015-session-turns-joiners.md), and
[crates.md](../../docs/adr/netv2/crates.md).

## Testing

Against the in-memory transport and scripted peers, including dropped
connections, failed proofs, and catch-up from genesis.
