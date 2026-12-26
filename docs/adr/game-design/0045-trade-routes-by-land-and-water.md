# ADR 0045: Trade routes by land and water

Status: **Proposed**

Drafted by Claude for Ben, 2026-12-25, for the team to review. Nothing here is built yet, apart from
what Context describes.

Builds on [ADR 0007](0007-design-pillars.md) (power is what you can move),
[ADR 0020](0020-ancient-to-modern.md) (what each era can sail),
[ADR 0032](0032-core-gameplay-loop.md) (jobs and trade routes are what players do) and
[ADR 0041](0041-town-building.md) (goods travel by road). It takes a side in a conflict with
[ADR 0022](0022-logistics-model.md) that ADR 0032 and 0041 left open.

## Context

Towns trade today. A town with a trading post sends goods to another, merchants carry goods from
where they are cheap to where they are dear, and towns ask for what they lack. All of it goes by road.

- **Moving goods is free and has no limit.** 5,000 grain goes down a track as easily as 1. So a better
  way of moving goods can only be quicker, and the main strength of ships, bulk, is worth nothing.
- **There are no standing routes.** Every load is sent by hand or by a keeper.
- **Nothing needs the sea.** A new village borders on an old one and has a road to it.
- **Water is only looked at.** The map shows which water a boat could use, and no rule goes by it.

Towns also have loyalty now ([ADR 0043](0043-the-hall-and-its-keeper.md)). It counts distance by road and goods
sent, so whatever changes about trade changes loyalty too.

## Decision

### 1. One network, with several kinds of way

Tracks, cart roads and coastal lanes are all ways between two places. Each has a length, a speed and a
**capacity**: how much it carries in a day. Goods and merchants take the quickest way over all of them,
changing from cart to boat at a dock.

### 2. Capacity is what makes a way better

What a way cannot carry today waits in the town that sends it, and goes on the next days. First guesses:

| Way | Goods | Speed |
|-----|-------|-------|
| Track | 30 a day | 200 m a day |
| Cart road | 120 a day | 400 m a day |
| Coastal lane | 300 for each boat and trip | 600 m a day |

### 3. Between towns goods travel; between nations supply is by connection

ADR 0022 says that nothing is in transit. At the scale of towns we keep goods that travel: players see
them, and wait for them. ADR 0022 stays the model for nations, where there would be too many to follow.

### 4. Docks open the water

- A **dock** is a building on a shore by water that boats can use: the sea, a lake, or a river at least 20 m
  wide. It takes the place of the fishery. **A town without a dock has no boats.**
- **Fishing is an order.** A dock makes nothing until its boats are sent to a stretch of sea, and the further off
  that is, the less they bring in. Keepers and neighbours may give the order too.
- The same docks serve trade. A lane runs between two docks whose waters are joined.
- **The player's docks own the boats.** A boat costs wood. Merchants may use them, for a fee.
- **Boats keep to the coast** in this era. Open sea comes with better ships (ADR 0020).
- Canals belong to a later era and are not part of this.

### 5. All water is one network

Sea, lakes and rivers are read as one, and one rule says where a boat can go. The map of the waterways
and the lanes both use it, so the map never promises what a boat cannot do.

### 6. A neighbour across the water

The first place to sail to is a village that the player does not control, on land that no road reaches.
It trades by the rules of any neighbour.

### 6a. Settlers cross the water

- **A town with a finished dock can found another on a shore that no road reaches,** up to 9 km off by water. It takes
  what any new village takes, and a boat (60 wood).
- **The way takes time.** The settlers build the boat for 6 days and are then at sea, at the pace of any boat. The place is
  theirs from the day they set to work. If there is no room for a village when they land, they come home.
- **They are cut off until they have a dock.** The boat they came in then sails between the two towns, so the first
  trade over the new way costs no more than the dock. A town left cut off for long goes its own way, by the rules of loyalty.
- **A road is preferred** where there can be one: only land that no road from the town reaches is settled by sea.

### 7. What it means for loyalty

- **Distance is counted by time over the whole network,** not by metres of road. A good way holds a
  town closer. A town with no way to it at all counts as far, not as near.
- **Only goods that a town was short of earn thanks.** Otherwise a trickle of anything, or the same grain
  sent to and fro, would buy loyalty for good.
- **When a town leaves,** it keeps its dock. Boats go to the player's nearest dock, and what was sent to
  the town as supply stops until the player says otherwise.

### 8. The player can decide where goods go, and does not have to

- **It all goes by itself until the player touches it.** Workplaces share what people do not put by, and keepers
  set up routes to towns that are short.
- **Every use of a good can be given a set amount a day:** each kind of workplace in a town, and each other town.
  Grain can so be bread, beer, meat or somebody else's. None at all is also an amount.
- **What is set by hand comes first,** before what people put by and before what goes by itself. A player can brew the
  last grain. The game says beforehand what a share would change, and warns when food would run out.
- **It is set for each town,** not for the realm, and one click hands it back.

### Not decided here: which town comes first

Which town gets its goods first on a full road, ways to avoid, detours and roads that the player lays are
still being discussed.

## Consequences

- **Easier:** roads and docks become worth building, and where a town lies matters.
- **Harder:** a new village can no longer be fed without limit. The start of a game has to be tried out
  again with many simulated openings before this is merged.
- **sim:** ways form loops, so the way between two towns has to be the quickest and no longer the only one.
  Ties are broken the same way every time ([ADR 0004](../sim/0004-deterministic-sim.md)). The viewer measures
  lanes and hands them over in whole metres, as it does for roads.
- **presentation:** has to show which ways are full and what waits, and boats that carry what is sent.

## Alternatives considered

- **A trade system for ships alone.** Smaller, but two sets of rules for the same goods, and ships would still
  have nothing over roads without a limit.
- **Supply by connection for towns too,** as in ADR 0022. Less to follow, but the demo has shown goods on
  the road and it works.
- **Boats that belong to merchants.** Nothing to manage, but also nothing to invest in, protect or lose.

## Open questions

1. What should decrees do about routes and shares that the player has set by hand?
2. Are the capacities right? Does a track that carries 30 a day starve new villages?
3. Does trade from a dock need workers, and does a trading post still have to be there too?
4. What do merchants pay for a boat?
5. How often do generated worlds have good land that no road reaches?
