# ADR 0047: Transport: one crate, handler traits, declared channels

Status: Proposed

## Context

Version 2 split transport into an abstraction and two backend crates. A session ran its
whole handshake inside one future and ended with a single data channel, `sg`.

- Every subsystem shared that channel, so one lost packet or large message held up all
  of them.
- Callers had to keep polling: the game drove the mesh in slices of 25 ms so that it
  could also send.

The browser and the `webrtc` crate both report events through callbacks, and both
support many channels on one connection.

## Decision

- **One crate, `transport-rtc`,** holds the interface and both backends. The target chooses
  the backend, so nothing above has to.
- **Events arrive on handler traits,** `PeerHandler` and `ChannelHandler`. Calls that set
  a connection up are async and return their result. `send` is neither: it queues the
  message or fails at once.
- **Each subsystem has its own data channel,** with its own ordering and reliability.
- **Both peers declare the same channels, with fixed ids** (WebRTC calls them
  "negotiated"), before the offer or answer. Each handler is in place before a message
  can arrive, and it does not matter who offers.
- **It does not signal.** It produces and accepts offers, answers and candidates;
  carrying them is another layer's work.

The exact rules are in the [crate's README](../../../crates/networking/transport-rtc/README.md).

## Consequences

- A stalled subsystem no longer holds up the others' messages. They still share the
  connection's bandwidth.
- Both peers need the same list of channels, so changing it is a protocol change.
- Channels cannot be added to a running connection. That would need renegotiation, or
  in-band channels, and nothing needs it yet.
- Handlers run on Tokio tasks natively, so they must be `Send + Sync` there and must not
  block.
- Backends are held to the same behaviour by one set of scenarios, run natively, in a
  browser, and in part between the two.

## Alternatives considered

- **Results through callbacks too.** Uniform, but an error would arrive far from the call
  that caused it.
- **Channels opened by one side.** Flexible, but each subsystem would need a rule for who
  opens, and both opening at once gives two channels.
- **Separate backend crates,** as in version 2. More manifests and boundaries, for a
  choice the target already makes.
- **One channel with our own multiplexing.** Keeps the shared ordering that is the problem.
