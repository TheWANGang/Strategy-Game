# Comebacks, kingmaking and elimination

## Sources read

- David Sirlin, [Slippery Slope and Perpetual Comeback](https://sirlin.net/articles/slippery-slope-and-perpetual-comeback),
  11 August 2014.
- Exeunt Press, [Solving the three-player problem](https://www.skeletoncodemachine.com/p/three-player-problem),
  Skeleton Code Machine, 14 May 2024. Based on Lewis Pulsipher's chapter in
  *Tabletop: Analog Game Design* (2011).
- Exeunt Press, [Is kingmaking a problem to be solved?](https://www.skeletoncodemachine.com/p/kingmaking),
  Skeleton Code Machine, 15 May 2024. Summarises Cole Wehrle's GDC talk "King Me".
- Teale Fristoe, [Game Elements: Elimination](https://leagueofgamemakers.com/game-elements-elimination),
  League of Gamemakers, 29 June 2016.

Not read: The Thoughtful Gamer, "Losing Propositions" (the page returned no content).

## What they say

**Slippery slope and perpetual comeback** (Sirlin). In a slippery slope, falling
behind makes you fall further behind, so the winner is decided early. Perpetual
comeback is the opposite: being behind gives an advantage. Sirlin accepts "limited
slippery slope": "there is a cap on how far you can slip and the effect is
temporary." Comeback forces can also be too strong and distort play. The article
is about two-player games and doesn't cover multiplayer politics.

**The three-player problem** (Pulsipher, via Skeleton Code Machine). In conflict
games, "the two players who are behind will generally team up and attack the player
in the lead." Consequences: the game can go on forever, the player who avoided
fighting wins, and kingmaking. Listed remedies include hidden victory information,
low interaction, forecasted victories that others can try to prevent, points for
second place, a fixed end, and making it hard to target one player. A constantly
shifting leader can itself be a design goal.

**Kingmaking** is a player who can't win choosing who does. A poll cited in the
series ranked it the most disliked multiplayer problem, ahead of leader-bashing.
Wehrle defends it as a storytelling tool, saying of Root that "it doesn't have a
kingmaking problem, it is the kingmaking problem". The series' conclusion: it can
work, but only if everyone at the table accepts it; otherwise it feels like "a cruel
joke".

**Player elimination** (Fristoe) has fallen out of favour: players sit idle, game
length becomes erratic, and attacking friends becomes forced cruelty. "I'd generally
recommend staying away from it." But losing units and territory "still feels bad",
and Small World's fresh start for weakened players is praised as keeping conflict
without elimination.

## What it means for us

- **Kingmaking is the main new risk in ADR 0010.** A vassal, or a beaten nation with
  no route to winning, can still decide who wins by choosing whom to help or rebel
  against. Among friends this can get personal. Options to consider:
  - give every nation, including vassals, a real path to winning, so they play to win
    rather than to decide;
  - partly hide who's winning (the three-player problem's first remedy);
  - accept kingmaking openly as part of the game, Root-style, if the group agrees.
- **"Everyone can see who's winning" is not simply good.** It invites coalitions,
  which we wanted, but also stalemates and rewards players who stay out of fights.
  Our fixed end limits the "forever" problem. Whether the leader is fully visible
  should be a deliberate decision.
- **Losses should be capped and temporary** (Sirlin), so supply collapse doesn't
  compound into a hopeless position. Rebellion and raiding are perpetual-comeback
  forces, and must not be so strong that leading feels pointless.
- **Vassalage might still feel like elimination.** Small World's fresh start doesn't
  fit us: our world is finite and full by the later eras, so there's nowhere to
  start again (recorded in ADR 0010). The way back has to come from within the
  existing world, such as rebellion.
