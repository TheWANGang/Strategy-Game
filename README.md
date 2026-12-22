# Shader history

![A train crosses a stone viaduct over autumn woods](img/hero.webp)

How the world of Strategy Game came to look the way it does, one change at a time, and what it took to keep it moving smoothly.

This branch holds only this page and its pictures. The game is on [`main`](../../tree/main), with the full step-by-step notes in [`docs/art/README.md`](../main/docs/art/README.md). For the designed version of this page, open `index.html` from a copy of the branch.

[Finding the look](#finding-the-look) · [A world that holds still](#a-world-that-holds-still) · [A land with reasons](#a-land-with-reasons) · [People move in](#people-move-in) · [Speed](#speed) · [In motion](#in-motion)

## Finding the look

*Colour, scale and the first village*

### Painted palettes

Each material gets a hand-picked ramp of shades. Light chooses a shade and never blends one, so every pixel is a palette colour.

![Painted palettes](img/01-palette-ramps.webp)

<sub>Left before, right after</sub>

### The first village

Paths leave a hearth, with cottages, yards and tilled gardens along them.

![The first village](img/04-settlement.webp)

<sub>Four zooms</sub>

### Long shadows

The sun drops to 30 degrees and the dry ground goes from golden to earthy.

![Long shadows](img/07-ground-and-shadows.webp)

<sub>Left before, right after</sub>

## A world that holds still

*Objects and ground stop following the camera*

### Trees you can walk round

Baked tree pictures give way to solid shapes, traced for each art pixel.

![Trees you can walk round](img/17-trees-as-fields.webp)

<sub>Top before, bottom after</sub>

### Dabs

Each art pixel now belongs to the world, not the screen. Turning and zooming used to flip about a third of the picture.

![Dabs](img/21-dabs.webp)

<sub>Top before, bottom after</sub>

### Grown spruces

Stacked cones become trunks with whorls of drooping boughs.

![Grown spruces](img/24-grown-spruce.webp)

<sub>Left before, right after</sub>

## A land with reasons

*Habitat, rock and water shape the ground*

### Ground by habitat

Moor, heath, fen, reedbed, beech wood and bog each get their own floor.

![Ground by habitat](img/25-habitat-ground.webp)

<sub>Left before, right after</sub>

### Whole mountainsides

Steep views no longer show sky where the hill should be.

![Whole mountainsides](img/28-steep-ground.webp)

<sub>Left before, right after</sub>

### Rivers that wander

Water drains between scattered points, so valleys bend instead of following the grid.

![Rivers that wander](img/31-river-bends.webp)

<sub>Left before, right after</sub>

### Lakes with bays

Coves and points replace smooth bean shapes.

![Lakes with bays](img/33-lake-shores.webp)

<sub>Left before, right after</sub>

## People move in

*Villages, railways and the folk who use them*

### Plots with a purpose

Every plot has a use and a level. Changing one redraws only that one.

![Plots with a purpose](img/32-parcels.webp)

<sub>Close and wide views</sub>

### Railways

Track, cuttings, viaducts, tunnels, stations and steam trains.

![Railways](img/34-railways.webp)

<sub>Left without, right with</sub>

### Buildings go up and fall down

Footings, frame, rafters, roof; then holes, bare beams and grass.

![Buildings go up and fall down](img/36-building-stages.webp)

<sub>One home, then the hall</sub>

### Nothing changes at once

Fields are broken strip by strip and trees go one after another.

![Nothing changes at once](img/37-nothing-at-once.gif)

<sub>Left before, right after</sub>

### Villagers get bodies

Pegs become people with shoulders, hands and boots.

![Villagers get bodies](img/41-bodies.webp)

<sub>Top before, bottom after</sub>

## Speed

The average frame went from **24.3 to 13.6 ms**. The ground is now worked out only where it shows and has changed, and trees remember where they stand.

| Move and zoom | Before (ms) | After (ms) |
|---|--:|--:|
| Pan, 4.5 km | 51.6 | 12.8 |
| Zoom, 4.5 km | 76.3 | 33.0 |
| Turn, 4.5 km | 63.3 | 21.6 |
| Turn, 300 m | 59.6 | 27.8 |
| Zoom, 70 m | 50.9 | 24.3 |
| Still, 300 m | 9.7 | 8.1 |
| Still, 20 km | 4.3 | 4.6 |

<sub>GTX 1080 at 1920 x 1080, averaged over four places, nine zooms and four kinds of move. Zoom is half the width of the view. Measured 22 December 2026, before this work reached the main branch.</sub>

## In motion

Spreading ground work over a few frames cuts the time of a moving frame by about another fifth. These are the moves chosen to break it. The previews are small; each linked clip has full detail and a slow-motion replay with the worst frame held.

### The vanishing hillside

Zooming out from a mountain, half the slope disappeared for a single frame. Rounding made the ground window flip on its side.

[![The vanishing hillside](img/vanishing-hillside.webp)](clips/vanishing-hillside.mp4)

<sub>Left before, right after. Fixed. · [Full clip](clips/vanishing-hillside.mp4)</sub>

### The chequer

The first try at spreading work over frames. In a very fast pan the shadows caught up square by square, at the left edge.

[![The chequer](img/chequer-before-fix.webp)](clips/chequer-before-fix.mp4)

<sub>Left exact, right spread. Fixed. · [Full clip](clips/chequer-before-fix.mp4)</sub>

### The same pan, fixed

The light is now made anew every frame. No visible difference was measured.

[![The same pan, fixed](img/spread-mountain-fast-pan.webp)](clips/spread-mountain-fast-pan.mp4)

<sub>Left exact, right spread · [Full clip](clips/spread-mountain-fast-pan.mp4)</sub>

### Hardest case: in and out twice

Two full zooms in 0.6 seconds. In the worst frame 11.7% of the screen is visibly off: small streams come late.

[![Hardest case: in and out twice](img/spread-mountain-in-and-out.webp)](clips/spread-mountain-in-and-out.mp4)

<sub>Left exact, right spread · [Full clip](clips/spread-mountain-in-and-out.mp4)</sub>

### Coast, eight times wider

Zoomed out in 0.6 seconds. The forest is browner for a few frames; 7.2% is off at worst.

[![Coast, eight times wider](img/spread-coast-zoom-out.webp)](clips/spread-coast-zoom-out.mp4)

<sub>Left exact, right spread · [Full clip](clips/spread-coast-zoom-out.mp4)</sub>

### Pan, zoom and turn together

Everything at once over the coast; 2.6% is off at worst.

[![Pan, zoom and turn together](img/spread-coast-all-at-once.webp)](clips/spread-coast-all-at-once.mp4)

<sub>Left exact, right spread · [Full clip](clips/spread-coast-all-at-once.mp4)</sub>

## Adding a step

Put pictures in `img/` and clips in `clips/`, then add the step to both `README.md` and `index.html`.
