# ADR 0044: Wading a river costs food

Status: **Proposed**

Drafted by Claude for Ben, 2026-12-25. The food loss is not built. The rest of the walking rules
described under Context are playable on the local branch `claude/band-start`.

Builds on [ADR 0020](0020-ancient-to-modern.md) (rivers start as barriers) and
[ADR 0027](0027-tiers-of-play-and-timescales.md) (the band tier).

## Context

ADR 0020 says that in ancient times units wade, and that bridges are one of the first major
advances. It does not say what wading costs.

In the band prototype, a group on foot treats rivers by the width they are drawn at:

| Width | On foot |
|-------|---------|
| Under 5 m | Stepped over, in up to an hour |
| 5 to 15 m | Waded, in half a day to a day |
| 15 m or more | Cannot be crossed |

On six generated maps this left no starting place cut off by rivers. Each map had 60 to 92 km of
river that has to be waded, and 10 to 16 km that cannot be crossed.

Wading costs only time, and the way that is found already counts that time. So the quickest way is
always the best one, and there is nothing for the player to decide. A river is a slow patch of
ground, not a place that matters.

## Decision

### 1. Wading loses part of the food that is carried

- A group that wades a river loses a share of the **food it carries**: 3% at 5 m wide, rising
  evenly to 10% at 15 m. These numbers are a starting point for playtests.
- The loss is taken once for each river, as the group comes out of it, and is rounded down.
- Streams under 5 m cost nothing. Only food is lost: no people, and no other goods.

It is a share, so a group with full packs has more to lose than one that travels light. A band
with 60 days of food loses about 4 days of it in a 10 m river. With 15 days of food it loses about 1.

### 2. The loss is known beforehand, not rolled

The player sees the loss before giving the order, and it is always what was shown. Rivers do not
surprise anybody; the choice is whether the time saved is worth the food.

### 3. One click is still enough

- A click sends the group by the quickest way on which its food lasts, losses included.
- If another way differs enough to matter, it is drawn faintly with its own label, for example
  **"4 days, lose 4 days of food"** against **"7 days, dry"**. Clicking it takes it. It can be ignored.
- Nothing opens, asks or has to be dismissed, and a group on its way never stops to ask about a river.

### 4. Bridges end it

A group that crosses by a bridge loses neither food nor time. This gives the first bridges a value
that players have already felt.

### 5. It applies to groups that carry their food

That is the band, and later scouts, settlers and carts, if they carry their own. Supply between settled
places works by connection ([ADR 0022](0022-logistics-model.md)) and is not changed by this record.

## Consequences

- **Easier:** crossings, and land on the near side of a river, become worth something from the first
  turn. Bridges have a clear purpose.
- **Harder:** food is the band's clock, so this shortens how far it can roam. The food that a band
  starts with may need retuning.
- **sim:** a leg of a way also carries the share of food lost at its end. The rule uses whole
  numbers and no randomness ([ADR 0004](../sim/0004-deterministic-sim.md)).
- **presentation:** finds a second way that avoids wading, and shows both with their costs.

## Alternatives considered

- **Time only,** as in the prototype. The simplest, but it leaves no choice to make.
- **A chance of losing food.** More dramatic. But one bad roll early on can spoil a start through no
  fault of the player's, and [our research](../../research/logistics-and-simultaneous-turns.md) notes
  that players feel cheated when outcomes come down to a coin flip.
- **A chance of losing people.** A band has eight, so each is too large a loss for a routine order.
- **A fixed amount of food.** Easier to state, but it is ruinous to a hungry band and nothing to a
  full one.
- **Asking the player at each river.** Clear, but it turns every journey into a chore.

## Open questions

1. Is a known loss right, or do we want some luck here? How much luck the game has is still open.
2. Are 3% and 10% right? A playtest should find both ways being chosen.
3. Should rivers be higher in some seasons, so that waiting is a third choice?
4. How different must another way be before it is shown?
5. When do bridges come, and can a band build a raft before then?
