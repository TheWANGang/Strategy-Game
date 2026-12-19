# ADR 0019: Generated, realistic geography

Status: **Proposed**

Builds on [ADR 0007](0007-design-pillars.md), pillar 8: geography is generated,
realistic, and decides the network.

## Context

Geography should be central to play: seas, islands, mountains, rivers and the rest
should shape where nations grow, how goods move, and where wars are fought. Each game
should have a new world, generated at random, and the world should look and behave
like a plausible real place.

"Random" alone isn't enough. Some random worlds are dull, some are unfair, and some
make the game unplayable. We want to control the *character* of the worlds we
generate, so a game can be built around different ideas: a naval game across an
archipelago, a land war over mountain passes, a struggle for one central sea.

## Decision

### 1. Features arise from causes, not placement

The generator does not place mountains, rivers or harbours one by one. It runs a
simplified version of the processes that create them, and features arise as a result:

1. **Plates** give the large shapes: continents, ocean basins, and mountain ranges and
   island chains where plates meet.
2. **Elevation and sea level** decide coastlines, islands, straits and inland seas.
3. **Climate** follows from latitude, prevailing winds and terrain: warm and cold
   regions, wet coasts, and dry lands in the rain shadow behind mountains.
4. **Rivers** run downhill from wet high ground to the sea, forming valleys, lakes and
   estuaries.
5. **Land cover** follows from climate and terrain: forest, farmland, grassland,
   desert, ice.
6. **Resources** follow from geology and climate: ore in mountains, timber in forests,
   food in river valleys and plains.
7. **Harbours** form where coastlines are sheltered: bays, estuaries, fjords.

Because the world follows cause and effect, players can reason about it: "beyond
those mountains it will be dry", "that river valley will feed a city". The detail of
each process should be as simple as it can be while still producing believable results.

### 2. Every feature has a job in play

A feature is only worth generating if it changes decisions.

| Feature | Role in play |
|---------|--------------|
| Open sea | Fast routes but exposed; enemy fleets can blockade them |
| Coastal waters | Safer, slower routes that follow the shore |
| Islands | Bases and supply stops that extend naval reach; easy to defend, hard to supply |
| Straits | Natural choke points controlling access between seas |
| Harbours | Where sea and land meet; their quality sets port capacity and shipbuilding |
| Mountains | Barriers to land movement; passes become choke points; source of ore |
| Rivers | Cheap routes into the interior; fertile valleys along them |
| Plains and farmland | Food and population; easy land movement, hard to defend |
| Forests | Timber for ships; slow land movement |
| Deserts | Expensive to cross; few resources |
| Ice and cold seas | Seasonal closures of ports and routes |

The exact list depends on the setting and later rules records. The principle is
that each feature earns its place.

### 3. The world is turned into the network

ADR 0007 makes the game's map a network of places and routes. That network is
**derived** from the generated geography:

- **Places** appear at natural sites: harbours, river mouths, river crossings,
  fertile plains, passes.
- **Routes** follow sea lanes, rivers, valleys and passes. Their length, capacity, risk
  and seasonal availability come from the terrain they cross.

Players see the geography, and they play on the network. Whenever a route is slow,
risky or closed, the geography should show why.

### 4. World character is controlled by tunable characteristics

Generation takes a set of characteristics alongside the random seed. Each describes
the world in terms of play, not algorithms:

| Characteristic | Range | What it changes in play |
|----------------|-------|-------------------------|
| Land and sea | mostly sea ... mostly land | Naval versus land focus |
| Fragmentation | one landmass ... many islands | How much depends on shipping |
| Ruggedness | gentle ... mountainous | Number of barriers and passes; defensive strength |
| Coastline shape | smooth ... deeply indented | Number and quality of harbours |
| Climate span | temperate band ... pole to tropics | Variety of resources; seasonal closures |
| Rivers | few ... many | How easy the interior is to reach and supply |
| Resource spread | concentrated ... even | How much nations must trade or fight for what they lack |
| World size per player | crowded ... spacious | Length of supply lines; time before contact |

