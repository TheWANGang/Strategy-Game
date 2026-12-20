# ADR 0026: Scale: distance, time and units

Status: **Proposed**

Builds on [ADR 0019](0019-generated-geography.md) (generated geography) and
[ADR 0025](0025-deforestation-and-forestry.md) (forestry). It is in tension with
[ADR 0007](0007-design-pillars.md), [ADR 0020](0020-ancient-to-modern.md) and
[ADR 0021](0021-length-winning-and-staying-in.md): see the end of this record.

## Context

How far apart things are, how long a turn lasts and how many people a unit stands for
decide how the game feels: whether it is about little people working a valley or
armies crossing a continent. These choices also decide how big trees, rivers and
mountains should look next to each other.

Until now nothing fixed them. Generated heights are in real metres, but a map cell
had no size, and parcels, slopes and trees each implied a different scale.

Scale can be reasoned about, not only chosen by taste:

- **Wargame scales.** Wargames fix a *ground scale* (distance per cell), a *time
  scale* (time per turn) and a *force scale* (people per unit), then derive
  everything else from them, such as how far a unit can go in one turn. If a derived
  number is absurd, the design is wrong.
- **Map generalisation.** Anything smaller than a cell can't be drawn literally. It
  becomes a symbol, as on a printed map. A drawn tree is then a symbol for a stand of
  trees.
- **Ratios.** What players feel is mostly ratios: mountain height to world size, a
  journey's length in turns, travel time against working time. Games usually
  exaggerate some of these on purpose. That is fine when it is a stated choice.
- **Working range.** Studies of farming villages (site catchment analysis, the
  infield and outfield system) find that daily work stays within about an hour's walk
  of home: fields close in, woodland and grazing further out. Range is limited by
  walking time, not by what you own.

## Decision

### 1. A cell is 100 metres, so one cell is one hectare

- A world of 512 by 512 cells is about 50 by 50 km: room for several valley systems,
  a plateau or two, and a coast.
- Settlements should be able to nestle in valleys and on plateaus, so a valley floor
  should be several parcels wide.

### 2. Land is divided at two levels

- **Territory parcels** are about 30 to 60 hectares, roughly 600 to 800 metres
  across. Their edges follow the land: rivers, ridges, coasts and changes of ground.
  Think of "a woodland a village works".
- **Core parcels** are about half that size across. They appear around a settlement,
  where land is worked closely: homes, gardens and small fields.
- Territories must not dominate. A settlement's reach is limited by working range
  (below), not by how many parcels it claims.

### 3. Reach comes from walking time

- Workers walk out to their work each day and back. The walk takes time out of the
  working day, so land far from home yields less.
- As a guide, close work stays within about 1 km of the settlement, and woodland and
  grazing within about 4 km. Further away needs an outpost.

### 4. The sim counts days; the day and night you see is ambient

- Every rule is in **days**: walking, building, growth, and the length of a season.
- The rendered day and night cycle is **only for atmosphere**. It drifts slowly and
  smoothly, isn't tied to game time, and has no effect on play, as in *Cities:
  Skylines*. Nobody should notice how fast it changes.
- **Seasons are fixed in length** and are part of the game, so they can be shown:
  snow, autumn colour, bare fields. A season is shorter than a real one; this is the
  one place time is compressed on purpose.

### 5. Game speed sets how many days a turn covers

- A **turn** is a number of days. Faster speeds cover more days per turn, so units
  travel further and building gets further along between decisions. Slower speeds
  give finer control.
- Speed changes **only** how often players decide. Season length, work rates, travel
  costs and yields are the same at every speed, so the balance doesn't change with
  speed.
- A season's length divides evenly by every speed's turn length, so seasons always
  change on a turn. For example, a 12-day season allows turns of 1, 2, 3, 4 or 6
  days.
- Because a turn can cover several days, **orders keep running** without the player:
  a unit that arrives on the second day of a four-day turn carries on with its next
  order instead of standing idle.
- Inside a turn, the game resolves **day by day**. If two players' units meet on the
  third day, they meet on the third day, not at the end of the turn.

### 6. Players command units of workers

- A **unit** is a group of workers with a headcount, plus what it carries. It is
  what the player commands.
