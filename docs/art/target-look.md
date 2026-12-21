# Target look: rock, slopes and running water

Status: proposal, 2026-12-21. Written from the review of one frame (view dump of `continents`,
seed 42, 4 players, Normal room, 77 m half-width looking south at cell 137, 21): a sandstone
and shale scarp about 300 m high over a chalk vale, with a brook at its foot. The frame showed
a 28 m wide water slab floating above the low bank, white water along its whole length, and
a scarp that reads as neither a cliff nor a slope. Each failure traces back to one of four
rules below.

## Principles

1. **Every feature continues below the grid by the rule that made it above the grid.** Trees
   and ground already work this way: detail fades in as it nears a few art pixels, and what
   appears is the same thing seen closer. Streams, rock and water must work the same way. No
   fixed minimum sizes, no switches between modes.
2. **Texture is a consequence.** What is on the surface (rock, scree, soil, plants, foam) is
   placed by simple rules with a basis in reality, read from context. Noise varies a rule's
   inputs; it never decides what is there.
3. **Worldgen says what a landform is through its form, not through labels.** It plans the
   causes (rock, uplift, base level) and lets one model shape the effects (ART_DIRECTION
   principle 1). The result must hold enough of the cause that the detail field can rebuild
   the true profile: a cliff with a talus apron, not a 40° ramp.
4. **Water is simulated.** Depth, speed and white water are quantities from one flow model,
   in one set of units, not looks chosen case by case.

## 1. Streams: one network, width from discharge

