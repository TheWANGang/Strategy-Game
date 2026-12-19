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
- **Winning by elimination.** When the way to win is to wipe out rivals, the game ends
  with friends sitting out, and the end drags while the leader mops up.
- **Runaway leaders.** An early lead snowballs, and everyone else knows they've lost
  long before the game ends.
- **Elimination itself.** A player knocked out has nothing to do for the rest of
  the night.

Our goal is fun for everyone at the table for the whole session, not a precise
measure of who played best.

## Decision

### Goals

1. A full game can be played in one night (roughly 3 to 4 hours), and shorter games
   are just as complete.
2. Every player has meaningful things to do until the end.
3. Nobody wins by eliminating friends, and a game never needs anyone eliminated to end.
4. Players who are behind have real ways to fight back, without punishing players
   for doing well.

### 1. Eras are chapters

- A game covers a chosen **span of eras**: the full ancient-to-modern sweep, or any
  shorter stretch such as "age of sail to industrial", or a single era.
- Each era is a **chapter** with a target length, for example 6 to 10 turns. With
  simultaneous planning (pillar 7) and a turn timer, a five-era game fits a night.
- Every era starts with a **transition** in which the world changes (ADR 0009) and
  ends with **scoring** and a natural place to stop. A group can play two eras one
  night and continue another.
- Starting from any era works: the generator ([ADR 0008](0008-generated-geography.md))
  produces a world, and the game sets up nations appropriate to that era.

### 2. Winning is about renown earned in each era, not survival

- Each era, nations earn **renown**: a score for their place in history.
- Each era has a few **public objectives** drawn from that era and the generated
  world. Examples: open a trade route to the far continent; hold the great straits at
  the era's end; complete a canal; keep the capital supplied through winter. Most
  objectives reward moving, building and connecting, not destroying.
- Renown also comes from **ongoing achievements** that fit the pillars: goods
  delivered, trade carried, routes kept open.
- At the end of each era, nations are **ranked**, and renown is awarded by rank
  with limited gaps between places. Dominating one era is worth more than coming
  second, but not so much that the result of the game is settled.
- The player with the most renown at the end of the chosen span wins. Because
  scoring is per era, a game stopped after any era still has a winner.
- **Conquest earns little renown directly.** Taking a rival's places can help you
  reach objectives, but destroying a friend is never the scoring goal in itself.
  Trade, which benefits both sides, should often score better than war.

### 3. Comebacks come from the world, not from handicaps

Catch-up should feel like the world changing, not like the rules punishing the
leader:

- **Eras reshuffle what matters.** A leader built on ancient river valleys may find
  the age of sail favours a coastal rival, and industrial coal may lie in a trailing
  nation's mountains. World checks (ADR 0008) should make sure every nation has
  something valuable in at least one later era: **every nation gets a moment**.
- **Big networks are exposed.** Long supply lines cost more to keep and are harder to
  protect (pillar 5). A leader has more routes to defend than a small player has to
  raid.
- **Raiding is cheaper than defending.** Privateers, raiders and later submarines
  let a smaller nation hurt a leader's trade out of proportion to its size. This is
  historically true and fits the logistics focus.
- **Trailing nations catch up faster.** Technology spreads through contact (ADR 0009),
  so a nation behind its neighbours learns faster than the leader can invent.
- **The leader is visible.** Renown standings are public, so other players can see
  who to unite against, and coalitions can form.
- **Rank-based era scoring** limits how far ahead any one nation can get.

### 4. No player elimination

A nation can be beaten badly, and even lose its homeland, but its player never
leaves the game:

- **Renown is kept.** History remembers: renown earned in earlier eras is never
  lost, so a player crushed in one era can still win the game.
- **A beaten nation can take another role** that works without territory, built
  around the logistics systems:
  - a **merchant house**, carrying other nations' goods for a fee and taking trade
    objectives of its own;
  - **privateers or pirates**, raiding sea lanes, perhaps paid by other nations;
  - an **exiled government or rebel movement**, working to retake or destabilise its
    former lands.
- **A fresh start at the next era.** At each era transition, a player whose nation
  collapsed can found a new nation in a free or crumbling region, keeping their
  renown.

### 5. Players can join late and leave early

- A player can **join** a game in progress at an era transition, by founding a new
  nation or taking over one run by standing orders.
- A player who has to **leave** hands their nation to its standing orders (pillar 4):
  it keeps its supply routes running, defends, and makes no new plans. They can
  return and take over at any point.
- Turn timers keep a game moving if a player is slow. A missed turn counts as
  "keep running standing orders", so nobody waits.

## Consequences

- **Turn timers and standing orders are now essential**, not optional. A nation must
  be able to carry on safely under standing orders for whole eras.
- **sim:** needs renown, era objectives generated from the world, era transitions,
  nations that change role, and nations founded mid-game.
- **World generation (ADR 0008):** new requirements: objectives for each era derived
  from geography, the "every nation gets a moment" check, and places where a new
  nation can be founded at each era transition.
- **multiplayer:** players can join and leave mid-game, and the host must keep
  absent players' nations running. A player leaving is not the same as the host
  disconnecting ([ADR 0006](../multiplayer/0006-host-disconnect.md)), but games are
  now naturally saved at era ends, which helps both.
- **Balance:** renown values, rank gaps and conquest rewards will need tuning by
  playing. The numbers here are placeholders.
- **The alternative roles are a lot of design.** They could come after the core
  game, with the fresh-start option first, since it reuses the rules for nations.

## Alternatives considered

- **Last nation standing:** the classic ending, and exactly the elimination and
  mop-up problem we want to avoid.
- **Separate victory types** (by conquest, by economy, and so on): familiar, but
  usually becomes a race down one path, and still lets a runaway leader end the game.
- **One score counted at the end of the game:** simpler, but a bad early era can
  doom a player, and a game stopped early has no winner.
- **Explicit handicaps for the leader:** effective, but they feel like punishment
  for playing well. Better to build catch-up into the world.
- **Allowing elimination with spectating:** honest, but leaves friends watching for
  the rest of the night.

## Open questions

1. Target length per era, and per turn, and whether the group picks the pace.
2. Are renown standings fully public, partly hidden (for example ranks only), or
   revealed only at era ends?
3. Should each player also get a **secret objective** per era? It would add variety
   and fits the hidden-information theme, but makes standings harder to read.
4. How much should formal agreements (alliances, trade deals) count towards renown,
   and can renown be shared between allies?
5. Which alternative roles for beaten nations are worth building first?
6. Should groups be able to give less experienced players a starting advantage, set in
   the lobby, on top of the catch-up built into the world?
7. Is there an optional "hardcore" mode with elimination, or none at all?
