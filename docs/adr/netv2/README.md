# Networking v2 decisions

This category records game-level decisions for peer authority, session
membership, state synchronization, and recovery. The transport mesh remains
game-agnostic; these decisions apply above its opaque application payloads.

## Records in this checkout

- [0019: Leadership: quorum election and encrypted recovery](0019-leadership-election-and-recovery.md)

## Open questions

- Is the crash-fault trust model sufficient, or is malicious-leader or
  Byzantine-fault tolerance required?
- Which reviewed cryptographic construction and durable-storage guarantees
  support encrypted snapshots and `Q-of-N` recovery?
- How should ADR 0019 compose with the missing networking-v2 proposals for
  verified logs, hidden-state proofs, persistence, and turn rules?

## Repository note

The root decision index also lists proposed networking-v2 records and companion
specifications that are not present in this checkout. This category README does
not reconstruct those missing decisions. Reconcile them with ADR 0019 before
implementation, especially the authority, persistence, cryptography, and
proof-carrying-log decisions.
