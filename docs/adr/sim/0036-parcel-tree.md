# ADR 0036: Parcels are stored as a tree, by difference

Status: **Proposed**. Not being built yet; this records the design.

Builds on [ADR 0026](../game-design/0026-scale-time-and-units.md) (parcels),
[ADR 0027](../game-design/0027-tiers-of-play-and-timescales.md) (tiers of play),
[ADR 0031](0031-entity-component-state.md) (game state) and
[ADR 0028](../presentation/0028-world-representation-and-rendering.md) (one picture for every
zoom).

## Context

The viewer's settlements are a fixed plan of parcels, with three small values held for each:
purpose, level (how far it is built up) and condition (how well it is kept). That suits a
village of some forty plots. A city would need thousands, most of them saying the same thing.

What a player decides about also changes scale through the game: single homes early on, then
streets and quarters, then whole districts.

ADR 0027 rejects "simplifying the world at higher tiers". We read that as a promise to the
player: **you can always go down to a lower level, find it there, and act on it.** It does not
mean that every plot must be stored and worked out while nobody is concerned with it.

Drawing has a second problem. A building can be reached by several addresses: its own entry,
its block's entry, a list made on the CPU, or a pixel asking what stands on it. Going from
one to another must not show ("nothing pops", `docs/art/README.md`).

## Decision

### 1. One tree over a fixed plan

- The levels are town, district, block (or street row), plot. The plan, with every plot's
  place and seed, is made once and never changes with the state.
- **A plot's identity is its place in the plan.** It is never its position in a list, nor the
  entry its values come from.

### 2. Only differences are stored

- Any node may hold values. A plot without its own takes them from the nearest node above
  that has some, adjusted by a rule using only the plot's rank and seed. (`Settlement::grow`
  already does this for a whole town: one density gives every plot its level.)
- "This district: housing, level 60, condition 90" is one entry for 200 plots. If a corner
  burns, only that corner gains entries.

### 3. Splitting and merging

- **Split:** a node below gets an entry holding the values it already had. Nothing changes.
- **Exact merge:** an entry equal to what the node above would give is dropped. Nothing
  changes, so this can be done at any time.
- **Loose merge:** entries within a set tolerance of what the node above would give are
  dropped, and their plots take its values. An entry outside the tolerance stays, so one ruin
  in a sound street is still that ruin.
- **Some things never merge:** buildings that matter by themselves (hall, market, pub), what
  a player placed or gave orders to, and what is in the middle of an event.
- Counted things (people, goods) move to the node above exactly. They are never averaged.

### 4. The camera never changes the tree

- Merging and splitting are rules of the game, in whole numbers and in a fixed order, so
  every machine gets the same tree (ADR 0004).
- Going down to act on a lower level is a command, like taking a settlement in hand
  (ADR 0031). Only looking at it changes nothing: the plots' values can always be worked out.
- Zoom decides only how a plot is drawn.

### 5. What drawing must keep to

These rules let the address change without the picture changing.

1. **Shaders never see the address.** They get a plot's identity, place and final values.
   Whether those came from the plot or its district is settled before.
2. **Everything random comes from identity.** Draw order counts too: where ground marks
   overlap the last one wins, so marks keep the order of the plan.
3. **Values are drawn as amounts, and glide.** Each piece appears, grows and decays over its
   own range of level and condition, in its own turn. The drawn values move towards the
   game's at a limited speed, so a loose merge or a long turn shows as building work. The
   glide is only in the picture. A change of purpose takes the old pieces down before the new
   ones go up.
4. **Between two ways of drawing, each plot has exactly one owner.** Both forms ask the same
   question, `random(plot) < share(art pixel size)`, and one draws if yes, the other if no.
   Plots change over one at a time while they are only a few pixels wide. It depends on zoom
   alone, never on time or direction, so it runs the same both ways. Shadows and ground marks
   ask it too. The forest does this already (`tree_share_at`, `cell_shows_tree`).
5. **The far form is worked out from the same plots.** Roof colour, height and share of
   ground come from the same identity and values, not from a separate picture of a town.
6. **Every address works both ways.** Lists go from plot to place. A form drawn by the ground
   needs the reverse, from pixel to plot. Trees get it from their even grid. Plots are
   irregular, so each settlement gets a small **plan map** naming the plot at each spot. The
   plan is fixed, so the map is made once, and a change of state only touches a table with one
   row per plot.
7. **One rule places the pieces.** If both the CPU and the GPU can fill a block, they run the
   same whole-number rule and write the same record. Two similar versions would disagree by a
   rounding and show it.
8. **Limits lower the share, they don't cut the list.** Running out of room must make more
   plots use the far form, never drop whatever came last.

## Consequences

- **sim:** needs the tree, the rule for a plot's values, and the merge rules with their
  tolerance. The work grows with the number of differences, not of buildings.
- **Forgetting is real, but bounded.** A loose merge loses differences smaller than the
  tolerance. Going back down shows a believable street, which may differ slightly from the one
  left behind.
- **presentation:** gains the plan map, gliding values and a far form for buildings. A city no
  longer depends on how many buildings fit in one list.
- **Checks:** splitting and exactly merging a town must give an identical list of drawn
  pieces. At every zoom, each plot must have one owner. A slow zoom is compared frame by frame.

### In the viewer today

Rules 3 and 8 needed no tree and are built (2026-12-22): `Settlement::ease` glides what is drawn,
every ground mark has an amount as every building has a stage, bridges and streets are built
step by step, and the lists of marks and buildings grow with what is in view instead of being cut
(a full-grown village is about 710 pieces and 457 marks; the third in view used to lose marks).

Buildings have a far form (rules 4 to 6): from about two art pixels wide a building is no
longer traced, and the ground draws its roof from the same record (`House::far_px`,
`far_roof`). Each building changes hands at a zoom of its own.

Still missing: a form for whole blocks. Every building in view still has a row of its own that
the ground looks up, however far off, which a large city would outgrow. A tree beside a new
road still goes in one frame, as the road reaches it.

## Alternatives considered

- **Every plot stored, always.** Simplest, and enough for villages. Costs grow with every
  building in the world, and most entries say nothing new.
- **Blocks as a separate kind of parcel.** Turning plots into a block would be a visible
  event, and a block could not be opened again.
- **Merging by what the camera shows.** Cheapest, but looking away would change the world, and
  players looking at different places would get different games.
- **Fading one form into the other.** Half-seen buildings break the rule that each art pixel
  shows one material, and both forms are paid for while they overlap.

## Open questions

1. What triggers loose merges: the size of the town, the tier of play, time, or the player?
2. The tolerance, and how long a plot must be left alone before it may merge.
3. How districts and blocks are cut from the plan, and whether players can redraw them.
4. Whether dense blocks may build across plot lines. The plan is fixed, so such buildings would
   have to be part of it from the start.
5. How fast drawn values may glide when a turn covers many days.
6. ADR 0027's wording is stricter than the reading above and may want amending.
