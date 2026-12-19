# ADR 0002: Authority: a voted host

Status: **Superseded by [0010](../netv2/0010-authority-verified-log.md)**

See also [ADR 0003](../net/0003-transport-webrtc-star.md) for how peers connect.

## Context

- Turn-based strategy with **hidden information**. A peer that holds the full
  state can see everything, so the full state must live in exactly one place.
- Played among friends; no dedicated game server is wanted.

## Decision

- **Authority:** one client acts as the authoritative host. Players choose it by
  vote in the lobby, and the choice is visible to everyone. The host holds the full
  state and RNG seed, validates commands, and sends each player only its own view.
  We accept that the host *could* cheat; that's the trust the vote expresses.
- **Topology:** a star around the host, not a mesh. Non-host peers only talk to the host.

## Consequences

- Non-host players cannot see hidden information: they never receive it.
- The host can see everything and could cheat. The vote makes that trust explicit.
- Only the host holds the full state, so losing the host stops the game unless state
  can be handed over (open question 2).
- `host` and `client` are separate roles; every build contains both, so any player
  can be chosen.

## Alternatives considered

- **Dedicated server:** removes the trust problem and the host-loss problem, but
  someone has to run and pay for a server.
- **Lockstep between peers, every peer running the full sim:** simple, but every peer
  holds the hidden information, which defeats it.
- **Cryptographic protocols that avoid a trusted party (commitment schemes, mental
  poker):** possible for some kinds of hidden information, but complex, and they
  constrain the game rules.

## Open questions

1. Live sessions only, or asynchronous play over days? Asynchronous play needs the
   host online for anyone to act, unless state can be handed over.
2. Host loss: pause until the host returns, or migrate? Migration means someone
   else must already hold the full state. Proposed answer in
   [ADR 0006](0006-host-disconnect.md).
3. Does the host also play, or can a non-playing friend host?
4. Where do save games live? (On the host, presumably.)
