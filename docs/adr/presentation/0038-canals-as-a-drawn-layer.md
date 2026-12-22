# ADR 0038: Canals as a drawn layer over the world

Status: Proposed

Builds on [ADR 0035](0035-railways-as-a-drawn-layer.md) (railways as a layer).

## Context

Canals cut through narrow land in the industrial age, so like railways they come and go in play
while the generated world stays. Water lies level: where the ground rises, a canal needs locks.
Waters differ in size by a hundred times, from a stream a rowing boat fills to an open sea, and
the works between them should differ as much.

## Decision

**A layer like the railways.** Planned by the viewer (`canal.rs`), off by default, cut into the
ground by `synth_at` (`canal_ground.wgsl`), solids traced per dab (`canal_fields.wgsl`,
`art/canal.wgsl`). The checkbox stands in for the game.

**Dug where two waters come close.** The isthmuses worldgen lists between seas, the cheapest cuts
between rivers and lakes, and an arm from a village to the nearest water with boats. Canals keep
off the ground a town and its station want.

**Sized by the smaller water.** It sets the class, and the class sets everything else: channel,
lift, chamber, gates, boats. Narrow locks lift 4 m and are worked with balance beams; broad ones
take sailing barges; ship locks stand in pairs, lift 17 m and are worked from a control house.

**Pounds and locks from the ground.** The drawn ground is read back along the way. The water
steps by one lift where the ground has drawn half a lift away from it. A small canal crosses
streams and hollows on an aqueduct.

**Built of the country's stone.** The rock under each lock gives brick, pale, buff or dark stone.

**Boats are a function of time,** as trains are. Gates, water and boat follow one timetable, so a
boat never meets a shut gate. A pair of ship locks works against itself: one empties into the other.

**Canals come first, railways after.** A railway is told of each canal as water, higher for
bigger boats, and bridges it by its own rules. No pier stands in a canal: an iron bowstring
girder spans it, its arch as high as the span asks.

**Tall boats have the right of way.** Clearing masts would take railway ramps over a kilometre
long, so over barge and ship canals the span rises between two towers instead. The boats' timetable
says when it must be up; the trains' is laid out around that, with a wait at the signal where a
crossing would not fit. Narrowboats pass under a fixed span.

## Consequences

- The canals share one index with the railways and roads ([ADR 0039](0039-crossings-worked-out-by-shaders.md)),
  which also says how roads cross them.
- A bridge that lets ships by holds trains up, and a train's timetable depends on every bridge it
  crosses. Boats that pass under one keep to rounds of 600 or 900 s, doubled as needed, so the
  whole still repeats and stays a function of time.
- Canals are not part of the simulation: they carry nothing.
- The cost on a GPU has not been measured.

## Alternatives considered

- **One lock scaled to fit.** Simple, but a stream lock enlarged reads as a toy, not as big.
- **A river with a level bed.** No locks, so either water that climbs or cuttings through hills.
