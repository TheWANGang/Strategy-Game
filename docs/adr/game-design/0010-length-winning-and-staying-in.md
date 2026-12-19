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

A player whose nation is **completely removed** from the map doesn't leave the game.
They become a **barbarian**: a reasonably powerful fleet or army, without territory,
that roams the world and tries to **regain a foothold**. Barbarians can work
together, for example against a hegemon.

Because the world is finite and full by the later eras, this is the way back for a
beaten player: taking land from others, not finding empty land (see Alternatives
considered).

**Barbarians are never eliminated.**

- A barbarian **recovers passively** over time.
- If a barbarian force is destroyed completely, it **reappears** after a while.
- If an attack fails, the barbarian withdraws and recovers, which takes a few turns.
- A barbarian is balanced so it always has a fair chance of establishing itself again.

**Barbarians live by plunder.**

- A barbarian force carries its own supplies, which run down over time like any
  force away from home (pillar 5). Raiding refills them.
- **Plunder scales with wealth.** A rich port of a great empire is worth far more than
  a poor village, so the big targets are the tempting ones.
- **Raiding a place completely lets a barbarian settle there**, gaining a foothold.

**Footholds are easiest where control is weak.**

- Taking a foothold depends on how well a place is held. **Neglected provinces**
  (far from the capital, out of supply, restless) are very easy. **Strongholds** are
  much harder.
- But a barbarian always has a **fighting chance**, anywhere.
- Together with plunder scaling with wealth, this points barbarians at the weak
  points of large nations, and draws them together against a hegemon, without a
  special rule.

**Havens.**

- Barbarians can retreat to **havens**: remote islands, fjords, frozen coasts, the
  edge of the steppe. World generation (ADR 0008) must provide them.
- Reaching a haven safely gives a **large recovery bonus**. The journey is risky: a
  force caught on the way can be destroyed (and later reappears, as above).
- Havens can be taken by nations in later eras, as the world fills up.
- In later eras, barbarians might take a different form, such as **separatist
  regions or insurgencies** inside existing nations. To be considered.

**Strength is tied to the era.**

- Barbarian forces use the technology of the current era, perhaps a step behind the
  leaders.
- "A fair chance" is judged against the places a barbarian can realistically target,
  not against a hegemon's capital.

**Being a barbarian is a way back, not a better place to be.**

- A barbarian force is dangerous but can't build: no production, infrastructure or
  technology of its own.
- A nation can't choose to abandon its territory and become barbarian. It only
  happens when a nation is completely removed.
- **Nations can loot too**, especially in the early eras: plunder isn't only for
  barbarians.

**Diplomacy with barbarians.** Nations can deal with barbarians, not only fight them:
pay them **tribute** to stay away, **hire** them against a rival, or **grant them
land** in return for peace (a foothold by agreement). The details are for a later
record.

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
- **sim:** needs barbarians as a kind of player without territory, plunder, passive
  recovery and reappearing, settling by raiding, havens, looting by nations,
  overextension, and the leaderboard.
- **World generation (ADR 0008):** "every nation gets a moment" still applies, and
  worlds must include havens for barbarians.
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
2. **How do barbarians reappear** after being destroyed: after how long, where (a
   haven, the map's edge), and with what strength?
3. **What counts as raiding a place "completely"**, so that a barbarian can settle
   there?
4. **How risky is the journey to a haven**, and how large is the recovery bonus for
   reaching one?
5. **What do barbarians become in later eras**, once havens are taken: separatist
   regions, insurgencies, or something else?
6. **How does looting work for nations**, and how does it change across eras?
7. **The details of diplomacy with barbarians:** tribute, hiring, granting land.
8. **Do vassals still exist** as a state between independence and removal?
9. **Is hegemony a recognised status** in the game, and what does it bring, beyond
   the leaderboard and the attention of others?
10. **Can a late joiner start as a barbarian**, as an alternative to taking over a
    nation run by standing orders?
11. **What ends a session satisfyingly** without a winner: an era's end, a summary
    of what each nation achieved, the leaderboard?
