# Growing villages and towns

What published work says about generating settlements, and what the viewer's layout
(`worldgen/viewer/src/cdlod/settlement.rs`) takes from it.

## Sources

- Emilien, Bernhardt, Peytavie, Cani, Galin (2012),
  [Procedural generation of villages on arbitrary terrains](https://perso.liris.cnrs.fr/egalin/Articles/2012-villages.pdf).
  Sites and buildings follow interest maps (slope, water, access, neighbours). Roads are
  least-cost paths that reuse what is there. Parcels grow square to the road.
- Vanegas, Kelly, Weber, Halatsch, Aliaga, Müller (2012),
  [Procedural generation of parcels in urban modeling](https://www.cs.purdue.edu/cgvlab/papers/aliaga/eg2012.pdf).
  Every parcel needs street access; parcels should persist when the plan is edited.
- Bereczki (2024), [The Miskolc Method](https://doi.org/10.3390/heritage7100276).
  Medieval plots 14 to 20 m wide lie in rows that share boundaries, with houses 4 to 6 m by
  8 to 16 m, filled in stages: cottage, wing, outbuildings, closed yard.
- Conzen's burgage cycle: a plot fills up over centuries and is then cleared. Read only
  through later summaries, not in the original.

## What we took

| Rule | From |
| ---- | ---- |
| A site scores by gentle ground, soil, water and distance | Emilien |
| Streets take the easiest ground, the first one to water | Emilien |
| Plots in rows, each taking its boundary from its neighbour | Bereczki, Vanegas |
| Nothing moves as a place grows: each piece has the density it appears at | Vanegas |
| Cottage, outbuilding, wing, then a taller house on the street | Bereczki, Conzen |

## Ours, not from a source

- **Water.** Each start has its own pull to water (`water_pull`). Below 0.3 the place keeps
  to its best ground, below 0.55 it lies a field's width from a stream, and above that it is
  founded at the easiest crossing. There, streets run along both banks from the bridge. The
  bridge is timber at first and stone from density 0.5, when the banks in the middle are paved.
- **The split from game state.** The game would hold a place's seed and density. The rest is
  drawn from those and never read back. Density is a made-up value in the viewer for now.
- **Fields** in bundles of curved strips along the contour. The curve is how strips worked by
  ox teams are usually described; we did not look for a source.
