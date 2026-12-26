# ADR 0027: Tiers of play and timescales

Status: **Proposed**

Builds on [ADR 0026](0026-scale-time-and-units.md) (scale: distance, time and units).
Resolves its tension with [ADR 0007](0007-design-pillars.md),
[ADR 0020](0020-ancient-to-modern.md) and [ADR 0021](0021-length-winning-and-staying-in.md)
as described below.

## Context

ADR 0026 set a fine scale: 100 m cells, turns of days, units of workers. The earlier
records describe nations, fleets and sea lanes, from the ancient era to the modern.
Both are wanted. The game starts small and grows, and the player's view and control
grow with it.

Different things in the game happen at very different speeds. A walk takes an hour,
and new technologies once took thousands of years. A game can't keep all of these at
true speed and still fit an evening, so each has to be sped up by its own amount.

## Decision

### 1. The game zooms out through tiers of play

- You start as a **small band** of ancient people. You roam and command them
  directly.
- **In-world developments unlock new tiers of play.** For example, fixed settlements
  let you allocate a settlement's people to land and tasks instead of moving every
  group yourself.
- A first sketch of the tiers, to be refined:

  | Tier | Unlocked by | You command |
  |------|-------------|-------------|
  | Band | the start | a roaming group, directly |
  | Settlement | fixed settlement | where a settlement's people work; expeditions |
  | Region | administration | several settlements and the routes between them |
  | Nation | the state, shipbuilding | ADR 0007's network: places, routes, sea lanes, fleets |

- **The detail is always there.** The world is always simulated in full detail.
  Higher tiers change what you command, not what is simulated. Lower tiers are run by
  automation (standing orders, then priorities, then governors), and you can always
  drop down and take direct command.
- At each tier you directly command only a handful of things, however large your
  people have grown.
- ADR 0007's map of places and routes becomes the **nation tier's view** of the
  detailed world, not the base map.

### 2. Progress is continuous

There are no discrete eras. Technologies and institutions are gained one at a time,
and a new tier arrives when its enabling development does. Each stage of history
should get a good share of the game.

### 3. Every process has its own timescale

How much each kind of process is sped up is part of the design. These timescales are
a model for reasoning about scale. In the sim they may also become tuning settings
grouped by timescale.

| Timescale | Speed-up (guide) |
|-----------|------------------|
| Movement and daily work | true speed: distances stay meaningful |
| Construction and production | a few to tens of times |
| Seasons and growth | about 7 times (a 12-day season) |
| Population | about 50 times or more (a generation in a few seasons) |
| Technology and progress | thousands of times |

- Designs are checked as **ratios between timescales**, for example "a long
  journey takes part of a season", or "a new development every 6 to 9 minutes of
  play".
- **No calendar year is shown.** Because progress is sped up thousands of times more
  than walking, a date would expose the difference. Seasons and the world's progress
  are shown instead.

### 4. Turns get longer as the game zooms out

A turn is still a whole number of days, but higher tiers cover more days per turn. A
guide for standard speed:

| Tier | Days per turn | Play time |
|------|---------------|-----------|
| Band | 1 | about 45 min |
| Settlement | 2 | about 1.5 h |
| Region | 4 | about 1.75 h |
| Nation | 6 to 12 | about 2 h |

A game speed scales all of these.

### 5. A medium game lasts about 6 hours

A full game, from the first band to the modern era, on a medium world at standard
speed, should take **about 6 hours**: one long session or two evenings. This fixes
how much each timescale is sped up. The table above assumes turns take 30 to 75
seconds of real time; playtests must check this.

## Consequences

- **sim:** automation of lower tiers (standing orders, priorities, governors) is part
  of the core, not an extra. Rates are grouped by timescale. Turn length depends on
  tier and speed.
- **presentation:** each tier needs its own view and controls over the same world.
  No dates are shown.
- **worldgen:** later tiers need more room than a band. A medium world of about 100
  km may be tight for nations; coasts and islands help.
- ADR 0020 (ancient to modern) still holds as a span of history, now passed through
  continuously. ADR 0021's eras as chapters, with natural stopping points, no
  longer holds as written: a 6-hour game needs another way to stop and resume.

## Alternatives considered

- **Separate games at separate scales.** Loses the growth from band to nation, which
  is the point.
- **Simplifying the world at higher tiers.** Cheaper to simulate, but breaks dropping
  down into the detail, and the world would behave differently depending on who looks
  at it.
- **Discrete eras with time jumps.** Simple, but each stage would get too little play,
  and changes would happen off-screen.

## Open questions

1. In multiplayer, players reach tiers at different times. Whose tier sets the shared
   turn length? (Deferred: two players start with a band each and share one clock, see [ADR 0046](0046-slow-real-time.md).)
2. Can an event end a long turn early so players can react?
3. Speeds slower than one day per turn.
4. World size for a medium game.
5. How to stop and resume a 6-hour game.
6. The tiers' exact unlocks and controls.
