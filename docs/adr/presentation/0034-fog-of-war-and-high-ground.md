# ADR 0034: Soft fog boundaries and exposed high ground

Status: **Proposed**

Builds on [ADR 0007](../game-design/0007-design-pillars.md) (you see what your
network can see), [ADR 0024](0024-rendering-generated-worlds.md) (occlusion and
fog of war), and [ADR 0029](0029-cdlod-floating-origin-renderer.md) (separate
presentation layers).

## Context

The current rendering proposals call for fog of war, but a hard opaque boundary can
make the unexplored world feel abruptly cut off. At the same time, relief should
matter: a mountain summit can look out over the low fog, while an observer on that
exposed summit should be easier for others to spot.

The renderer must not reveal hidden strategic information or decide gameplay
visibility on its own. The simulation remains authoritative about what each player
can see.

## Decision

### 1. Soften the fog frontier

- Draw currently visible terrain normally.
- At the edge of unexplored territory, use a smooth, translucent fog transition
  rather than a hard mask. Fog becomes more opaque farther into the unknown, so the
  frontier gives a subdued hint of where exploration might lead without exposing the
  whole map.
- Limit that hint to broad terrain silhouettes and elevation. Do not reveal hidden
  units, settlements, ownership, routes, resources, or other strategic details.
- Previously observed terrain and currently visible terrain remain distinct states;
  this visual fade does not itself mark a place as explored or change what the player
  knows.

### 2. Let nearby mountain tips rise above low fog

- Use a low, terrain-following fog treatment so nearby high summits can emerge above
  the fog as subdued silhouettes while low ground stays obscured.
- Keep this effect range-limited and softened by the fog transition. Distant peaks
  must not show through the horizon or provide a map-wide preview.
- The silhouette is a terrain hint only. The renderer must still hide strategic
  details that the player has not been told about.

### 3. Pair high-ground vision with exposure

- High ground may provide a bounded increase in sight range, subject to terrain,
  weather, and a hard maximum. It does not grant unlimited vision.
- An observer on an exposed summit may also be spotted from farther away. Gaining
  visibility therefore carries a risk of revealing the observer's presence.
- The simulation determines both sight and detection. The renderer receives the
  resulting per-player visibility and draws it; it does not calculate line of sight,
  discover units, or infer hidden state from mountain silhouettes.
- Exact ranges, detection rules, and whether this applies to scouts, settlements,
  or both remain game-design decisions.

## Consequences

- A gradual fog edge should make exploration feel less like moving against a wall,
  while giving a restrained visual lead toward nearby terrain.
- Mountain relief becomes a readable source of opportunity and risk: high ground
  sees farther, but exposed observers can be found more easily.
- The renderer needs a smooth fog opacity field and a way to distinguish terrain
  silhouettes from player-visible strategic layers.
- The simulation and player view must remain in agreement. Rendering hints must
  never be mistaken for discovered terrain or used to expose hidden entities.
- The game-design rules for sight and scouting remain open; see [ADR 0007](../game-design/0007-design-pillars.md).

## Alternatives considered

- **A hard opaque boundary at the fog edge:** clear and inexpensive, but visually
  abrupt and gives no sense of the terrain ahead.
- **Reveal nothing beyond the current vision boundary:** strongest secrecy, but
  leaves the unexplored edge visually empty and abrupt.
- **Let high ground reveal the whole map:** rejected; it removes uncertainty and
  makes elevated positions unbalanced.
- **Render mountain sight and detection rules in the client:** rejected; visibility
  is gameplay state and must come from the authoritative simulation.

## Open questions

1. How wide should the fog transition be, and should its falloff be measured in
   world distance, screen space, or both?
2. Which broad terrain cues may appear in the frontier hint without counting as
   discovered information?
3. What sight-range bonus and spotting penalty should high ground provide, and what
   is the maximum range?
4. How should weather and time of day affect mountain sight and the fog silhouette?
5. Which observers benefit from or are exposed by high ground: scouts, settlements,
   fleets, or some combination?
