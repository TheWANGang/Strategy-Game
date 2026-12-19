# ADR 0011: Logistics: production, resources and supply

Status: **Proposed**

Builds on [ADR 0007](0007-design-pillars.md) (pillars 1 to 5),
[ADR 0008](0008-generated-geography.md) (geography decides the network) and
[ADR 0009](0009-ancient-to-modern.md) (technology changes the network). Informed
by the research notes on
[logistics and simultaneous turns](../../research/logistics-and-simultaneous-turns.md).

## Context

Logistics is the centre of the game: power is what a nation can move (pillar 1).
This record sets out the basic model: what places produce, how resources are used,
and how supply reaches places and armies.

**Overextension should not be a rule of its own.** Large nations should become harder
to hold because of how logistics works, so the same rules that make a small nation
strong make a sprawling one fragile.

The model must stay readable and avoid bookkeeping (pillar 4). Players should
manage a network, not shipments.

## Decision

### 1. Places produce food and industrial capacity

- **Food** comes from farmland, river valleys, plains and fishing coasts. It feeds
  population and armies.
- **Industrial capacity** comes from population and local resources. It builds
  ships, armies and infrastructure, and is used **where it is**: a shipyard builds
  ships where it stands.

### 2. Resources are located, and distance shows up as build time

- **Resources** (for example timber, ore, coal, oil, aluminium) are found where
  geography puts them. Only a few matter in any one era (ADR 0009).
- Using a resource **next to its source is cheap**. Using it **far away is
  expensive**.
- Resources don't physically travel. The cost of moving them is **folded into build
  time**: building something that needs aluminium takes a couple of turns next to an
  aluminium mine, and many more far from one.
- Build time is calculated from the **network as it currently stands**: route length,
  capacity, and which routes are open.

### 3. Cutting the route to a resource stops dependent production

- If the direct route is cut but a longer one exists, production continues more
  slowly.
- If no route to any source remains, production that depends on it **stops**.

### 4. Resource output is limited

- A source can only supply so much. Builds drawing on the same source **compete**
  for it.
- By default, competing builds **share** the available output. A player can mark a
  few builds as **urgent** to give them first claim.
- How output is limited (for example a rate per turn, or a number of builds at full
  speed) is still open.

### 5. Resource sources never run out

For now, mines and other sources are **infinite**. Their output per turn is limited
(section 4), but they never deplete. Depletion can be revisited later (see
Alternatives considered).

### 6. Supply arrives by connection, and armies blockade completely

- **Food and military supply** reach a place or army if it's **connected** to a
  source through routes that aren't blocked. Goods don't physically travel; there are
  no shipments to track.
- The level of supply falls with distance and the capacity of the routes involved.
- A **normal army or fleet** holding a route, pass or sea zone **blockades it
  completely**: nothing passes through for its enemies.
- This is the same model as resources (section 2): everything works by connection
  through the network as it stands.

### 7. Overextension emerges

No rule says large nations are weak. Instead:

- **Distance costs:** far-off places get less supply and build more slowly.
- **Capacity saturates:** more territory puts more demand on the same routes.
- **Exposure grows:** more routes mean more places an enemy can blockade.
- **Eras change the scale:** roads, sailing ships, steam and rail extend what can
  be held, so the same rules let industrial empires grow larger than ancient ones.

### Deferred and stretch goals

- **Stretch goal: route capacity by weight.** Route capacity is abstract at first.
  As a stretch goal, it could be measured in weight: each route carries so many
  tonnes per turn, and armies' supply needs, troop movements and resources for
  construction each have a weight. Routes would saturate realistically, and a route
  good enough for grain could be too weak for an industrial army's munitions.

- **Skimming by very small forces:** a force too small to blockade a route might
  instead take a share of what passes through. That would support barbarians and
  raiders ([ADR 0010](0010-length-winning-and-staying-in.md)). Possibly later; not
  part of the first version.

## Consequences

- **Changes pillar 3 of ADR 0007.** Goods aren't physically in transit, so convoys
  aren't intercepted. Instead, routes are **blockaded**. Pillars 3 and 4 and related
  text are updated to match.
- **One mechanism for the whole economy and war.** Resources, food and military
  supply are all connection through the network. That's simpler to build, explain
  and display.
- **sim:** each turn, connection and supply are calculated over the network of
  places and routes. These graph calculations must be deterministic
  ([ADR 0004](../sim/0004-deterministic-sim.md)), including how ties between equal
  routes are broken.
- **Simultaneous turns:** the order matters. For example, does a blockade set up this
  turn cut supply this turn, or from the next?
- **presentation:** players must be able to see supply connections, bottlenecks,
  blockades and stalled production at a glance.
- **Raids are about position.** With no goods in transit, raiders and barbarians
  hurt a nation by blockading routes and taking places, not by capturing cargo.
  Barbarian plunder comes from raiding places (ADR 0010).

## Alternatives considered

- **Physical flows of goods**, with quantities in transit that can be intercepted:
  realistic and rewards raiding directly, but there's much more to simulate, display
  and understand.
- **Resources as goods that are shipped:** makes resource routes tangible, but adds
  shipments to manage. Folding transport into build time keeps the strategic choice
  of where to build without the bookkeeping.
- **A separate overextension rule** (for example penalties above a certain size):
  simple, but arbitrary, and it doesn't respond to geography or technology.
- **Perishable food:** another cost of distance; left out for now.
- **Finite mines that run down over several eras:** would make regions' value change
  over time, but adds tracking and tuning. Left out for now: sources are infinite.

## Open questions

1. **How is resource output limited**: a rate per turn, a number of builds at full
   speed, or something else?
2. **Does stopped production resume** when a route is restored, or is the work lost?
   (Assumed to resume.)
3. **How quickly do cut-off forces weaken?** The research suggests a gradual decline
   with warning, not collapse in one turn. Should armies carry some supply with them?
4. **How does supply fall with distance and capacity**, and how is that shown?
5. **How is control of a place affected by its connection to the centre?** Authority
   weakening with distance would add to overextension. Should it be its own flow, or
   follow from supply?
6. **Living off the land:** can armies forage, especially in early eras, draining the
   places they pass through?
7. **Stockpiles and depots:** can places store supply to last through a blockade?
8. **Rights of passage:** can supply pass through other nations' territory or waters,
   and what agreement does that need?
9. **Which resources exist in each era**, and are they visible from the start or
   revealed by technology?
10. **Do nations trade resources**, and how does a trade agreement affect build time?
