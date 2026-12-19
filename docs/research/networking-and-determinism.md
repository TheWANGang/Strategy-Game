# Networking and determinism

## Sources read

- Paul Bettner (with Mark Terrano), [1500 Archers on a 28.8: Network Programming in Age of Empires and Beyond](https://www.gamedeveloper.com/programming/1500-archers-on-a-28-8-network-programming-in-age-of-empires-and-beyond),
  Game Developer, 22 March 2001.
- Glenn Fiedler, [Floating Point Determinism](https://gafferongames.com/post/floating_point_determinism/),
  Gaffer On Games, 24 February 2010.
- Glenn Fiedler, [Deterministic Lockstep](https://gafferongames.com/post/deterministic_lockstep/),
  Gaffer On Games, 29 November 2014.
- Maksym Hryniv, [Cross platform RTS synchronization and floating point indeterminism](https://www.gamedeveloper.com/programming/cross-platform-rts-synchronization-and-floating-point-indeterminism),
  Game Developer, 7 January 2015.
- Andrew Weinkove (Tundra Games), [Minimizing the Pain of Lockstep Multiplayer](https://www.gamedeveloper.com/programming/minimizing-the-pain-of-lockstep-multiplayer),
  Game Developer, 24 November 2015.

## What they say

**Lockstep runs the same simulation everywhere and sends only commands.** Age of
Empires scheduled commands two turns ahead and stopped the game on any divergence:
"Any simulation that ran differently was tagged as "out of sync" and the game
stopped." Checksums covered the world, objects, pathing and the random number
generator, yet bugs still got through. "Metering is king": detailed logs and
recorded games, replayed as test cases, were the main debugging tools. The article
notes cheats revealing hidden information locally were possible, because every
machine has the full state.

**Floating point is a recurring source of desyncs.** Fiedler collects shipped
examples: sine and cosine differing between processor makers, replays breaking
across compilers and between debug and release builds. Results can be made
reproducible with tight control of compiler and processor settings, but there's no
general cross-platform guarantee. Even integer code needs care: one team found
integer modulo was implementation-defined in C++.

**Teams that went cross-platform banned floats.** Hryniv's RTS desynced across PC,
Mac, iOS and Android until he moved to 64-bit fixed-point: "Your unit could follow a
different path or take less damage or even die only on one machine." The cost: lookup
tables for trigonometry, slow square roots, and rewriting physics, pathfinding and data
structures himself. Weinkove's team did the same: "Achieving flexible cross platform
play like this just would not have been possible with floating point maths".

**Practices from Tundra Games** (Weinkove):
- simulation code kept apart and reviewed with extra care;
- floats banned in the simulation, with debug builds raising an exception if one is used;
- each step, save the state, reload it, step it again and compare, catching both
  simulation and serialisation bugs;
- on a mismatch, find the first byte that differs;
- automated overnight games to catch rare desyncs;
- bugs they hit: two random-number calls in one expression evaluated in different
  orders by different compilers, and an unstable sort without a tie-break.

## What it means for us

- **Lockstep doesn't suit hidden information**, because every machine has the full
  state. That supports our authoritative host
  ([ADR 0002](../adr/multiplayer/0002-authority-voted-host.md)). The sources note
  their peer-to-peer designs had no single point of failure; our host is one, which
  [ADR 0006](../adr/multiplayer/0006-host-disconnect.md) addresses.
- **The no-floats rule** ([ADR 0004](../adr/sim/0004-deterministic-sim.md)) **is well
  supported**, especially for browser plus native. Budget for its cost: fixed-point
  arithmetic, trigonometry and square roots, and vetting every library `sim` uses
  (our allowlist already forces this).
- **Add to ADR 0004** (or a follow-up record):
  - a save, reload, step and compare test;
  - tooling to find the first point of divergence;
  - automated games between bots, run regularly;
  - recorded games as test cases;
  - determinism checklist items: stable sorting with explicit tie-breaks, and random
    draws in a defined order. Rust defines evaluation order, which helps, but
    `sort_unstable` and similar must be avoided or given full tie-breaks.
- Our clippy lints already ban float arithmetic in `sim`, the equivalent of Tundra's
  debug exception, enforced at compile time instead.
