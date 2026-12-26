# ADR 0046: Slow real time instead of turns

Status: **Proposed**

Drafted by Claude for Ben, 2026-12-26, for the team to review. Sections 1 to 4 are built for one player in the
village demo. Section 5 is partly built, for two players.

Builds on [ADR 0041](0041-town-building.md) (real time, with pause). It would replace pillar 7 of
[ADR 0007](0007-design-pillars.md) (everyone plans at once, then the turn resolves), and turns as the unit of
play in [ADR 0026](0026-scale-time-and-units.md), section 5. The rules already go day by day, so they stay as they are.

## Context

The game is meant for a relaxed evening with friends. The demo has had both: real time first, then turns of a season
with real time as a choice.

**What turns do well:** nobody is hurried, there is a natural moment to stop, and a report sums up what happened.

**What they cost here:** the world stands still while you look at it and rushes by when you do not. Boats, carts and people
move in bursts. Whatever takes days has to be fitted to the length of a turn. With several players everybody waits for the slowest.

**What people fear about real time:** that quick players win, and that nobody can leave the table.

## Decision

### 1. Days go by slowly, on their own

- A day takes 10 seconds, a season 2 minutes, a year 8. A game of about 900 days takes two and a half hours, as 75 turns did.
- Time can be paused, and orders given meanwhile. Alone, a player can also let it go 3 or 10 times as fast.

### 2. Nothing rewards being quick

- What is ordered takes days, and most of it goes on by itself: keepers, mayors, standing routes and decrees.
- Whatever has to be answered leaves days to do so. New rules should follow this: **no choice should have to be made within a minute.**

### 3. The seasons take over what turns did well

- Each season leaves a report on what changed and what needs the player. It does not open by itself and stops nothing.
- When something new goes wrong, or gets so bad that people will leave, time slows down to its usual pace.

### 4. A player can step away

- Two minutes without a touch count as being away. The world goes on while all is well.
- Alone, the world stops as soon as something goes wrong, and waits.
- Whoever comes back gets a report on what they missed.

### 5. With several players there is one clock (partly built)

- **All share the same day.** It goes at the usual pace, and faster only while everybody wants it to.
- **Anybody can pause,** for so long in a game, so that nobody can hold up the others for ever.
- **The world does not stop for one who is away.** Their towns go on by their standing orders and keepers, and a steward sees
  to what cannot wait: food, warmth and pay. The others are told who is away.
- **Orders count from the next day,** in the same order for everybody. So it does not matter who clicked first or has the quicker line.

**What is built, for up to 8 players.** All are in one world from the start, each with a band of settlers that founds its own village.
Each computer works out its own player's towns and tells the others every evening how they are, and what goods have arrived. This differs from the above:

- Time goes as fast as the slowest of them wants. Anybody can pause, without a limit.
- Nobody waits for a slow computer or a covered window: whoever is behind catches up at once.
- There is no steward, and nobody is told that a player has stepped away from the screen.
- Orders count at once, as each player gives them only to their own towns.

It does not check that the other players keep to the rules. Their towns are closed to view, but only on screen: each game is sent the figures. Issue #152 plans one shared world in which all orders
are sent and checked. That would replace how the two games talk to each other, and keep the clock and how one joins.

### 6. Turns stay as a choice

They remain under Settings, for one player, until the group has tried both with several.

## Consequences

- **sim:** nothing changes. It steps by days and does not know how fast they go by.
- **Presentation:** real time is the rule. Whoever had chosen other turns than those of a season keeps them.
- **Multiplayer:** the protocols for turns ([netv2](../netv2/README.md)) would collect orders for each day in place of each turn.
  At 10 seconds a day there is time for that. Hidden information needs the same care as before.
- Planning at the same time, without seeing each other's orders, is lost as a rule. Interception at sea will need its own.

## Alternatives considered

- **Turns with a timer.** Keeps the bursts, and adds a hurry.
- **Real time that always pauses when somebody is away.** Right for one player. With several, one phone call stops the evening.
- **Each player with days of their own.** Then trade and borders between them make no sense.

## Open questions

1. How long may one player pause for the others?
2. What exactly does a steward do, and may an away player's towns be attacked or lured away?
3. Do journeys and battles need a slower clock than towns?
4. Is 10 seconds a day right with four players and ten towns each?
