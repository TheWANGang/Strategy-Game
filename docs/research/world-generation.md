# World generation

## Sources read

- Federico Tomassetti and Bret Curtis, [Diving Into Procedural Content Generation, With WorldEngine](https://www.smashingmagazine.com/2016/03/procedural-content-generation-introduction),
  Smashing Magazine, 28 March 2016.
- Amit Patel, [Mapgen4](https://www.redblobgames.com/maps/mapgen4/), Red Blob Games,
  2018 (updated 2023), and parts of its blog posts on
  [elevation](https://simblob.blogspot.com/2018/08/mapgen4-elevation.html) and
  [rainfall](https://simblob.blogspot.com/2018/09/mapgen4-rainfall.html).

Not read (failed to load): Amit Patel, "Polygonal Map Generation for Games";
Martin O'Leary, "Generating fantasy maps".

## What they say

**WorldEngine simulates.** Its pipeline: noise for a starting height map; plate
simulation raising mountains; flooding from the edges until a target share of land
is reached; temperature from elevation and latitude; precipitation; hydraulic erosion,
routing water downhill to carve rivers and form lakes; then biomes from temperature
and humidity. The authors argue "If you do not simulate erosion you will never obtain
realistic maps", but also that "no one wants to wait ten hours", so simulate only
what matters, "perhaps approximately". Seasons are skipped to save time. The world
is a grid of tiles with layers of data.

**Mapgen4 approximates, for speed and control.** Its page invites you to "paint
mountains, valleys, and oceans on the map", and the map "will simulate evaporation,
wind, and rainfall to determine biomes and rivers". Elevation comes first; coasts
and rivers are derived from it; rainfall uses a simple wind model with more rain
where air rises over mountains. Patel accepts some artefacts in return for speed.
It's built on a triangle mesh (Delaunay triangulation with Voronoi regions), which
he presents as a basis for towns, biomes, nations and watersheds.

## What it means for us

- **Erosion, or something like it, matters for realism**: rivers that run to the sea
  and valleys that make sense. Full simulation is slow; mapgen4 shows a cheaper
  approach still gives believable rivers and rain shadows. ADR 0008's "as simple as
  it can be while still producing believable results" is the right framing; the
  choice of method is still open.
- **Staged generation gives control.** Fix or constrain the large-scale shape first
  (land and sea, mountain ranges), then derive rivers, climate and land cover. Our
  tunable characteristics would act mostly on the early stages. That may give more
  reliable fairness than generating freely and rejecting bad worlds.
- **A triangle/polygon mesh fits our network** of places and routes better than a
  tile grid: regions become candidate places, edges become candidate routes, and
  rivers follow the mesh.
- **Neither source discusses floating point or determinism**, so ADR 0008's reasoning
  on letting the generator use floats remains our own.
