# ADR 0037: People: one look, moved by the places they are in

Status: Proposed

Builds on [ADR 0028](0028-world-representation-and-rendering.md) (settlements, art pixels) and
[ADR 0035](0035-railways-as-a-drawn-layer.md) (things that move as a function of time).

## Context

Villages and trains stood empty. People have to make sense in very different places: on a
street, on a bridge, in a field, climbing into a coach. At some stages of the game one person
may matter and be selectable; at others nobody is of any concern. They must cost accordingly.

## Decision

**One look, one pass.** `art/citizens.wgsl` holds what a person looks like and how a body moves
for each act (walk, stand, talk, hoe, sit, draw water, build). Everyone in view is drawn by one
instanced draw (`citizen_fields.wgsl`), whatever place they are in.

**Movement belongs to the place.** Each place has a plain Rust module that puts its people into
the frame's `Crowd` (`citizens.rs`): where, facing where, doing what, carrying what, standing on
what.

| Place | Module | What decides |
|-------|--------|--------------|
| Settlement | `citizens_village.rs` | who lives in which finished home; errands to the well, market, fields, fire, neighbours, bridge and building sites |
| Roads | `citizens_roads.rs` | trips from a home in one village to the well, market or fire of another and back, over the roads (`roads.rs`) |
| Railway | `citizens_railway.rs` | the timetable: who has which seat on which run |
| Pasture | `citizens_flock.rs` | the flock's middle, which drifts round the field, and each sheep's own place about it |
| The wild | `citizens_wolves.rs` | the pack's round: den, trail, stalk, rush, at bay, home |

A new place (ship, mine, battlefield) adds a module and, if needed, an act. It does not touch the
look or the draw.

**Clothes say what somebody does.** Face and build follow from the id; the outfit follows from the
role the place gives (`Dress`): villager, farmer, builder, trader, pedlar, wayfarer, railway staff,
passenger, child. A farmer is still dressed as one beside the fire.

**Cats are citizens too.** A village's cats (ADR 0033) go through the same crowd, draw and light:
`Dress::Cat` picks the figure in `art/cats.wgsl`, and `citizens_village.rs` gives them errands of
their own. They are drawn a third over life size, or they would be a smudge in the smallest dabs.

**So are sheep and cattle, when asked for** (`SHEEP=1`, `CATTLE=1`, both off by default). `Dress::Sheep`,
`Ram` and `Lamb` pick the figure in `art/sheep.wgsl`, `Cow`, `Bull` and `Calf` that in `art/cattle.wgsl`.
Every fourth field of a village is then pasture (`Parcel::stock`), for each kind in turn: grass, with no
strips, ricks or barn. `citizens_flock.rs` moves one herd on each as a function of the clock. The breed,
and the sheep's owner's mark, are the lowest four bits of a beast's id, so that a herd is of a piece.
Pasture is a picture for now, not something the game knows.

**And wolves** (`WOLVES=1`, off by default; they do not need People on). `Dress::Wolf` and `Alpha` pick the figure in
`art/wolves.wgsl`. `citizens_wolves.rs` gives a village a pack where there is dry, gentle ground from a den to the edge of its land.
They are an early enemy, but for now only shown: they stop short of the fields and harm nobody. The game will say
where a pack is and what it is after.

**A person is an id.** Where someone is follows from the id and the
clock, so nothing is stored or sent, and a frame can be drawn again from its view dump. Handing a
person from one place to another is using the same id: the passenger waiting on the platform is the
one in the carriage window (drawn there by `coach_paint` with the same look) and the one who gets
off at the next halt.

**Free to cross from parcel to parcel.** A village has one graph of ways: its streets, and points
over the open ground of every parcel in use, tied to those near them, on the same parcel or the next,
that no wall, hedge or stream stands between. Open ground counts a fifth longer than street. It is
made once each time the village changes; after that a walk costs a look-up.

**Travellers are found by dividing.** People set out on each trip at even times and keep one pace, so
who is on a stretch of road now is a range of numbers. Only the stretches in view are asked. Nobody
on the way anywhere else costs anything, and nothing is stored.

**Each part of a body is drawn in its own box.** A pixel tests one solid. Working the whole figure
out for each pixel cost some 13 ms at the closest zoom on a GTX 1080.

**Detail follows size on screen**, measured in art pixels:

| Height | What is drawn |
|--------|---------------|
| over 18 | thighs and shins, feet, two-part arms, load, face |
| 6.5 to 18 | fewer, single-piece limbs; from 8 with arms and load |
| 3.6 to 6.5 | trunk, clothes, head, from 5 a hat |
| 2 to 3.6 | the same, with people leaving one at a time |
| under 2 | nobody: no place is asked for people |

**Off until asked for.** People, the roads and the travellers are one tick box (View > People), off
by default like the railways.

**What the game may ask for.** Ambient people are a picture of a settlement and are never read
back. When the game follows somebody, it puts a `Citizen` with that id into the crowd itself, and
the place leaves the id out. When a stage has no use for people, the crowd is not filled.
Neither is built yet.

## Consequences

- The dwell of a passenger train is 26 s, so that people have time to get off and on.
- Villagers follow the settlement's state: nobody lives in an unfinished or ruined home.
- At most 2,048 people are drawn at once.
- With people in view the shadows of moving things and the ground's light are redone every frame.
  This has not been measured on a GPU.
- Passengers get off at a station and are gone once inside it: they do not yet walk on to a
  village, nor do villagers walk to a train.
- Only the world viewer changes.

## Alternatives considered

- **Each place's shader draws its own people.** The movement would sit with its context, but the
  look would be compiled into every such shader, each would need its own shadows and culling, and a
  person passing from one to the next would have to match in two of them.
- **People simulated and stored one by one.** State to keep and to send for thousands that nobody
  asks about.
- **Sprites.** Quick to draw, but they would not turn with the camera or take light and shadow as
  everything round them does.
