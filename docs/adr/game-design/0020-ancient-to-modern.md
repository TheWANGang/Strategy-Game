# ADR 0020: From the ancient era to the modern

Status: **Proposed**

Builds on [ADR 0007](0007-design-pillars.md) (power through logistics) and
[ADR 0019](0019-generated-geography.md) (generated, realistic geography).

## Context

The game spans history from the ancient era to the modern. This answers the setting
question in ADR 0007: a historical-style world on a generated planet, not one fixed
period.

Across that span, what actually changes for a logistics game is not mainly weapons.
It's **what can be moved, how far, how fast, and at what cost**. Galleys hug the
coast; sailing ships cross oceans; steamships need coal; railways open up
continents; aircraft ignore terrain altogether. The same world means something
different in each era.

## Decision

### 1. Technology changes the network, not just the units

Advancing through history mainly changes the properties of routes and places: which
routes exist, their length in turns, capacity, risk and seasons. Unit strength
matters too, but the main effect of a new era is a new shape of network on the
same geography.

An illustrative progression (the eras, their names and details are for later
records):

| Era | Sea | Land | What geography means |
|-----|-----|------|----------------------|
| Ancient | Oared and early sailing ships hug coasts; open sea is dangerous | Carts and pack animals; very costly over distance | Rivers are highways; coasts and short sea crossings matter; empires are regional |
| Medieval | Better ships, longer coastal hops | Roads built by nations; castles hold passes | Choke points and fortified places dominate |
| Age of sail | Oceans become crossable; winds and currents set the routes | Little change | Distant islands and coasts become reachable; global trade begins |
| Industrial | Steamships, free of the wind but dependent on coal | Railways transform the interior | Coaling stations make small islands vital; canals cut through narrow land |
| Modern | Oil-fuelled ships; submarines threaten shipping | Motor transport; dense rail | Aircraft extend reach over sea and mountains; oil becomes the critical resource |

### 2. Nations reshape geography with infrastructure

Players build infrastructure that changes the network: roads, ports, fortifications,
canals, railways, coaling stations, airfields. Geography decides where it's possible
and how costly (a railway through a pass, a canal across a narrow isthmus), so
geography stays central even as technology advances.

**Rivers start as barriers.** In ancient times, crossing even a stream is slow: units
wade. Bridges are one of the first major advances, and each bridge opens a crossing.

Infrastructure persists across eras. An old road network or a well-placed port keeps
its value, so earlier decisions carry forward.

### 3. The world's late importance is there from the start

Generated worlds contain everything that will matter in every era from the first
turn: coal and oil deposits, isthmuses where canals could be cut, plains suited to
railways, islands that will become coaling stations. Their significance changes as
eras advance. A barren island can become vital in the industrial era; a desert can
hold the oil that decides the modern era.

### 4. Nations advance at their own pace, and ideas travel along routes

Proposed: the possible eras open up for everyone over time, but each nation adopts
new technology by investing in it. Technology also spreads through contact and
trade: a nation well connected to advanced neighbours catches up faster than an
isolated one. This keeps logistics at the centre: being connected is a source of
progress, not just wealth.

### 5. Few goods at any one time

Pillar 4 of ADR 0007 still applies. Places produce food and industrial capacity
([ADR 0022](0022-logistics-model.md)). New resources can matter in later eras (coal in the
industrial era, oil in the modern), but the number that matters at any one time stays
small. Older resources can fade in importance as newer ones take over.

## Consequences

- **Game length is the biggest consequence** (proposals in [ADR 0021](0021-length-winning-and-staying-in.md)). Playing from ancient to modern in one
  game is long. Options include:
  - starting and ending games at any era (for example from the age of sail to the
    modern era), so a full span is one option among several;
  - pacing eras so the whole span fits a planned number of sessions;
  - campaigns over weeks.

  This links to the open questions on game length and live versus multi-day play.
- **Long games raise the stakes of losing the host.** A campaign lasting weeks makes
  losing it to a vanished host much worse. That strengthens the case for the
  encrypted backup shared among players (option C in
  [ADR 0006](../multiplayer/0006-host-disconnect.md)).
- **World generation must serve every era.** ADR 0019's fairness check has to
  consider each start's prospects across eras, not just at the beginning: a strong
  ancient start can be a weak modern one. Some imbalance between eras may be part of
  the appeal, as long as it's within the stated tolerance.
- **sim:** rules vary by era. That's a strong argument for expressing era-specific
  rules (route properties, unit types, goods) as data rather than code.
- **presentation:** each era needs its own look for ships, units and infrastructure.
  Art scales with the number of eras, so a style that's cheap to vary helps.
- **Complexity:** each era adds rules. Every era should replace at least as much as
  it adds, to keep pillar 4 intact.

## Alternatives considered

- **A single era:** simpler, with less art and fewer rules, and easier to balance.
  But it loses the changing meaning of geography that makes generated worlds
  interesting over a long game.
- **A global clock, with every nation advancing together:** fair and simple, but
  removes progress as a strategic choice and as a reward for good connections.
- **Independent research trees per nation, without spread through contact:**
  familiar from other strategy games, but disconnected from logistics, and isolated
  nations can race ahead implausibly.

## Open questions

1. How many eras, where they begin and end, and how "modern" the modern era is.
   Does it include aircraft? Anything later?
2. Is a full ancient-to-modern game the normal way to play, or one option alongside
   shorter games that start or end at other eras?
3. How do eras advance: by turn count, by player investment, or both?
4. Cultures and names: invented, or drawn from real history, given the world is
   generated?
5. Do nations have distinct cultures or abilities, or do they differ only through
   geography and choices?