- Size matters: more workers get more done, but with diminishing returns, and a
  parcel only has room for so many hands at a task. Each worker eats every day.
- The settlement holds its people. New workers join a unit or form a new one.
- A game starts with **one settlement and two or three units** of about 5 to 10
  workers each.

### 7. Exaggeration in the picture is stated, not accidental

The picture doesn't have to be to scale, but each exaggeration is a named choice for
each presentation layer:

- **Height:** mountains and valleys can be drawn taller than true scale so the land
  reads well.
- **Trees:** at one hectare per cell, a cell of woodland holds a few hundred trees, so
  each drawn tree stands for a group of trees.
- **Houses and trees (amended 2026-12-20):** one shared size exaggeration, true size at
  the closest zooms (up to 300 m view half-width), easing to 2× by 1.5 km. Settlements are
  laid out at 2× spacing once, so houses grow and shrink in place and nothing slides over
  the ground while zooming.
- **Units:** a unit is drawn as a few figures, more for bigger units, with its
  headcount shown. Figures are drawn larger than true scale so they can be seen.
- **Terrain detail is drawn, not simulated.** Shrinking the cell made worlds look more
  varied only because the same generated relief was drawn steeper, and it shrank every
  game distance with it. A finer grid is also too slow to generate (a 1024² world takes
  over a minute). So the cell stays 100 m, and the variety comes from the renderer's
  world field ([ADR 0028](../presentation/0028-world-representation-and-rendering.md)),
  which adds relief within and between cells without changing any distance.

## Consequences

- **worldgen:** heights must fit a 50 km world: uplands of hundreds of metres to
  about a kilometre, and shallow coastal seas, not the present range of about −4,800
  to +5,200 metres. Slope and climbing costs come from the 100 m cell instead of
  unstated assumptions. Today's parcels (about 36 cells) are already the territory
  size; core parcels are new.
- **sim:** the clock is a whole number of days. Turns, seasons and speeds are
  settings at the start of a game and are shared by all players. Units, standing
  orders and day-by-day resolution become central. Balance can be tested once, in
  days, and holds at every speed.
- **presentation:** the day and night cycle and the exaggeration factors belong to
  each presentation layer. Seasons come from the sim.
- **multiplayer:** game speed is chosen when the game is set up. Orders are
  committed at turn boundaries; the days in between are worked out the same way on
  every machine.
- Giving the day and night no effect on play means darkness can't be used for
  surprise or danger.

## Alternatives considered

- **A grand scale** (cells of several km, units as armies). Settlements couldn't sit
  inside landforms, and working a woodland would mean nothing.
- **A very fine scale** (cells of 10 to 20 m). Good for building individual homes, but
  a world would be a single valley.
- **A day and night that matters in play**, with turns as fixed slices of the day.
  Either the sun jumps each turn, or turns become so short that the game turns into
  pausable real time. Rejected in favour of an ambient cycle.
- **Speed changing season length.** This would change how much work fits in a season
  and unbalance the economy between speeds.
- **Households or individuals as the unit.** More detail than the game needs for now;
  left open.

## Tension with earlier records

These records are all still proposed. This scale describes a game about settlements
working the land of a valley region. The earlier records describe nations, fleets and
sea lanes:

- [ADR 0007](0007-design-pillars.md), pillar 2: "the map is a network of major places
  and the routes between them, not a fine grid". Pillar 3 puts ships at the centre.
- [ADR 0020](0020-ancient-to-modern.md): a game spans the ancient era to the modern.
- [ADR 0021](0021-length-winning-and-staying-in.md): eras of 6 to 10 turns, a whole
  game in a night. With turns of one or a few days and 12-day seasons, 6 to 10 turns
  is less than one season.

[ADR 0027](0027-tiers-of-play-and-timescales.md) resolves this: the game starts at this
scale and zooms out through tiers of play, with the detail always simulated.

## Open questions

1. Season length and the turn length of each speed.
2. Are units ever split and merged by the player, and do they have roles?
3. Do households or named people appear later?
4. Exact parcel sizes, and how core parcels are formed around a settlement.
5. How this scale fits with ADRs 0007, 0020 and 0021: see [ADR 0027](0027-tiers-of-play-and-timescales.md).
