# The endgame and winning

## Sources read

- Soren Johnson, [Old World Designer Notes #11: The End](https://www.designer-notes.com/?p=1748),
  Designer Notes, 14 October 2021.
- Kaj Sotala, [Fixing the 4X end-game boringness by simulating legibility](https://kajsotala.fi/2017/04/fixing-the-4x-end-game-boringness-by-simulating-legibility/),
  24 April 2017.
- Joe Robinson, [From Civilization to Stellaris, how strategy games struggle against player power](https://pcgamesn.com/civilization-vi/strategy-game-endgame-design),
  PCGamesN, updated 22 December 2021.
- Bart Stewart, [Five Suggestions for 4X Fun](https://gamedeveloper.com/design/five-suggestions-for-4x-fun),
  Game Developer, 15 May 2017.

## What they say

**The problem is the same everywhere.** Good early decisions snowball, the outcome
is settled long before the game ends, and the rest is "button-mashing mop-up"
(Stewart). Robinson calls it a "stale endgame state" where the leader is "counting
the days or turns to victory". Johnson calls the ending the hardest part of a 4X to
design.

**Victory conditions are a necessary evil** (Johnson). Without them a 4X becomes a
simulation. But specialised victory types force "predetermination": players pick a
path at the start and follow it. Old World uses:
- victory points on cities and wonders, ending the game when a threshold set at
  the start is passed. Johnson notes the threshold is easy to set because the
  number of sites is known, but points also reward squeezing in extra cities;
- personal "ambitions" as the main way to win;
- a "double victory" when one side's score doubles the next, to end decided games.

**Change what matters as the game goes on** (Sotala). Early advantages should give a
"leg up" but not guarantee victory; players should have to pivot. He suggests that
conquest-driven victory fits early eras better than modern ones, and points to
Colonization, where the largest colony doesn't automatically win. His concrete
mechanism (information about places revealed by technology) is offered as "one
idea", untested.

**Approaches other games use** (Robinson):
- Total War's Realm Divide, where other factions turn on the leader;
- Warhammer II's Vortex, a race where the strongest faction can still lose; its
  designer describes moving the endgame from size to "time pressure";
- Crusader Kings, with no hard victory conditions, cited as a model of losing well
  through its vassal arc.

**Stewart's suggestions** include standing orders for moving strategic resources
("Minimization of logistical cost is half of strategy"), making opponents'
strategies perceptible, and having the game "know when the game is over", offering
to end or play out the rest.

## What it means for us

- **Supports** holding places that matter as the way to win: it's close to Johnson's
  victory points on fixed sites, which are easy to count and visible. **Risk:** if
  new places that matter can be created by players, they'll be squeezed in. They
  should come from the world.
- **Supports** eras changing what matters (Sotala), and standing orders (Stewart).
- **Challenges** our fixed end as the only ending. Johnson's threshold and double
  victory, and Stewart's "know when the game is over", both end decided games early.
  ADR 0021 should consider an early end when one nation is clearly dominant, so the
  last era isn't a formality.
- **Crusader Kings' vassals** are the closest existing model to ADR 0021's vassals,
  and worth studying.
