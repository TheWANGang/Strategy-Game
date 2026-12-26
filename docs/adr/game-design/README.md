# Game design decisions

What the game *is*, as players experience it. These records are written for players,
not programmers, and shouldn't depend on how anything is implemented. Accepted
game-design records are the specification that the `sim` crate implements.

How a rule is implemented belongs in [sim](../sim/README.md), not here.

Once enough of these are accepted, they should be gathered into a single rulebook in
this folder, with the records kept as the history of why.

## Records

- [0007: Design pillars: power through logistics](0007-design-pillars.md)
- [0019: Generated, realistic geography](0019-generated-geography.md)
- [0020: From the ancient era to the modern](0020-ancient-to-modern.md)
- [0021: Game length, winning, and staying in the game](0021-length-winning-and-staying-in.md)
- [0022: Logistics: production, resources and supply](0022-logistics-model.md)
- [0025: Deforestation and forestry](0025-deforestation-and-forestry.md)
- [0026: Scale: distance, time and units](0026-scale-time-and-units.md)
- [0027: Tiers of play and timescales](0027-tiers-of-play-and-timescales.md)
- [0032: The core gameplay loop: supply, demand and progress](0032-core-gameplay-loop.md)
- [0033: Civic life, leisure, and belief](0033-civic-life-leisure-and-belief.md)
- [0041: Town building: needs, classes, jobs and buildings](0041-town-building.md)
- [0043: The guild hall and its keeper](0043-the-hall-and-its-keeper.md)
- [0044: Wading a river costs food](0044-wading-rivers-costs-food.md)
- [0045: Trade routes by land and water](0045-trade-routes-by-land-and-water.md)
- [0046: Slow real time instead of turns](0046-slow-real-time.md)
- [0036: Parcels are stored as a tree, by difference](../sim/0036-parcel-tree.md) (in sim)

## Open questions

| Question | Also affects |
|----------|--------------|
| Eras: how many, how they advance, and how modern "modern" is (see [ADR 0020](0020-ancient-to-modern.md)) | sim, presentation |
| Cultures and names: invented, or drawn from real history? | presentation |
| How many players per game, and is there a solo or AI opponent? | multiplayer (see [ADR 0006](../multiplayer/0006-host-disconnect.md), question 4) |
| Are games played in one live session, or over days with players taking turns when they can? [ADR 0021](0021-length-winning-and-staying-in.md) proposes a full game can fit in a night, with natural stopping points at era ends. | multiplayer, net |
| Is unexplored geography hidden at the start? (See [ADR 0019](0019-generated-geography.md) for this and other generation questions.) | sim, multiplayer |
| Detailed rules for seeing and scouting (the principle is proposed in ADR 0007; presentation treatment is proposed in [ADR 0034](../presentation/0034-fog-of-war-and-high-ground.md)) | sim, multiplayer, presentation |
| Rules of war: how wars are fought, won and ended | sim, presentation |
| Barbarians: strength, supply, regaining a foothold, recovery (see [ADR 0021](0021-length-winning-and-staying-in.md)) | sim, multiplayer |
| Logistics details: resource limits, how cut-off forces weaken, foraging, stockpiles, rights of passage (see [ADR 0022](0022-logistics-model.md)) | sim |
| What the leaderboard shows | sim, presentation |
| Era and turn length ([ADR 0026](0026-scale-time-and-units.md) proposes turns of a few days, set by game speed, which conflicts with ADR 0021's era lengths) | multiplayer |
| Diplomacy: formal agreements in the rules, or left to players? | sim, protocol |
| Setting and theme | presentation |
| Are land forces a full part of the game, or mostly naval? | sim |
| What happens when a player hasn't submitted orders for a turn? | netv2 |
| The core systems: which goods, ship types, combat, and so on | sim |
| How much luck is involved, and where | sim |
