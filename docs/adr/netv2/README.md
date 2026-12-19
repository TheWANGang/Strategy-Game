# Networking v2

Peer-to-peer play with no authoritative host. The game is a verified log of
actions. The only authorities are the allowed rules and that log.

These records replace the host, star, and host-disconnect assumptions in
[net](../net/README.md) and [multiplayer](../multiplayer/README.md). Game pillars,
deterministic `sim`, and the ADR process still stand.

The game is native-only. Transport is a WebRTC mesh. Hidden information stays
hidden: peers verify proof-carrying log entries without receiving another
player's private state.

## Records

- [0008: Native-only platform](0008-native-only.md)
- [0009: Transport: WebRTC mesh](0009-transport-webrtc-mesh.md)
- [0010: Authority: verified action log](0010-authority-verified-log.md)
- [0011: Zero-trust proof-carrying messages](0011-zero-trust-messages.md)
- [0012: Public and private simulation state](0012-public-private-state.md)
- [0013: Hidden state: commitments, proofs, and MPC resolve](0013-hidden-state-proofs-mpc.md)
- [0014: Persistence, reconnect, and equivocation](0014-persistence-reconnect.md)
- [0015: Session lifecycle, turn acks, and joiners](0015-session-turns-joiners.md)
- [0016: Crate boundaries for networking v2](0016-crate-boundaries.md)
- [0017: Wire encoding: protobuf](0017-protobuf-encoding.md)
- [0018: Zero-knowledge proofs of hidden actions](0018-zk-proofs.md)

## Companion notes

- [Protocol schema, checks, and examples](protocol.md)
- [Protobuf schema](proto/sg/v1/protocol.proto)
- [Cryptography](crypto.md)
- [Lobby](lobby.md)
- [Crate flow](crates.md)
- [Zero-knowledge proofs](proofs.md)

Read the ADRs for decisions. Read the companion notes to implement.

## End-to-end path

1. Players share an invite and run [lobby](lobby.md) until `RosterLock`.
2. Setup commit-reveals entropy and publishes starting commitments with proofs.
3. Each turn: Plan locally, publish `ORDER_COMMIT`, wait for the barrier,
   resolve with MPC, seal with matching `TURN_CONFIRM`s, observe own view.
4. Joiners catch up from the public log. Private witnesses stay on disk.

Worked traces are in [protocol.md](protocol.md).

## How a turn works

Everyone plans at once. Each seated player publishes a sealed `OrderCommit`.
When every required commit is on the verified log, peers resolve the turn
together. Matching `TurnConfirm` entries acknowledge the turn. Then each player
decrypts only their own view.

Joiners catch up by pulling the public log from any seated peer and verifying it
from genesis. Private witnesses never travel on the mesh.

## What each peer stores

A seated peer keeps:

1. The verified public log.
2. Its private witness: hidden units, cargo, orders, openings, salts.
3. The last applied public state.
4. Its latest decrypted view.

A spectator keeps only the public log and public state.

Disk layout is in [0014](0014-persistence-reconnect.md).

## Security properties

If the proofs and MPC are sound:

- A peer can check another player's commit without learning hidden orders or
  unspotted positions.
- A gossip forwarder cannot change an entry without breaking the signature.
- A TURN or signaling helper cannot read DTLS payloads or HPKE boxes.
- Losing one seated peer does not lose the public log.
- Losing a private witness loses that seat's ability to act, not the public
  game.

These properties do not hide that a player committed, who a view box is for, or
public facts the rules reveal.

## Implementation roadmap

Build in this order, after these records are accepted:

1. WebRTC mesh, identity bound to DTLS fingerprints, in-memory and localhost tests, STUN, TURN fallback
2. Signed log gossip, `Have`/`Want` catch-up, roster lock, equivocation detection
3. `sim` public/private split and local replica of the public log
4. Turn phase machine: plan, commit barrier, seal, next turn
5. Commitments and ZK proofs for private order legality
6. Encrypted views and observation reveals
7. Simultaneous commit plus MPC resolve, starting with two players
8. Spectator attach, reconnect, witness export, and turn-boundary join rules
9. Local persistence of log, witness, and last seal

## Open questions

| Question | Also affects |
|----------|--------------|
| Who runs signaling, STUN and TURN, and who pays | net |
| Which native WebRTC crate to use | net |
| How a future `Envelope.version` is rolled out across a table | protocol |
| Player count above the version-1 cap of 8 | game-design, MPC cost |
| What happens when a player does not submit orders | game-design |
| Whether a new nation may join mid-game | game-design |
| Which zkVM or circuit stack implements the statements in ADR 0018 | proofs |
| Which MPC stack to adopt after the two-player spike | proofs |
