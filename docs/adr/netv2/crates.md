# Networking v2 crate flow

Proposed with [ADR 0016](0016-crate-boundaries.md). This note says who does
what during a turn, so crate owners can build against the same sequence.

## Data flow

```
native UI
  -> client          local orders, phase, view
    -> sim           legal_orders, encodings, view
    -> proofs        prove, verify, MPC
    -> protocol      protobuf encode/decode
      -> net         opaque bytes on the mesh
```

`lobby` uses `protocol` and `net` only until `RosterLock`. After that, `native`
hands the connections and locked roster to `client`.

## Who owns which step

| Step | Owner |
|------|-------|
| Draw map and collect orders | `native` |
| Check local orders | `client` calling `sim` |
| Commit orders and salt | `client` witness store |
| Build `ORDER_COMMIT` proof | `proofs` |
| Sign and encode | `protocol` |
| Send bytes | `net` |
| Verify incoming entry | `client` using `protocol` and `proofs` |
| Apply public result | `client` |
| Drive Plan/Commit/Resolve/Seal | `client` |
| MPC round messages | `proofs`, sent as `Mpc` sync |
| Decrypt own view box | `client` |
| Show view | `native` |

`sim` never sees the network. `net` never sees orders. `protocol` never decides
that a turn is sealed.

## Fakes for tests

- `net`: in-memory mesh
- `proofs`: in early tests, a fake that accepts a proof only if a test flag
  says the witness is legal. Later, the real verifier.
- `sim`: real rules, or a tiny fixture ruleset with public and private slices

A `client` test can run three in-memory peers through commit, fake resolve, and
seal without WebRTC.

## Persistence boundary

`client` writes `games/<game_id>/`. `native` chooses the directory. `sim` and
`protocol` stay free of file IO.

## Example: Alice commits

1. UI sends Alice's planned orders to `client`.
2. `client` asks `sim.legal_orders`. If illegal, the UI shows why and nothing
   is sent.
3. `client` stores salt and opening, asks `proofs` for a proof.
4. `protocol` builds and signs `SignedLogEntry`.
5. `client` persists the entry, then asks `net` to send it to each mesh peer.
6. Bob's `net` delivers bytes. Bob's `client` decodes, verifies, persists, and
   replies `Have`.
