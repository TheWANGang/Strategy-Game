# ADR 0036: People: one look, moved by the places they are in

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
| Settlement | `citizens_village.rs` | who lives in which finished home; errands over the streets to the well, market, fields, fire, neighbours, bridge and building sites |
| Railway | `citizens_railway.rs` | the timetable: who has which seat on which run |

A new place (ship, mine, battlefield) adds a module and, if needed, an act. It does not touch the
look or the draw.

**A person is an id.** Looks follow from the id. Where someone is follows from the id and the
clock, so nothing is stored or sent, and a frame can be drawn again from its view dump. Handing a
person from one place to another is using the same id: the passenger waiting on the platform is the
one in the carriage window (drawn there by `coach_paint` with the same look) and the one who gets
off at the next halt.

**Detail follows size on screen**, measured in art pixels:

| Height | What is drawn |
|--------|---------------|
| over 18 | thighs and shins, feet, two-part arms, load, face |
| 6.5 to 18 | fewer, single-piece limbs; from 8 with arms and load |
| 3.6 to 6.5 | trunk, clothes, head, from 5 a hat |
| 2 to 3.6 | the same, with people leaving one at a time |
| under 2 | nobody: no place is asked for people |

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
