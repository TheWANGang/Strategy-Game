# ADR 0052: Identity exchange: a channel of its own, and one call

Status: Proposed

## Context

An incoming signaling link does not say who is calling ([ADR 0050](0050-signaling.md)), and
the signaling server can read and change what passes over it. [ADR 0049](0049-peer-identity.md)
has a challenge that proves who holds a key and covers the connection's certificates.
Nothing carried it between peers yet.

This is also the first subsystem with a data channel of its own, so it sets an example.

## Decision

- **Peers prove who they are after connecting,** on the data channel `identity/v1`. Each
  sends its id and a nonce, then a signature. Both do the same, at the same time.
- **It is one async call,** `exchange`, which returns the other peer's id. Setting up is a
  step with a result, as in [ADR 0047](0047-transport-crate.md). Handlers are for what
  happens on its own.
- **The caller says whom it expects,** or that it accepts anybody. A dialing peer knows, and
  cannot forget to compare.
- **`transport-rtc` reports the fingerprints,** and this crate reads them there. A
  description with more than one is refused, as DTLS accepts a certificate that matches any
  of them.
- **The crate has no tasks and no timers.** The layer above has a time limit for connecting
  anyway, and closes the connection.
- **Each subsystem's crate declares its channel.** The ids are listed in the
  [netv3 README](README.md#data-channels), so that no two are the same.
- **The messages are protobuf, inside the crate.** Unlike those of signaling, no server
  needs them.

## Consequences

- Somebody between two peers, such as a dishonest signaling server, is noticed before the
  game uses the connection.
- The layer above has to hold back other channels until the exchange is done.
- Two peers with incompatible versions cannot tell each other so, as labels are not sent. A
  new version gets a new channel id, and the exchange with an old one runs out of time.
- A peer that is refused only sees the connection close, not why.

## Alternatives considered

- **Proving over the signaling link, before connecting.** Refuses strangers earlier, but the
  certificates that a connection really uses are only certain once it is there.
- **A handler trait.** Like the transports, but the outcome would arrive far from the code
  that waits for it, for something that happens once.
- **The caller passes the fingerprints.** Leaves `transport-rtc` alone, but passing wrong
  ones, or two in the wrong order, would be easy.
- **A last message that says "accepted".** Its sender would still not know that it arrived.
