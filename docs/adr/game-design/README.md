# Game design decisions

What the game *is*, as players experience it. These records are written for players,
not programmers, and shouldn't depend on how anything is implemented. Accepted
game-design records are the specification that the `sim` crate implements.

How a rule is implemented belongs in [sim](../sim/README.md), not here.

Once enough of these are accepted, they should be gathered into a single rulebook in
this folder, with the records kept as the history of why.

## Records

None yet.

## Open questions

| Question | Also affects |
|----------|--------------|
| Setting and theme | presentation |
| How many players per game, and is there a solo or AI opponent? | multiplayer (see [ADR 0006](../multiplayer/0006-host-disconnect.md), question 4) |
| Are games played in one live session, or over days with players taking turns when they can? | multiplayer, net |
| Do players move in turn order, or all submit orders at once and resolve them together? | sim, protocol, multiplayer |
| The map: grid, hexes, regions, or something else? Fixed or generated? | sim, presentation |
| What is hidden from whom (fog of war, hidden hands, secret orders)? | sim, multiplayer |
| How a player wins, and how long a game should take | sim |
| The core systems: units, economy, combat, and so on | sim |
| How much luck is involved, and where | sim |
