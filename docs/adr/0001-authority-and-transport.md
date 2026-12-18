# ADR 0001: Authority model and transport

Status: **Proposed**

## Context

- Turn-based strategy with **hidden information**. A peer that holds the full
  state can see everything, so the full state must live in exactly one place.
- Runs in the browser and natively.
- Played among friends; no dedicated game server is wanted.

## Decision (proposed)

- **Authority:** one client acts as the authoritative host. Players choose it by
  vote in the lobby, and the choice is visible to everyone. The host holds the full
  state and RNG seed, validates commands, and sends each player only its own view.
  We accept that the host *could* cheat; that's the trust the vote expresses.
- **Topology:** a star around the host, not a mesh. Non-host peers only talk to the host.
- **Transport:** WebRTC data channels (reliable, ordered), behind the `net` crate's
  trait so a WebSocket relay can be substituted without touching `session` or `sim`.
- **Signaling:** a small rendezvous service is still required to set up WebRTC
  connections, plus STUN, and TURN for peers behind restrictive NATs.

## Open questions

1. Live sessions only, or asynchronous play over days? Asynchronous play needs the
   host online for anyone to act, unless state can be handed over.
2. Host loss: pause until the host returns, or migrate? Migration means someone
   else must already hold the full state.
3. Does the host also play, or can a non-playing friend host?
4. Where do save games live? (On the host, presumably.)
