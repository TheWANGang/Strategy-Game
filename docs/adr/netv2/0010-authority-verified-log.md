# ADR 0010: Authority: verified action log

Status: **Proposed**

Supersedes [ADR 0002](../multiplayer/0002-authority-voted-host.md).
See also [ADR 0007](../game-design/0007-design-pillars.md),
[ADR 0011](0011-zero-trust-messages.md),
[ADR 0013](0013-hidden-state-proofs-mpc.md), and
[protocol.md](protocol.md).

## Context

- The game is turn-based strategy with hidden information: fleets, cargo, and
  simultaneous orders.
- A peer that holds the full state can see everything. Giving that state to one
  host makes that host able to cheat, and makes host loss fatal.
- Lockstep, where every peer runs the full simulation, also reveals hidden
  information.
- Players should be able to check each other's moves without being shown the
  mover's private state.

## Decision

The only authorities are:

- the allowed rules, implemented by `sim` and by the proof and MPC programs that
  encode those rules;
- the verified log of actions.

No peer holds official state. A claimed view is accepted only when it follows
from the log, the rules, and that peer's private witness.

- Clients emit moves and other actions as **log entries**.
- Every seated peer stores the public log, verifies each entry, and applies the
  public result.
- Hidden facts appear on the log as commitments. A verifier checks a proof. It
  never receives another player's private state.
- There is no voted host, no host term, and no host snapshot that other peers
  must trust.

The public log is gossiped across the mesh from [ADR 0009](0009-transport-webrtc-mesh.md).
Any seated peer can serve that log to a joiner. Serving bytes is not authority:
the joiner verifies the log itself.

### What "accepted" means

A move is accepted when every honest peer that sees the log entry can verify it.
There is no later "host says yes."

Example: Alice orders a hidden fleet from sea zone S to sea zone T.

- Alice's client checks legality against Alice's private witness.
- Alice publishes `OrderCommit` with a commitment and a proof.
- Bob verifies the proof against the public commitment for that fleet. Bob does
  not learn S or T.
- If the proof fails, Bob drops the entry. Alice's move never enters Bob's log.

After resolve, Alice's view may show the fleet at T. Bob's view shows T only if
the rules say Bob spotted it. The public log still holds commitments, not Bob's
guess.

### Local state is a cache

Each peer's public state is a cache of "verified log, applied with the rules."
If the cache and the log disagree, the log wins and the cache is rebuilt.

A peer may keep a private view cache for the UI. That cache is valid only while
it matches the witness and the sealed public state.

## Consequences

- Hidden information stays with the player who is allowed to know it.
- Cheating by inventing an illegal hidden move fails verification, provided the
  proof system is sound.
- Losing one peer does not lose the public game. The public log survives on the
  remaining seated peers.
- Each seated player must keep a private witness. Without it, that seat cannot
  prove later moves. See [ADR 0014](0014-persistence-reconnect.md).
- `host` is retired. `client` becomes the peer runtime: hold secrets, prove,
  verify, apply the log, drive turns, and catch up joiners.
- Rules must be writable as public state, private state, and reveal conditions.
  See [ADR 0012](0012-public-private-state.md).

## Alternatives considered

- **Voted host holding the full state:** simpler, but the host can see and
  falsify hidden information, and host loss stops the game.
- **Dedicated server:** removes peer trust problems, but needs a live server and
  still concentrates hidden state.
- **Lockstep with full state on every peer:** easy to implement, but every
  client holds hidden information.
- **Commit now, audit later:** cheaper than proofs, but a modified client can
  lie until a later reveal.
