# ADR 0007: Design pillars: power through logistics

Status: **Proposed**

## Context

We want a turn-based strategy game about nations, with ships, where military and
economic logistics are at the centre. It should be about strategy, not bookkeeping:
players shouldn't need a spreadsheet to play well.

This record sets the pillars that later game-design records should follow. It
doesn't fix the setting, numbers or detailed rules. Those come later and should be
checked against these pillars.

## Decision

### Pillar 1: Power is what you can move, not only what you own

Production happens at places, but it only becomes power when it arrives where it's
needed: at a front, a shipyard, or a growing city. A smaller nation with a tight,
well-protected network should be able to beat a larger one with long, exposed lines.

### Pillar 2: The map is a network of major places and the routes between them

- The map is made of **places** (ports, cities, resource regions, sea zones) connected
  by **routes** (sea lanes and land routes), not a fine grid.
- Routes have a **length**: goods and forces take turns to travel along them.
- Places have a **capacity**: a port can only load and unload so much each turn.
- Geography creates **choke points**, such as straits, passes and key harbours,
  which are worth fighting over for what passes through them.

### Pillar 3: Ships carry both the economy and the war

- Cargo ships, warships and escorts come from the same shipyards. Every ship built
  is a choice between trade and force.
- **Routes can be blockaded.** A fleet or army holding a sea lane, pass or route
  cuts supply through it, so keeping routes open matters ([ADR 0011](0011-logistics-model.md)).
- Naval power is mostly about **who can use the sea lanes**. Blockades, raiding and
  holding choke points are goals in their own right, not just a prelude to battles.

### Pillar 4: Few goods, standing orders, attention where it matters

- Places produce **food and industrial capacity**, and only a few resources matter
  in any one era, not a long list of commodities ([ADR 0011](0011-logistics-model.md)).
- Supply reaches places **by connection** through the network. You manage the
  network, not individual shipments.
- The game **draws attention to problems**: a cut route, a blockaded port, a front
  running short. A turn where nothing is wrong should be quick.

### Pillar 5: War runs on supply

- Armies and fleets consume supply. Forces cut off from supply weaken.
- Fighting near home is cheap; fighting far away is costly and fragile. Overreaching
  stretches a nation's lines thin, and those lines become targets.
- This is the main check on a leading nation snowballing: growth means longer, more
  exposed lines.

### Pillar 6: You see what your network can see

- Players see their own network, plus what their ships, ports and scouts can observe.
- Fleets at sea are hidden unless spotted. Finding the enemy is part of play.

### Pillar 7: Everyone plans at once, then the turn resolves

- All players submit orders for a turn at the same time, without seeing each
  other's. Then movement, interception and combat resolve together.
- With alternating turns, the moving player would always know where enemy ships are,
  which makes interception trivial. Simultaneous turns make reading your opponent
  part of the game, and players plan at the same time instead of waiting.
- Resolution should be quick to follow, and show clearly what happened and why.

### Pillar 8: Geography is generated, realistic, and decides the network

- Each game has a new, randomly generated world that looks and behaves like a real
  place. Seas, islands, mountains, rivers, forests and climate arise from simplified
  natural processes, rather than being placed.
- Geography is central to play. Places appear where geography favours them, and every
  route's length, capacity, risk and seasons come from the terrain it crosses.
- The character of generated worlds can be tuned, so games can be built around
  different ideas: an archipelago, continents, an inland sea.
- Details are in [ADR 0008](0008-generated-geography.md).

## Consequences

- **game-design:** answers "turn order or simultaneous orders?" (simultaneous), and
  "what is the map?" (a network of places and routes, generated; see pillar 8). Later rules records should state which pillars they serve.
- **sim:** state is a graph of places and routes holding integer quantities, with
  forces in transit as part of the state. Simultaneous resolution needs a
  deterministic order for everything that happens "at the same time", for example
  two fleets arriving at the same sea zone.
- **protocol and multiplayer:** a turn's orders are submitted as one sealed set.
  Networking v2 keeps those orders private and resolves the turn without a host;
  see [ADR 0013](../netv2/0013-hidden-state-proofs-mpc.md) and
  [ADR 0015](../netv2/0015-session-turns-joiners.md). Waiting for the
  last player to submit becomes a question to decide (for example a turn timer).
- **presentation:** the network, its flows and its weak points need to be easy to
  read at a glance. That probably matters more than detailed art.
- **Risk: complexity creep.** Logistics games easily turn into spreadsheets. Every
  new rule should have to justify itself against pillar 4.

## Alternatives considered

- **A fine grid or hex map:** more tactical detail, but routes, capacity and choke
  points become implicit, and logistics harder to see. Moving many units across
  many cells adds work without adding much strategy.
- **Detailed economy with many goods and production chains:** deeper for players who
  enjoy optimising, but against the goal of not being overly technical.
- **Ordering individual shipments each turn:** precise, but turns become chores.
  Standing orders keep the focus on the network.
- **Alternating turns:** simpler to resolve and explain, but interception and
  hidden movement lose most of their meaning.

## Open questions

1. **Setting:** proposed in [ADR 0009](0009-ancient-to-modern.md): history from
   the ancient era to the modern, on a generated world.
2. **Land forces:** a full part of the game, or mostly naval with land only for
   holding places?
3. **Players and length:** how many nations, and one evening or a campaign over weeks?
   Spanning ancient to modern ([ADR 0009](0009-ancient-to-modern.md)) makes this pressing.
   [ADR 0010](0010-length-winning-and-staying-in.md) proposes a full game in a night, with eras as chapters.
4. **Diplomacy:** formal agreements (trade deals, alliances, rights of passage) in the
   rules, or left to players talking to each other?
5. **Winning:** proposed in [ADR 0010](0010-length-winning-and-staying-in.md): there is no win condition,
   only a leaderboard for fun; removed players become barbarians.
6. **Waiting for orders:** proposed in [ADR 0010](0010-length-winning-and-staying-in.md): a turn timer, and a missed turn
   keeps running standing orders.
