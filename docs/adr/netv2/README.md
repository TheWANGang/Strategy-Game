# Networking v2 decisions

This category records game-level decisions for peer authority, session
membership, turn flow, state synchronization, and recovery. The transport mesh
remains game-agnostic; these decisions apply above its opaque application
payloads.

## Records in this checkout

- [0030: Game referee and quorum-voted leadership](0030-game-referee-and-leadership-voting.md)

## Companion specifications

- [Referee and turn protocol](referee-turn-protocol.md) describes the proposed
  lifecycle, semantic turn flow, and the networking demo's prototype
  late-admission behavior. It is not a finalized production wire schema.
- [Game log and turn protocol](game-log-turn-protocol.md) sketches ready votes,
  turn closure, final-log collection, whole-turn certification, and gossip. It
  is a proposed semantic draft, not a wire specification.

## Open questions

- What evidence should peers require beyond a referee's signature, and what
  trust is placed in the referee to validate actions correctly?
- How can a successor obtain the complete state, including hidden information,
  after a referee is lost?
- If state recovery uses encrypted snapshots and replicated data/key custody,
  which cryptographic and durable-storage guarantees are required?
- If assigned custodians are used, is requiring all of them online for every
  accepted state update acceptable, and how many redundant data/key copies
  should each roster size use?
- How does the referee model compose with the missing networking-v2 proposals
  for verified logs, hidden-state proofs, persistence, and turn rules?
- How should production clients recover from a missed roster activation or
  coordinate membership across partitions and competing leadership views?

## Repository note

The root decision index also lists proposed networking-v2 records and companion
specifications that are not present in this checkout. This category README does
not reconstruct those missing decisions. The browser demo's late-admission
flow is a prototype, not a resolution of production membership, persistence,
cryptography, or proof-carrying-log requirements.