**Presets** combine these into named kinds of world, for example:

- **Archipelago:** mostly sea, highly fragmented. Shipping is everything.
- **Continents:** a few large landmasses. Rivers, passes and land logistics matter;
  crossing between continents is a major undertaking.
- **Inland sea:** land wrapped around a central sea with a few straits. Control of
  the sea is the prize.
- **Frontier:** spacious, with resources concentrated far from starting positions.
  Long supply lines from the start.

The characteristics and presets will be tuned by playing. They should be chosen so
each preset produces clearly different games.

### 5. Every generated world is checked before it's played

Generated worlds are tested against requirements, and rejected and regenerated if
they fail. Requirements include:

- **Viable starts:** each nation starts with at least a harbour, food and materials
  within reach.
- **Connected:** every nation can reach the others, by sea or land.
- **Contested:** there are choke points and valuable resources between nations, not
  only behind them.
- **Fair within a stated tolerance:** each start is scored on, for example, resources
  reachable within a few turns, exposed routes, and distance to rivals. Scores must
  be within a tolerance set for the game. Realistic geography is never symmetrical;
  the aim is comparable chances, not identical starts. A game may deliberately allow
  a wider tolerance for asymmetric play.

Because checks are repeated with values derived from the seed, the same seed and
characteristics still always lead to the same chosen world.

### 6. The world is generated once, then kept

- The host generates the world when a game starts, and stores it as part of the
  game's saved state.
- Players receive only the parts of it they can see (pillar 6 of ADR 0007). Whether
  unexplored geography is hidden at the start is an open question.
- Seed, characteristics and generator version are recorded with the game, so a world
  can be regenerated, shared, or compared. But the stored world is what the game
  uses, so improving the generator never changes a game in progress.

## Consequences

- **Exactness across machines.** Because the host stores the generated world, the
  generator doesn't need to produce bit-identical results on every platform. That
  lets it use floating-point maths, which realistic terrain generation relies on,
  without breaking the rules for the sim in
  [ADR 0004](../sim/0004-deterministic-sim.md). This suggests world generation belongs
  in its own crate, outside `sim` and its determinism lints, producing data that
  `sim` loads. That's an architecture decision to make.
- **Generation needs its own tools.** Tuning characteristics needs a way to view many
  generated worlds and their statistics side by side. A world viewer is likely one
  of the first tools worth building.
- **sim:** places, routes and resources become data produced at game start,
  answering part of the sim question about rules as code or data.
- **Balance shifts to measurement.** Fairness comes from scoring starts and rejecting
  bad worlds, so the scoring itself needs care and testing.
- **Settings narrow.** Plates, climate and rivers suit a planet. A historical or
  historical-style world fits best; space settings would need a different generator.
  [ADR 0020](0020-ancient-to-modern.md) proposes history from the ancient era to the
  modern.
- **Generation must serve every era.** Resources and features whose value comes late
  (coal, oil, sites for canals) must be generated from the start, and fairness
  checks must consider all eras. See ADR 0020.

## Alternatives considered

- **Real-world maps:** realistic with no generation work, but the same map every game,
  and players bring knowledge of history.
- **Hand-made maps:** full control and balance, but slow to make, and no new world
  each game.
- **Noise-based terrain without processes:** quicker to build, but features don't
  follow from causes: rivers that don't reach the sea, mountains without rain
  shadows. The world becomes harder to read.
- **Placing features directly** ("put three straits here"): precise control, but
  worlds look artificial and players can spot the pattern.

## Open questions

1. Is unexplored geography hidden at the start, making exploration part of play, or
   is the whole map known and only forces hidden?
2. How large a world, and how many places, keeps turns readable?
3. Which processes are worth simulating, and how simply? (A sim or new worldgen
   category record, once the gameplay needs above are agreed.)
4. Should players choose characteristics before each game, pick a preset, or both?
5. How is a start's fairness scored, and what tolerance is acceptable?
6. Can a generated world be saved and replayed as a scenario, for example to try
   the same world again with different players?
