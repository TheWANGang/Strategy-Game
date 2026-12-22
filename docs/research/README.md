# Research notes

Notes on existing essays, talks and postmortems, read before settling our
decisions. Each note lists what was read, summarises what the sources argue, and
ends with what it means for our decision records.

These are summaries of other people's work, with short quotes. Read the originals
before relying on a detail. Sources that failed to load are listed as not read;
nothing here is reconstructed from memory.

| Note | Topic | Bears on |
|------|-------|----------|
| [endgame-and-winning](endgame-and-winning.md) | The 4X endgame problem, victory conditions, mop-up | [ADR 0021](../adr/game-design/0021-length-winning-and-staying-in.md), [ADR 0020](../adr/game-design/0020-ancient-to-modern.md) |
| [comebacks-kingmaking-elimination](comebacks-kingmaking-elimination.md) | Runaway leaders, leader-bashing, kingmaking, player elimination | [ADR 0021](../adr/game-design/0021-length-winning-and-staying-in.md) |
| [logistics-and-simultaneous-turns](logistics-and-simultaneous-turns.md) | How games model supply; simultaneous turns | [ADR 0007](../adr/game-design/0007-design-pillars.md) |
| [world-generation](world-generation.md) | Realistic procedural maps | [ADR 0019](../adr/game-design/0019-generated-geography.md) |
| [winning-without-elimination](winning-without-elimination.md) | How war games decide a winner without knocking players out | [ADR 0021](../adr/game-design/0021-length-winning-and-staying-in.md) |
| [networking-and-determinism](networking-and-determinism.md) | Lockstep, desyncs, floating point | [ADR 0002](../adr/multiplayer/0002-authority-voted-host.md), [ADR 0004](../adr/sim/0004-deterministic-sim.md) |
| [rendering-and-multiscale-worlds](rendering-and-multiscale-worlds.md) | CDLOD, 2.5D volume substrate vs. cube meshes, view-ray relief, Radiance Cascades, Töpfer's Law, TWI/regolith place-making | [ADR 0028](../adr/presentation/0028-world-representation-and-rendering.md), [ADR 0029](../adr/presentation/0029-cdlod-floating-origin-renderer.md), [ADR 0023](../adr/architecture/0023-worldgen-and-sim-boundary.md) |
| [place-generation](place-generation.md) | Sites, streets, plots and growth of villages | `worldgen/viewer/src/cdlod/settlement.rs` |

## What the reading changes

The sources mostly support the direction of our records, but they raise these
points, most of them against ADR 0021:

1. **Kingmaking is the biggest new risk.** Vassals and beaten players who can't win
   but can decide who does are the classic kingmaking setup, and the sources rank
   kingmaking as the most disliked multiplayer problem. ADR 0021 makes it more
   likely, not less.
2. **A visible leader invites leader-bashing.** We treated "everyone can see who's
   winning" as a comeback mechanism. The sources treat it as a known problem
   (the three-player problem) that can be a deliberate design choice, but has costs:
   stalemates, and the player who avoided fighting winning.
3. **Being a vassal may still feel like elimination.** Losing places and units
   "still feels bad". A fresh start is praised as a way to keep conflict without
   elimination, but we've rejected it: our world is finite and full by the later
   eras, so there's nowhere to start again.
4. **A decided game should be able to end early.** Two sources suggest the game
   detect a decided outcome and offer to end. Our fixed end prevents an endless game
   but not a pointless final era.
5. **Supply must not be all-or-nothing.** A cut supply line that collapses an army
   immediately feels punishing. Supply should decay gradually, with warning.
6. **Interception in simultaneous turns must not be a pure guess.** Give partial
   information, and resolve conflicts visibly rather than by coin flip.
7. **Realistic terrain without erosion looks wrong; full simulation is slow.**
   Staged generation, with coarse shape constrained first and detail derived
   afterwards, gives control. A triangle/polygon graph maps naturally onto our
   network of places and routes.
8. **The no-floats rule is well supported, and has a cost.** Fixed-point maths means
   writing or vetting our own trigonometry, square roots and supporting libraries.
   The sources also give a checklist of determinism bugs we should guard against.
9. **Lockstep is the wrong model for hidden information.** That supports the
   authoritative host, which the sources note is a single point of failure, as
   ADR 0006 already deals with.

## Leads not yet read

- Cole Wehrle, "King Me: A Defense of King-Making in Board Game Design" (GDC talk).
- Lewis Pulsipher, "The Three-Player Problem", in *Tabletop: Analog Game Design*
  (Costikyan and Davidson, eds., 2011).
- Skeleton Code Machine, "Is kingmaking cursed?" (part 3 of the series).
- David Sirlin's multiplayer balance series (linked from his slippery slope article).
- The Thoughtful Gamer, "Losing Propositions: Kingmaking as a Design Challenge"
  (failed to load).
- Amit Patel, "Polygonal Map Generation for Games" (failed to load).
- Martin O'Leary, "Generating fantasy maps" (failed to load).