**Formal basis.**
- Hydraulic geometry (Leopold and Maddock 1953): downstream, width, depth and velocity are
  power functions of discharge, `w = a Q^b`, `d = c Q^f`, `v = k Q^m`, with `b` near 0.5
  (the same as Lacey's 1930 value) and `b + f + m = 1`. Width grows continuously from a rill
  to a river; there is no minimum.
- Channel initiation (Montgomery and Dietrich 1988, "Where do channels begin?"): the area
  draining to a channel head falls as the local slope rises. A channel begins where
  `A S^α` passes a threshold, so steep hollows start channels from small areas and gentle
  plains need large ones. Montgomery (1993) notes the threshold measured depends on the
  grid size, which is one more reason to evaluate it at the detail field's scale, not the
  100 m grid's.
- River networks are self-similar (Horton and Strahler ordering; Rodríguez-Iturbe and
  Rinaldo, *Fractal River Basins*, 1997), so a network continued below the grid by its own
  branching rule looks like the same network seen closer.
- Génevaux et al. 2013 (*Terrain Generation Using Procedural Models Based on Hydrology*,
  ACM TOG 32(4)) build terrain from a hierarchical drainage graph whose analytic, continuous
  representation renders at varying levels of detail: the model for doing this in a renderer.

**Rules.**
- Width, depth and speed come from discharge by hydraulic geometry, continuously. Discharge
  is the runoff of all the land upstream in m^3/s, so a stream only grows until it meets
  water. (Discharge was in units scaled to a 137 m wide mainstem, so a stream already began
  10 m wide.)
- Below the grid, the network continues as tributaries placed by the same channel-initiation
  rule at the detail field's resolution, fading in by screen size as trees do.
- **The water surface follows the channel's own bed**, read from the detail ground along the
  stream's line, falling downstream. It is never taken from cell means. A 100 m cell
  straddling a scarp averages the cliff top and the foot, which lifted the brook tens of
  metres above its bank in the review frame (`river_sdf.rs`, `surface[i] = elevation - 0.35`).

## 2. Rock and surface texture: stratigraphy, not noise

**Formal basis.**
- Differential erosion: resistant beds (sandstone; limestone in dry climates) form cliffs,
  weak beds (shale) form benches and slopes. Shale wears back and undercuts the sandstone
  above it, so cliff bands retreat. Buttes and mesas are the remnants of that retreat, and
  talus size follows the fracture spacing of the cliff-former (Colorado Plateau work, GSA
  2014; Columbia University notes on structural control of fluvial landscapes).
- Cordonnier et al. 2018 (*Sculpting Mountains: Interactive Terrain Modeling Based on
  Subsurface Geology*, IEEE TVCG 24(5)) model the crust as volumetric strata, erode and
  uplift them together, and render the folded strata where cliffs cut them.

**Rules.**
- Rock is a three-dimensional field: a sequence of beds (thickness, hardness) along a
  bedding surface that dips and folds (geology.rs already bends fold axes). The rock at a
  point is the bed the ground surface cuts there. Outcrop bands then follow the contours by
  construction, and bend upstream where they cross valleys (the geologist's rule of Vs).
  Today the review site alternates sandstone and shale cell by cell: noise, not beds.
- Each bed's hardness sets the slope it stands at: a hard bed holds a near-vertical face, a
  weak bed lies back toward the angle of repose of its debris. The profile emerges: caprock
  lip, face, talus apron at about 35°, shale bench, next face.
- Surface texture follows process: scree below faces, soil thickening down slope and in
  hollows (the soil catena), plants from soil, water and aspect (cover.rs already reads
  habitat this way).
- Outliers are made by the same retreat. A caprock remnant becomes a butte, ringed by a
  face and talus. A remnant with no caprock does not survive, so the review frame's
  one-cell 266 m needle beside a −3 m pit either becomes a butte or is never made.

## 3. Saying what the land is: the cartographic view

**Formal basis.**
- Imhof, *Cartographic Relief Presentation* (1965; English 1982): skeleton lines (crests,
  gully lines, cliff tops) carry the structure of relief, and rock is drawn along them
  (chapter 7, skeletal lines; chapter 11, rock drawing). Imhof's ribbed-line method marks
  only ridges and crevices of rock.
- Jenny et al. 2014, *Design Principles for Swiss-style Rock Drawing*: shaded outlines and
  clear crest and gully lines.
- Geisthövel and Hurni 2018, *Automated Swiss-Style Relief Shading and Rock Hachuring*
  (The Cartographic Journal 55(4)): rock hachures derived automatically from an elevation
  model, a rock mask and skeleton lines, with hachure density matched to the shading.
- Jenny and Patterson 2007, *Introducing Plan Oblique Relief* (Cartographic Perspectives
  57): shaded relief displaced upward by elevation, a fixed-inclination oblique view close
  to this game's 36° camera.

**What this asks of worldgen.** Every one of these methods needs to know which ground is
rock face and where the skeleton lines run. A 100 m heightfield cannot tell a 40° slope
from a 70 m cliff over a talus apron. So this is a worldgen gap, not a rendering choice:
worldgen carries the cause (beds and their hardness, section 2) and exports the lines it
already knows (cliff tops and feet, crests, channels) as breaklines, the "feature curves"
listed under Next in ART_DIRECTION.md.

**What the renderer does with it.** A face is drawn as a face: bedding lines as ledges, a lit
lip along the cliff top, shaded crevices along gully lines, scree as loose clusters below.
This is the art-pixel counterpart of rock hachures, anchored to the world like everything
else.

## 4. White water: one quantity, simulated

**Formal basis.**
- Chanson defines white water as free-surface aeration. It begins where the turbulent
  boundary layer reaches the surface (chutes) and, in a hydraulic jump, once the inflow
  Froude number passes about 1 to 1.3, with air entrained at the jump toe.
- Falvey and Ervine (USBR) separate aeration that is local (hydraulic jumps, plunging jets)
  from aeration that is continuous along an interface (jets, chutes).
- Ihmsen et al. 2012 (*Unified Spray, Foam and Bubbles for Particle-Based Fluids*, The
  Visual Computer 28) generate foam where the flow can trap air, is at a wave crest or
  carries high kinetic energy, then carry it with the flow.

**Rule.** Air in the water is one field. Its source is energy lost by the flow above a
threshold: where the total head drops faster than friction on a smooth bed accounts for (a
step, a fall landing, flow driven onto a block, a jump). The field is carried downstream
with the flow and fades as the bubbles rise out, over about `v h / u_rise` metres (bubble
rise speed `u_rise` about 0.2 to 0.3 m/s). White is that field above a visibility threshold.

Today `synth.wgsl` takes a maximum over separate cases: a Froude band, wake, collar, fall
landing, jump boil, and riffle foam plus `slope_rapid` from the segment slope. Each case is
a special source of the same dissipation. They become one source term, and transport
replaces the per-pixel guesses. In the review frame, a brook on a gentle bed loses almost
no energy, so it shows no white. The slab was white only because it inherited the cliff's
slope.

## Acceptance: the review frame

Seen again at the same camera, the scarp is a stepped sandstone face with a lit caprock lip,
ledges and a talus apron, with grassier shale benches between faces. The brook is a bright
thread a few metres wide in its bed at the foot of the talus, below its banks, white only
where its bed steps. The chalk vale runs open toward the coast. Nothing hangs in the air and
no ground is missing.

## Order of work

1. Water surface from the channel bed; widths from hydraulic geometry (renderer, small).
2. White water as one carried air field (renderer).
3. Beds as a three-dimensional field with hardness-driven slopes (worldgen, geology.rs).
4. Breaklines exported with the world; rock drawn along them (format, worldgen, renderer).
5. Sub-grid stream network continued by the channel-initiation rule (renderer).

## Sources

- Leopold and Maddock 1953, USGS Professional Paper 252: <https://pubs.usgs.gov/publication/pp252>
- Montgomery and Dietrich 1988, Nature 336: <https://www.nature.com/articles/336232a0>
- Génevaux et al. 2013: <https://www.cs.purdue.edu/homes/bbenes/papers/Genevaux13ToG.pdf>
- Cordonnier et al. 2018: <https://hal.archives-ouvertes.fr/hal-01517343>
- Differential erosion and structural benches: <https://www.columbia.edu/~vjd1/structure_landforms_basic.htm>,
  <https://en.wikipedia.org/wiki/Bench_(geology)>, <https://gsa.confex.com/gsa/2014AM/webprogram/Paper243711.html>
- Jenny et al. 2014: <https://mail.colororacle.org/berniejenny/pdf/2014_Jenny_etal_DesignPrinciplesForSwiss-styleRockDrawing.pdf>
- Geisthövel and Hurni 2018: <https://research-collection.ethz.ch/handle/20.500.11850/201368>
- Jenny and Patterson 2007: <https://cartographicperspectives.org/index.php/journal/article/view/cp57-jenny-patterson>
- Chanson, self-aeration: <https://staff.civil.uq.edu.au/h.chanson/self_aer.html>
- Falvey and Ervine (USBR): <https://usbr.gov/tsc/techreferences/hydraulics_lab/pubs/PAP/PAP-0527.pdf>
- Ihmsen et al. 2012: <https://cg.informatik.uni-freiburg.de/publications/2012_CGI_sprayFoamBubbles.pdf>
