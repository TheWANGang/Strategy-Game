# Worldgen art direction

What a generated world should be, and the rules the generator follows to get there.

## The aim

Worlds that are believable and worth playing. Real land is the reference, but real land
is often flat, uniform and hard to read; ours should be the same land with the contrast
turned up: clear ranges, readable coasts, distinct climates, and places you want to settle.

## Principles

1. **Plan the causes, simulate the effects.** Never draw a shape. A feature we want (a
   harbour, a lagoon, an island chain, a range with passes) is made by placing the causes
   nature would need (a drowned valley, a sand bar on a shallow shelf, a ridge running out
   to sea, uplift with saddles) and letting one model shape everything. That keeps the world
   coherent: every feature went through the same physics as its neighbours.
2. **Places find their site.** A placed feature searches for a spot that already nearly
   offers it, then strengthens it there. A harbour goes where a big river meets the sea in
   a deep valley, not at a random point.
3. **Rock decides character.** Hard rock holds cliffs, headlands and crags; soft rock wears
   into bays, vales and low coasts. The same rule shapes rivers, hillslopes and the shore.
4. **Water organises the land.** Every slope leads to a valley, valleys join, rivers run
   downhill to the sea and meet it at its level. Parcels and borders follow the same
   drainage (big rivers and ridges become borders by cost, not by special case).
5. **One world, no edges.** The full world wraps both ways (a torus, drawn flat). Latitude
   repeats with y; climate comes from latitude belts whose edges wander, then from ranges
   (rain shadow, height). A bounded regional map fades to sea at its frame instead of
   cutting a coast.
6. **Nothing that only noise made.** No specks of land, no shoals in mid-ocean, no
   straight climate rows, no combed parallel ridges across a whole terrane.

## Artifacts found in review (2026-12-20) and what fixed them

| Artifact | Cause | Fix |
| --- | --- | --- |
| Blotchy shallows in open ocean | sea floor was raw noise | sea floor from distance to land: shelf of varying width, slope, deep (coast.rs) |
| Scattered one-cell islets | noise fringe at sea level | land patches under ~0.3 km² sink (coast.rs) |
| Continents cut by the map frame | no edge handling on bounded maps | land fades to sea in the outer 6% (terrain.rs) |
| Every coast the same texture | no coastal process | waves cut soft, low, exposed coast back; hard rock stands (coast.rs) |
| Combed parallel ridges | straight fold axes and strike across a terrane | fold axes bend and plunge, beds warp in broad domes (geology.rs) |
| Straight climate and sea-ice rows (torus) | climate looked up per row | belt edges wander with broad noise, per cell (climate.rs) |
| Torus land only thin range ribbons | spines too strong and narrow | spines weaker and wider, on top of continents |

## Places made on purpose (coast.rs)

- **Harbour (ria):** the lower valley of a big river is drowned: narrow mouth, widest a
  third of the way in, river at the head, valley sides as shores.
- **Lagoon:** on a low, soft, gently shelving coast, a sand bar runs parallel to the coast
  (fitted to it, bowed seaward), broken by an inlet and a smaller gap; calm shallow water
  behind. Only on grids finer than 500 m.
- **Archipelago:** a ridge that runs into the sea carries on as a chain of islands that
  shrink and thin out unevenly, each elongated along the chain with islets beside it, on a
  shallow bank that blends into the sea floor.

Each is recorded in `grid.places` for play.

## Next

- Feature curves (breaklines) for coasts and cliffs, so a cliff is a true face at any zoom.
- Sediment: beaches and spits fed by rivers and longshore drift instead of rules.
- Basins and rifts between ranges on the torus; fewer, longer rivers with floodplains.
- Places in game state (named harbours, lagoons) and exported with the world.
