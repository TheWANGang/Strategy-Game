# Game design decisions

What the game *is*, as players experience it. These records are written for players,
not programmers, and shouldn't depend on how anything is implemented. Accepted
game-design records are the specification that the `sim` crate implements.

How a rule is implemented belongs in [sim](../sim/README.md), not here.

Once enough of these are accepted, they should be gathered into a single rulebook in
this folder, with the records kept as the history of why.

## Records

- [0007: Design pillars: power through logistics](0007-design-pillars.md)
- [0008: Generated, realistic geography](0008-generated-geography.md)
- [0009: From the ancient era to the modern](0009-ancient-to-modern.md)
- [0010: Game length, winning, and staying in the game](0010-length-winning-and-staying-in.md)
- [0011: Logistics: production, resources and supply](0011-logistics-model.md)
- [0014: Deforestation and forestry](0014-deforestation-and-forestry.md)

## Open questions

| Question | Also affects |
|----------|--------------|
| Eras: how many, how they advance, and how modern "modern" is (see [ADR 0009](0009-ancient-to-modern.md)) | sim, presentation |
| Cultures and names: invented, or drawn from real history? | presentation |
| How many players per game, and is there a solo or AI opponent? | multiplayer (see [ADR 0006](../multiplayer/0006-host-disconnect.md), question 4) |
| Are games played in one live session, or over days with players taking turns when they can? [ADR 0010](0010-length-winning-and-staying-in.md) proposes a full game can fit in a night, with natural stopping points at era ends. | multiplayer, net |
| Is unexplored geography hidden at the start? (See [ADR 0008](0008-generated-geography.md) for this and other generation questions.) | sim, multiplayer |
| Detailed rules for seeing and scouting (the principle is proposed in ADR 0007) | sim, multiplayer |
| Rules of war: how wars are fought, won and ended | sim, presentation |
| Barbarians: strength, supply, regaining a foothold, recovery (see [ADR 0010](0010-length-winning-and-staying-in.md)) | sim, multiplayer |
| Logistics details: resource limits, how cut-off forces weaken, foraging, stockpiles, rights of passage (see [ADR 0011](0011-logistics-model.md)) | sim |
| What the leaderboard shows | sim, presentation |
| Era and turn length | multiplayer |
| Diplomacy: formal agreements in the rules, or left to players? | sim, protocol |
| Setting and theme | presentation |
| Are land forces a full part of the game, or mostly naval? | sim |
| What happens when a player hasn't submitted orders for a turn? | netv2 |
| The core systems: which goods, ship types, combat, and so on | sim |
| How much luck is involved, and where | sim |
