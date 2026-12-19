# ADR 0010: Game length, winning, and staying in the game

Status: **Proposed**

Builds on [ADR 0007](0007-design-pillars.md) (pillars),
[ADR 0008](0008-generated-geography.md) (generated geography) and
[ADR 0009](0009-ancient-to-modern.md) (ancient to modern).

## Context

These problems are linked, and grand strategy games often handle them badly:

- **Length.** Games spanning history tend to take many sessions. A whole game should
  fit in a night if the group wants it to.
- **Partial play.** A game should be fun without playing it from start to finish: a
  shorter game, or a friend who joins late or leaves early.
- **Winning by elimination.** When the way to win is to wipe out rivals, the game
  ends with friends sitting out, and the end drags while the leader mops up.
- **Runaway leaders.** An early lead snowballs, and everyone else knows they've lost
  long before the game ends.

We want winning to be **direct**: decided by war and visible on the map, not by a
separate score standing in for what happened. And we want it to be fun for
everyone at the table for the whole session.

## Decision

### Goals

1. A full game can be played in one night (roughly 3 to 4 hours), and shorter games
   are just as complete.
2. The game is won through war.
3. Nobody is eliminated. Losing a war costs a nation dearly, but its player stays in
   the game with a way back.
4. Players who are behind have real ways to fight back, built into the world rather
   than added as handicaps.

### 1. Eras are chapters

- A game covers a chosen **span of eras**: the full ancient-to-modern sweep, or any
  shorter stretch such as "age of sail to industrial", or a single era.
- Each era is a **chapter** with a target length, for example 6 to 10 turns. With
  simultaneous planning (pillar 7) and a turn timer, a five-era game fits a night.
- Every era starts with a **transition** in which the world changes (ADR 0009), and
  ends at a natural place to stop. A group can play two eras one night and continue
  another.
- Starting from any era works: the generator ([ADR 0008](0008-generated-geography.md))
  produces a world, and the game sets up nations appropriate to that era.

### 2. Wars are fought for stated aims

- Declaring war means stating its **aims**: specific places (a province, a port, a
  strait, a coal field), or making the rival a **vassal**. Aims are visible to
  everyone.
- Wars are won through logistics (pillars 1, 3 and 5). A side loses when it **can no
  longer sustain the war**: its fronts run out of supply, its fleets are sunk, its
  ports are blockaded, its strength runs down. How exactly that's measured is for a
  later rules record, but it must come from what's happening on the map.
- The losing side gives up the stated aims and carries on. Wars can also end
  earlier by agreement on any terms both sides accept.
- A nation can't be annexed outright. It keeps its **core**, its homeland, even when
  it loses everything else.

### 3. Beaten nations become vassals, and vassals can rebel

- A nation that loses a war fought for vassalage becomes a **vassal** of the winner.
  It keeps playing: it runs its own nation, pays tribute in goods to its overlord, and
  must join its overlord's wars.
- A vassal can **rebel**. Rebellion is a war for independence, and it stands the
  best chance when the overlord is stretched: fighting elsewhere, cut off by sea, or
  short of supply. Other nations can back a rebellion.
- Vassalage is never the end of a player's game. It's a tense position with a way
  out.

### 4. The dominant power at the end wins

- Some places in the world **matter**: capitals, great ports, straits, and the
  resources that drive each era (ADR 0009). The world shows clearly which these are.
- When the game ends, the nation that **holds the most of what matters wins**,
  counting places held by its vassals. Holding a place means controlling it and
  keeping it supplied.
- The game ends at the end of the chosen span, or earlier at the end of any era if
  the group decides to stop. Either way, the result is visible on the map:
  whoever controls the world wins.
- Because the end is fixed, there is no long mop-up. The final era is a scramble for
  what matters, and a vassal that has just rebelled can still finish on top.

### 5. Comebacks come from the world, not from handicaps

Catch-up should feel like the world changing, not like the rules punishing the
leader:

- **Big empires are fragile.** Every conquest lengthens supply lines (pillar 5), adds
  routes to defend, and adds vassals waiting for a chance to rebel.
- **Everyone can see who's winning.** What matters, and who holds it, is visible on
  the map, so other nations know who to unite against, and coalitions can form.
- **Raiding is cheaper than defending.** Privateers, raiders and later submarines
  let a smaller nation hurt a leader's supply out of proportion to its size.
- **Eras reshuffle what matters.** A new era can make a different strait, coalfield
  or oilfield decisive. World checks (ADR 0008) should make sure every nation has
  something valuable in at least one later era: **every nation gets a moment**.
- **Trailing nations catch up faster.** Technology spreads through contact
  (ADR 0009), so a nation behind its neighbours learns faster than the leader can
  invent.

### 6. Players can join late and leave early

- A player can **join** a game in progress at an era transition by taking over a
  nation that is being run by standing orders. The world is finite and fills up,
  so there is no free land to found a new nation on (see Alternatives considered).
- A player who has to **leave** hands their nation to its standing orders (pillar 4):
  it keeps its supply routes running, defends, and makes no new plans. They can
  return and take over at any point.
- Turn timers keep a game moving if a player is slow. A missed turn counts as "keep
  running standing orders", so nobody waits.

## Consequences

- **War is the centre of the rules.** The rules records still to come (war aims,
  supply, how a side breaks, peace, vassals, rebellion) are the core of the game, and
  should come first.
- **"What matters" must be clear and well chosen.** It decides the winner, so it
  needs to be readable at a glance, and spread so that no nation starts holding most
  of it. That's a new requirement for world generation (ADR 0008), alongside "every
  nation gets a moment".
- **Turn timers and standing orders are essential.** A nation must be able to carry
  on safely under standing orders, including as a vassal fighting its overlord's war.
- **sim:** needs war aims, a measure of whether a side can sustain a war, peace
  terms, vassals and tribute, rebellion, and nations changing hands between players.
- **multiplayer:** players can join and leave mid-game, and the host must keep absent
  players' nations running. Games are naturally saved at era ends, which also helps
  with host loss ([ADR 0006](../multiplayer/0006-host-disconnect.md)).
- **Balance** will need tuning by playing: how hard it is to break a nation, how
  costly vassals are to hold, how easily they rebel.

## Alternatives considered

- **Total war, last power standing:** the most direct, but it eliminates friends one
  at a time and ends in a long mop-up.
- **A score for each era (renown):** spreads the contest across the game, but it's
  indirect: a number standing in for what happened, rather than the map itself.
- **Great undertakings** (first to complete a canal, a trade link, and so on):
  direct and logistics-driven, but makes war secondary.
- **Measured economic strength:** the purest form of "power is what you can move",
  but it rewards whoever is already biggest, and isn't war.
- **A fresh start for beaten players** (founding a new nation elsewhere, as in some
  board games): rejected because the world is finite. By the later eras it's
  filled, so there's nowhere realistic to start again. The same applies to late
  joiners founding new nations.
- **Explicit handicaps for the leader:** effective, but they feel like punishment
  for playing well.

## Open questions

1. Target length per era and per turn, and whether the group picks the pace.
2. How is "can no longer sustain the war" measured, so players can see a side
   weakening before it breaks?
3. Which places matter in each era, and how are they shown?
4. Can allies share a win, or is there always one winner?
5. How much tribute does a vassal pay, and what must it do in its overlord's wars?
6. Can a vassal have vassals? Can a nation be a vassal of more than one overlord at
   once?
7. Should groups be able to give less experienced players a starting advantage, set
   in the lobby, on top of the catch-up built into the world?
