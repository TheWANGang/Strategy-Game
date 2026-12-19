# ADR 0010: Game length, winning, and staying in the game

Status: **Proposed**

Builds on [ADR 0007](0007-design-pillars.md) (pillars),
[ADR 0008](0008-generated-geography.md) (generated geography) and
[ADR 0009](0009-ancient-to-modern.md) (ancient to modern). Informed by the research
notes on [winning without elimination](../../research/winning-without-elimination.md)
and [comebacks, kingmaking and elimination](../../research/comebacks-kingmaking-elimination.md).

## Context

These problems are linked, and grand strategy games often handle them badly:

- **Length.** Games spanning history tend to take many sessions. A whole game should
  fit in a night if the group wants it to.
- **Partial play.** A game should be fun without playing it from start to finish: a
  shorter game, or a friend who joins late or leaves early.
- **Winning.** Victory conditions push games towards eliminating friends, a long
  mop-up once the outcome is clear, and kingmaking by players who can no longer win.
- **Elimination.** A player knocked out has nothing to do for the rest of the night.

In the real world, it's extremely hard to "win". Empires rise, overreach and fall;
would-be hegemons provoke coalitions against them. The game should reflect that.

## Decision

### 1. There is no win condition

- Nobody wins the game outright. Players play for what their nation achieves:
  survival, growth, security, influence, and the play between nations.
- There is a **leaderboard**, for fun only. It has no bearing on the game: nothing
  is awarded for leading it, and the game doesn't end when someone does.

With no winner to decide, there's no kingmaking in the usual sense, and no point at
which a losing player has nothing left to play for.

### 2. Large nations play for survival, and control is hard

- For a large, surviving nation, the satisfaction comes from survival, and from the
  deeper play available between its realm and the other nations: diplomacy, trade,
  rivalry, managing an empire.
- **Holding vast territory is hard.** Long supply lines (pillar 5), distant and
  restless provinces, and many routes to defend create weak points. Growth always
  creates openings for others to exploit.

### 3. Players can aim for hegemony, at their peril

- A nation can try to become a **hegemon**, dominating the world around it.
- The more dominant it becomes, the more it draws attacks from everyone else,
  barbarians included, who may join forces against it.

### 4. A nation that is completely removed becomes a barbarian

- A player whose nation is **completely removed** from the map doesn't leave the
  game. They become a **barbarian**: a reasonably powerful fleet or army, without
  territory, that roams the world.
- A barbarian tries to **regain a foothold**: attacking to take territory and
  build a nation again.
- If an attack fails, the barbarian **isn't destroyed**. It must withdraw and
  recover its strength, which takes a few turns.
- **A barbarian never loses** and is balanced so it always has a fair chance of
  establishing itself again.
- Barbarians can work together, for example against a hegemon.

Because the world is finite and full by the later eras, this is the way back for a
beaten player: taking land from others, not finding empty land (see Alternatives
considered).

### 5. Eras are chapters

- A game covers a chosen **span of eras**: the full ancient-to-modern sweep, or any
  shorter stretch, or a single era.
- Each era is a **chapter** with a target length, for example 6 to 10 turns. With
  simultaneous planning (pillar 7) and a turn timer, a five-era game fits a night.
- Every era starts with a **transition** in which the world changes (ADR 0009), and
  ends at a natural place to stop. A group can play two eras one night and continue
  another.

### 6. Players can join late and leave early

- A player can **join** a game in progress at an era transition by taking over a
  nation that is being run by standing orders.
- A player who has to **leave** hands their nation to its standing orders (pillar 4):
  it keeps its supply routes running, defends, and makes no new plans. They can
  return and take over at any point.
- Turn timers keep a game moving if a player is slow. A missed turn counts as "keep
  running standing orders", so nobody waits.

### 7. The world keeps things moving

Beyond the barbarians, catch-up comes from the world rather than handicaps:

- **Eras reshuffle what matters.** A new era can make a different strait, coalfield
  or oilfield decisive. World checks (ADR 0008) should make sure every nation has
  something valuable in at least one later era.
- **Raiding is cheaper than defending.** Smaller nations and barbarians can hurt a
  large nation's supply out of proportion to their size.
- **Trailing nations catch up faster.** Technology spreads through contact
  (ADR 0009).

## Consequences

- **The game must be satisfying without a goal handed to players.** The play between
  nations (diplomacy, trade, rivalry, managing an empire) carries more weight than in
  games with a victory condition, and needs to be rich enough to motivate. The
  hegemony threat matters too: someone looking like they might dominate gives
  everyone else something to respond to.
- **Barbarians are a major feature**, not an afterthought: their strength in each
  era, how they're supplied, how they regain a foothold, how they recover, and how
  they cooperate.
- **Balance has a new constraint.** Barbarians must always have a fair chance, but
  being a barbarian mustn't be more attractive than running a struggling nation.
- **Overextension rules are central.** The difficulty of holding large territory is
  what creates openings, so it needs careful design and tuning.
- **sim:** needs barbarians as a kind of player without territory, recovery after
  failed attacks, overextension, and the leaderboard.
- **World generation (ADR 0008):** "every nation gets a moment" still applies.
- **multiplayer:** players can join and leave mid-game, and the host must keep
  absent players' nations running.

## Alternatives considered

- **Total war, last power standing:** eliminates friends one at a time and ends in
  a long mop-up.
- **War with stated aims, vassals who can rebel, and the nation holding the most
  places that matter at a fixed end winning** (an earlier version of this record):
  direct, but it leaves vassals with nothing of their own to play for, making them
  kingmakers, and still frames the game around one winner.
- **A score for each era (renown):** indirect: a number standing in for what
  happened, rather than the map itself.
- **Hegemony as a rare outright win, with each nation otherwise judged against
  where it started:** realistic, but a graded result risks feeling indirect, like
  renown, and still makes outcomes the point.
- **Several nations per player across eras** (as in Britannia): avoids elimination,
  but changes the game from playing one nation to guiding several.
- **A fresh start for beaten players** (founding a new nation elsewhere): rejected
  because the world is finite. By the later eras it's filled, so there's nowhere
  realistic to start again. The same applies to late joiners founding new nations.
- **Explicit handicaps for the leader:** effective, but they feel like punishment
  for playing well.

## Open questions

1. **What does the leaderboard show?** It should be measured from the map (for
   example places held, goods moved, eras survived) so it stays direct.
2. **Is there an incentive to be removed?** If being a barbarian is strong and fair,
   a struggling nation might prefer it. What keeps running a nation more rewarding?
3. **Do barbarians pick on the weak?** Barbarians have nothing to lose. What steers
   them towards overextended large nations rather than small struggling ones, for
   example footholds being easier to gain where control is weak?
4. **How are barbarians supplied?** War runs on supply (pillar 5). Do barbarians
   live off raiding, have a fixed fleet, or something else?
5. **What does a barbarian do while recovering?** The few turns after a failed
   attack shouldn't leave a player idle.
6. **How does barbarian strength scale** across eras and with the size of nations?
7. **Do vassals still exist** as a state between independence and removal?
8. **Is hegemony a recognised status** in the game, and what does it bring, beyond
   the leaderboard and the attention of others?
9. **Can a late joiner start as a barbarian**, as an alternative to taking over a
   nation run by standing orders?
10. **What ends a session satisfyingly** without a winner: an era's end, a summary
    of what each nation achieved, the leaderboard?
