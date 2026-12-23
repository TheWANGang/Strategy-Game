# Art direction notes

Working notes for the art-first renderer pass (brief: "art-first rendering engineer").
ADR 0028 stays the style bible; this folder records what the frames look like and why.

## Palette

`worldgen/viewer/assets/palettes/materials.gpl` holds one 6-shade ramp per material,
darkest (cool, violet-leaning) to lightest (warm, cream-leaning). It opens in Aseprite,
GIMP or Lospec tools. The ramps were sampled from the four reference frames and then
hand-adjusted for hue shift.

The G-buffer stores a material id and a tone offset, never a colour. The light pass
turns sun, cast shadow, contact shade and sky occlusion into one scalar level and picks
that shade from the ramp, so every lit pixel is a palette colour. To change the look of
a material, edit the `.gpl` file; no shader change is needed. `palette.rs` tests that
every ramp is present and gets lighter from shade 0 to 5.

| Shade | Meaning on land                     | Meaning on water        |
|-------|-------------------------------------|-------------------------|
| 0     | deep shade: cast shadow + crevice   | deep band in shadow     |
| 1     | cast shadow on flat ground          | deep                    |
| 2     | slope turned away from the sun      | mid                     |
| 3     | flat open ground in sun             | light shelf, streams    |
| 4     | slope facing the sun                | teal shelf edge         |
| 5     | highlight                           | surf line (1 art pixel) |

## Critique of the frames at 3c72221 (before this pass)

Judged against the hamlet, river valley and lake-map references.

- **Palette.** Colours were computed (material RGB × light × haze × vignette), so every
  frame held thousands of near-identical colours and read as a soft 3D render. The
  references use a handful of colours per material.
- **Value.** Hillshade was smooth and weak; relief barely read at valley zoom. The
  references posterise relief into 3–4 flat steps (see the lake map's mountains).
- **Water.** Depth bands were there but lit, cloud-shadowed and hazed, so the ocean
  mottled. No surf line. Beaches were tens of metres wide and bright yellow; the
  references go straight from land to a white surf line and a teal shelf.
- **Rivers.** Wide, with dark mud walls and a green fringe, so they read as trenches
  rather than the thin bright blue lines of the references.
- **Clusters.** Ground detail was per-clump noise (stipple, specks, firefly dots).
  It reads as confetti, not as authored clusters.
- **Trees.** Random billboard cards make blobby spheres. The valley reference has
  tiered conifers with a crisp diagonal shadow and broadleaf crowns with clear lit and
  shaded sides. This is still the biggest gap.
- **Atmosphere.** Haze, valley mist and vignette pulled everything toward grey-blue.
  The references are flat and clean at map zooms.

## Log

| Step | Frames | Change |
|------|--------|--------|
| 01   | `snapshots/01-palette-ramps.png` | Authored ramps; light indexes the ramp; flat water bands with a 1-px surf line; narrow strand instead of beaches; no haze, mist or vignette. |
| 02   | `snapshots/02-ground-swatches.png`, `02-swatch-set.png` | Ground swatches give the pixel clusters (tufts, pebbles, ripples, cracks). Material borders interleave in 3×2 pixel blocks. Micro-relief no longer tilts normals per clump. |
| 03   | `snapshots/03-tree-impostors.png`, `03-tree-atlas-preview.png` | Card trees replaced by baked impostor sprites: spruce, pine, oak and elm, 8 angles, 7 sizes, snapped to the art-pixel grid, lit from baked normals through the ramps. |
| 04   | `snapshots/04-settlement.png` | First procedural settlement: paths out from the hearth, plots along them, cottages (thatch, plaster, timber posts, door, windows, chimney) with yards and tilled gardens; trees cleared off them. Zoomed out, the layout grows about its hearth as a map symbol. |
| 05   | `snapshots/05-town-cleanup.png`, `05-hamlet-150.png` | Town cleanup: chimney smoke as pixel puff stacks that drift and fade (smoke ramp); a planted landmark oak on the green; contact shade in a pixel band round each wall base; the first path heads for the nearest water; field strips along the outer paths; the green is trodden soil near the hearth, not a bright grass patch. |
| 06   | `snapshots/06-middle-zoom.png` | Middle zooms (700 m to 3.5 km). Rivers take their outline from the bank SDF and lakes from a bilinear wet depth, so water edges are smooth ribbons instead of tile-sized staircases. Slopes turned from the sun darken at half rate and open ground never reaches the ramp's bottom shade, so shaded hillsides stop pooling into black holes. |
| 07   | `snapshots/07-ground-and-shadows.png` | Against the river-valley reference: dry steppe ground muted from golden to earthy taupe; sun lowered to 30°; trees cast from a vertical sun-facing card so shadows are long and diagonal; the shadow depth bias was ~34 m of NDC slack (0.002 of a 17 km range), which detached every shadow from its trunk, now a fraction of a metre. Forest floors now sit in shade between trunks. |
| 08   | `snapshots/08-canopy-water-smoke.png`, `08-hamlet-150.png` | Broadleaf ramp moved from lime toward the river-valley reference's deep sunlit greens. Water ignores cast shadow, so rivers stay one calm colour under trees. Chimney smoke is a thin grey wisp that rises briefly and drifts downwind, widening as it goes (hamlet reference), instead of a stack of lit balls. Shaded plaster is warmer and lighter. |
| 09   | `snapshots/09-river-ripples.png`, `09-hamlet-150.png` | Sparse light ripple flecks on rivers, laid out along the current (the bank SDF's level lines) and drifting with time, so rivers read as moving water rather than a flat slab. Frames from the new land-cover world. |
| 10   | `snapshots/10-land-cover.png` (300 m, 4.5 km, 14 km) | Ground and trees read worldgen's land-cover layer (cover class, canopy, two species, mix, stand age per 100 m cell) instead of guessing vegetation per pixel. Forest is an area: sprites inside their reach, sunlit crowns in the ground shader beyond it, forest floor between. Species foliage ramps (pine, beech, oak, birch, willow, holm oak, larch). Settlements sit in a ragged clearing. Foliage takes a softer cast shadow and sky occlusion so dense stands stay green. Known gap: the sprite band is still darker than the crown texture at 4.5 km. |
| 11   | `snapshots/11-cover-from-habitat.png` (top before, bottom after) | Land cover now reads the landscape pass instead of its own site guesses: the habitat sets what a cell can carry (closed wood, scrub, heath, bog, rock) and which species belong; soil depth, base status, drainage, flooding, heat load and frost pockets shape canopy and stands. Hills open into grassland, heath and rock instead of one unbroken forest. Rock habitats with soil carry turf. A stand-smoothing pass lets a cell follow its neighbours' lead species when that is its own second choice. |
| 12   | `snapshots/12-grown-trees.png` (top before, bottom after) | Tree sprites are grown per species (space colonization broadleaves, whorled conifers) instead of sphere lumps and cones: ten species rows, clumped crowns with two-scale normals, long-boled pines, pale birch bark. The ground-drawn canopy beyond sprite reach drops a shade to match the sprites, so forest reads as one deep-green mass at 4.5 km without a seam. |
| 13   | `snapshots/13-no-tree-square.png` (1.5, 2.5, 7 km; top before, bottom after) | Removed the square where tree sprites stopped and the ground-drawn canopy began. Sprites and ground canopy now hand over by zoom, never by place: sprites cover a square well past every visible corner (4.4 view half-widths, up to 160 cells) and thin out per tree as that square's edge nears the view; the ground draws the crowns in their place. Past about 2.6 km half-width the trees are all ground canopy and no sprites are scattered. |
| 14   | `snapshots/14-tree-handover.png` (1.5, 2.2, 3, 7 km) | Step 13 switched sprites off at about 0.5 km half-width, not 2.6 km: the scatter was capped by the synth tile (2.8 half-widths), which its coverage rule took for too small (found by the look audit's zoom sweep). Sprites now fill the whole synth tile, which is what covers the view, and hand over to ground crowns between about 1.25 and 2.4 km, ending before the art-scale step at 2.6 km. Ground crowns now follow the sprites' density rule (open woodland stays scattered trees, gaps in closed forest are shaded floor) and a few deciduous crowns turn early, so the handover keeps the forest's look and brightness. |
| 15   | `snapshots/15-shared-size.png` (300 m, 700 m, 1.5 km, 4.5 km; left before, right after) | Houses and trees share one size exaggeration (Benjamin, ADR 0026 §7 amended): true size up to 300 m half-width, easing to 2× by 1.5 km (was houses 3×, trees about 2× at every zoom). The settlement is laid out once at 2× spacing; houses, yards and gardens scale in place, so nothing slides while zooming. Close up the hamlet is small huts on real-size land and trees read as a real wood. Look audit zoom check still passes (worst step 1.35× the median). |
| 16   | `snapshots/16-stable-sizes.png` (300 m, 700 m, 1.5 km, 4.5 km; left before, right after) | Stable sizes across zoom (Benjamin: "different elements pop in and out as you zoom… there isn't any consistent sizing"). One art-pixel size (3 screen px) at every zoom instead of 3/2/1 by zoom. Houses and trees a constant 2×; settlements no longer spread about the hearth and crowns no longer grow when zooming out. No Töpfer thinning: every tree and rock stays until its layer hands over in one fade. The camera snaps to whole art pixels and the present pass adds the sub-pixel rest, so pixels no longer crawl while panning. Look audit: worst zoom step 1.18× the median; pan change down 30–50%. |
| 17   | `snapshots/17-trees-as-fields.png` (300 m, 4.5 km, 14 km; top before, bottom after) | Trees are fields traced per art pixel (ADR 0028 §4 amended; Benjamin: "neither polys post-processed into pixels nor baked sprites"). A compute pass fills a forest map, one texel per 24 m lattice cell round the view, from land cover, clearings and terrain; a fullscreen pass sphere-traces the trees round each art pixel and writes the G-buffer; the shadow map is traced from the same fields. Detail fades in the field as it nears two pixels, and zoomed out the stand blends into a canopy height field of world-fixed crown-group octaves. Tree sprites, the atlases, the bake and the ground-drawn crowns are gone, and with them the handover. Look audit: worst zoom step 1.3× the median, pan change unchanged. |
| 18   | `snapshots/18-pixel-rules.png` (300 m, 4.5 km, 14 km; top before, bottom after) | Pixel-art rules move into the lighting. Single trees last until the lattice is 2 px (was 2.6) and the canopy's finest octave is the same trees as domes, so the 2 to 3 km band keeps crown texture. Selective outlines are drawn in the light pass in a dark shade of the thing's own ramp, only on the side turned from the sun and only where it is at least two pixels thick (they were a tinted, off-palette line on the background). Cluster cleanup: on standing things, a lone pixel surrounded by one colour takes it. Early-autumn trees stay green until their crown is big enough to read, so far views lose the orange speckle. |
| 19   | `snapshots/19-houses-as-fields.png` (300 m, 4.5 km, 14 km; top before, bottom after) | Houses are fields traced per art pixel with the trees, in the same pass and shading path (the instanced house mesh is gone). Each house is walls with a footing, a gabled roof with eaves and a chimney in its own frame; a ray tests each footprint first and traces only the houses it passes over. Eaves and chimney sink into the roof as they near two pixels; timber posts, door, windows and thatch courses are painted only where they span a pixel. Shadows are traced from the same fields. Look audit: worst zoom step 1.4× the median (at 5.6 km, where single trees finish blending into the canopy), pan change at 3 km up from 1.1 to 1.3 as trees now stay single there. |
| 20   | `snapshots/20-per-object-boxes.png` (300 m, 4.5 km, 14 km; top before, bottom after) | Same look, about 3 to 3.5 times cheaper (lavapipe: 5.9 s to 1.6 s at 300 m, 4.3 s to 1.6 s at 4.5 km, 4.7 s to 1.3 s at 14 km), for phones. Each tree and house now draws its own screen box and traces only its own field inside it, instead of every art pixel searching the 4 × 4 nearest cells. The far canopy moved into the ground shader as a height field, handing over to traced trees cell by cell. A tree under a few pixels takes the light of the ground's slope rather than a lit top and dark flank of its own, which kept the 3 km pan calm. Shadow map 1024² (was 2048²). Trade-off: neighbouring crowns overlap instead of blending. Look audit: worst zoom step 1.3× the median, pan change 1.4 / 1.3 / 1.5 / 1.9 at 300 m / 1.5 / 3 / 9 km (was 1.3 / 1.3 / 1.3 / 2.0). |
| 21   | `snapshots/21-dabs.png` (300 m, 4.5 km, 14 km; top main, bottom dabs) | Dabs (Benjamin: "the world is beautiful in still but hard to live in"). A pixel was a cell of the camera's grid, decided again every frame, so turning and zooming flipped about a third of the screen at full contrast. Now every art pixel is a dab: a crisp 3-pixel square that faces the camera but belongs to the world, placed at screen-pixel precision. The ground is a world-fixed lattice (power-of-two spacing, nested; new points grow in one by one between zoom levels) and a pixel shows the ground at its nearest dab's centre. Trees, houses, props and smoke lay a dab grid anchored at their own centre and are hit along the ray through each dab's centre. The G-buffer carries each pixel's dab centre and the light pass decides shade, shadow, sky shade, outline and crag lip once per dab. Everything renders at screen pixels: the 3x3 coverage vote, the post pass and the sharp-bilinear upscale are gone, and the camera snaps to whole screen pixels. Zoom flip check (motion-compensated): pixels changing per 1% zoom 32% to 15%, flip energy 6.8 to 5.0 at 300 m. |
| 22   | `snapshots/22-solid-props.png` (150 m; top before, bottom after) | One renderer, and props as solids. The Substrate (voxel) and Close view modes are gone; only the dab renderer is left. Ground lumps, shrubs, reeds, cobbles, the hearth and chimney smoke were flat billboards that turned with the camera and looked pasted on. Now each is a few small solids (sunk spheroids for boulders and cobbles, clumped spheroids for shrubs, cones for reeds, a stone ring with an ember cone for the hearth, balls for smoke), hit in one step per dab like tree parts, lit by the same light pass and casting shadows. props.wgsl and houses.wgsl are replaced by prop_fields.wgsl in the field pipeline. |
| 23   | `snapshots/23-region-borders.png` (600 m, dummy region) | Region and parcel borders in the dab renderer, from game state. The light pass reads a parcel map (uploaded once per world) and a table of owners and region colours (rewritten only where it changed, so a peer's action shows as soon as it is applied). A point belongs to the parcel with the largest quadratic B-spline weight over the 3x3 cells round it, so borders round off the 100 m staircase; picking uses the same rule on the CPU. Borders are whole dabs: region colour one dab thick (two when selected) plus a faint wash, the hovered parcel outlined by what a click would do, and an optional "Show all parcels" view. |
| 24   | `snapshots/24-grown-spruce.png` (40, 90, 220 m; left before, right after) | Spruce, fir and larch are grown, as broadleaves are, in place of 4 to 6 stacked cones. A leader carries whorls of boughs that reach up near the top and hang lower down; each bough is a flat spray of shoots that sheds to both sides (`art/conifers.wgsl`). Needles are a density over tree-fixed cells of at least a pixel, and each level (cone, whorls, boughs, shoots) stands in for the next until that spans a few cells. Shade under and between boughs is written as contact shade: tone is held to the texture budget and could not show it. |
| 25   | `snapshots/25-habitat-ground.png` (moor, heath, fen, reedbed, beech wood, bog; left before, right after) | The ground follows worldgen's habitat, not the ten land-cover classes. Each habitat is a base with patches of a second thing and flecks of a third (`habitat_mix`, `habitat_floor` in `art/ground.wgsl`), from 14 new ramps: ling, moor grass, bracken, litter, needles, moss, peat, reed, marram, turf, lichen, rubble, wrack, bloom. Habitats interleave in clumps where they meet (`habitat_at`). Sand lies only on beach, dune and shore cells: low fens and woods behind a shore no longer turn to beach. Green stream banks swell and pinch out instead of running as a collar. `EVAL_HABITATS=1` with `--world-eval` pictures every habitat a world has. |
| 26   | `snapshots/26-habitat-plants.png` (dunes, heath, fen, bog, dwarf scrub, reedbed at 70 m; left before, right after) | What stands on the ground follows the habitat too. Each habitat has up to three things that grow or lie in it, with a size and a share of sites (`flora` in `art/props.wgsl`): reeds, dune and moor tussocks, heather cushions, gorse, ferns, willow and dwarf-pine bushes, boulders, fallen logs, driftwood on the tide line. They stand on a 6 m lattice (was 12), thick in some patches and thin between; reeds keep to slack banks and stones to steep ones. Bushes and cushions have a skin of leaf sprays that frays their outline, so they are not smooth balls beside the trees (`prop_skin`). |
| 27   | `snapshots/27-habitat-far.png` (10 km and 2.8 km wide; left before, right after) | Habitats read from far away. Detail finer than a few pixels settles as the view widens (`far_view` in `cover.wgsl`: from a 7 m to a 24 m art pixel, a little at a time). Woods take the colour they are known by (`wood_mat` in `art/materials.wgsl`), first in single small crowns and then in the far canopy, with the stand's second species in 330 m patches (was 70 m, two pixels). A lone cell gives way to the habitat round it; ground grain, marks and crest stones calm down; the canopy rolls loosely in place of a regular weave of clumps; birch trunks under a pixel wide are no longer white dots. |
| 28   | `snapshots/28-steep-ground.png` (cliff, fell field, scree, a 60 degree face; left before, right after) | Steep ground is whole: no more sky under a mountainside with its boulders afloat. The ground drawn was a square round the target, and on a steep face a close view covers a long narrow strip that ran out of it. The window of ground points now leans along the line of sight (`Window` in `ground.rs`, `lat_shift` in `ground_expand.wgsl`), and how far it must reach comes from the finished ground's own heights, read once per world (`GroundHeights` in `river_level.rs`), not from the 100 m map. `EVAL_STEEP=1` with `--world-eval` measures it. |
| 29   | `snapshots/25-villages.png` (175 m; density 0.1, 0.34, 0.61, 0.92) | Villages are streets, rows of hedged plots and buildings that fill them in stages, all from a seed and one density (`settlement.rs`; `docs/research/place-generation.md`). Growth only adds. Some places are founded at a stream crossing, with bridges, bank streets and a paved promenade; others keep off the water. Roofs, walls and hedges are laid in object-fixed cells of at least a pixel, as foliage is (`art/houses.wgsl`), and the thatch ramp is muted so roofs are no longer the brightest thing on the map. |
| 30   | `snapshots/30-cliff-joints.png` (cliff, 70 m; left before, right after) | No more fine parallel lines combed down cliffs. The rock's joint blocks were laid out by dividing the place by a spacing that itself varies, which slid the lattice along under them: far from the origin the blocks were drawn out into lines. They now lie on fixed lattices, one per doubling of the spacing, that give way to each other (`joint_blocks_at` in `synth.wgsl`). |
| 31   | `snapshots/31-river-bends.png` (world 4001, 2.5 and 6 km half-widths; left before, right after) | Rivers and valleys wander and branch instead of running dead straight along the grid and turning at square corners. Each cell now drains from a point scattered within it (`drain_dist` in `worldgen/src/grid.rs`), so no grid direction is favoured, and the drawn line rounds its bends (`river_sdf.rs`). Every seed's land changes. |
| 32   | `snapshots/32-parcels.png` (200 m: grown by itself, then with single parcels changed; 80 m: as a village, as a town) | Every plot of a settlement is a parcel with a purpose (residential, market, square, farmland) and a level, 0 to 100: that is all the game holds, and changing one redraws that one only. A square lies at the middle with plots round it. New: market stalls, covered market, well, ricks. A street beside a stream wears the bank down to the water, and in a town one paving covers both. |
| 33   | `snapshots/33-lake-shores.png` (worlds 42 and 4001; left before, right after) | Lakes and coasts have bays, coves and points instead of the map's 100 m cells rounded off into beans and lobes, and a lake no longer stands as a wall of water where the ground falls away past its outlet. A lake's shore is now where its depth and the rise of the land about it balance, with a rim kept above the water; and the land near any water is bent at every scale from 300 m down (`shore_warp` in `synth.wgsl`, mirrored for villages by `Land::mapped` in `settlement.rs`). |
| 34   | `snapshots/34-railways.png` (150 m; left without, right with) | Railways, off by default (View > Railways): track on ballast, banks, cuttings with their beds of stone showing, stone viaducts, tunnels, stations, and steam trains on them. Goods engines are black with coal, logs and vans; passenger engines are green with crimson and cream coaches. Steam is the brightest thing in the frame and says what the engine is doing: thick and beating under load, a thin ribbon when it coasts. Woods are felled along the line, so it reads from far off as a pale thread through the trees. The layer is described in ADR 0035. |
| 35   | `snapshots/35-lakeside-village.png` (world 1, 90 and 230 m; left before, right after) | Villages stand beside lakes, not in them. Lakes count as land in the world data, so the planner took them for dry ground. `Land::freeboard` now follows a lake's shore as it is drawn (`macro_at` in `synth.wgsl`). |
| 36   | `snapshots/36-building-stages.png` (24 m: a home going up, then falling down; 75 m: the hall) | Buildings go up and fall down in stages instead of appearing whole. Up: footings and stacked beams, the frame bay by bay, daub between the posts, rafters, then the covering from eaves to ridge; stone rises in courses behind a scaffold. Down: holes in the roof, bare rafters, crumbling walls with the corners and chimney last, then footings under grass, while hedges grow out and beds go to grass. Each part comes and goes in its own turn (`works_sdf` in `art/houses.wgsl`); a finished, sound building is drawn as before. |
| 37   | `snapshots/37-nothing-at-once.gif` (95 m, then 45 m; left before, right after) | No change to a village shows at once, however sudden it is in the game. What is drawn glides to the parcels' state (`Settlement::ease`): fields are broken strip by strip, beds dug one by one, paving and yards spread in patches, trees go one after another. A road comes up to the bank and waits for its bridge; a stone bridge rises round the timber one. For a new purpose the old pieces are cleared away first. The fixed limits on ground marks and buildings in view are gone: the buffers grow. |
| 38   | `snapshots/38-roofs-from-afar.gif` (0.5 to 5 km, a turn at 1.8 km, then growth and ruin at 1.3 km; left before, right after) | Buildings have a far form. Once one is about two art pixels wide, the ground draws it as it draws far crowns (`far_roof`, art/ground.wgsl): the same gabled volume met by the line of sight, with its slopes, materials, shadow, building stage and ruin. Each changes hands at a zoom of its own. None gets smaller than a pixel, so the roofs of a street run together and a village still reads at 5 km, where it used to break up into dots. |
| 39   | `snapshots/39-people.png` (the green at 14 m, the bridge at 24 m, a station with a train in, a builder at the hall) | Villages and stations have people in them. They wear madder red, woad blue, weld yellow, russet and undyed linen, the strongest colours in a village after its awnings, so they read as people while only a few pixels tall. Straw hats, bonnets, headscarves, caps, aprons and beards tell them apart close to; travellers go in dark coats and tall hats. They draw water, talk with their hands, sit by the fire, hoe, build, lean on the bridge, and play in a ring. The look is one shader, `art/citizens.wgsl` (ADR 0037). |
| 40   | `snapshots/40-roles-and-roads.png` (the green at 14 m and 24 m; a road's bridge at 30 m and 120 m) | People dress for what they do: farmers in straw hats and pale smocks, builders in leather aprons and caps, traders in good red and blue with white aprons, pedlars in russet under a pack, wayfarers in hooded cloaks with a staff, railway staff in navy with a brass band, children bareheaded in one bright colour. Villagers cut across plots where nothing stands in the way. Pale roads run through the woods from village to village, over timber and stone bridges, with travellers on them. |
| 41   | `snapshots/41-bodies.png` (every kind of dress standing, walking and sitting: before above, after below) | People have bodies instead of being pegs: smaller heads on necks, shoulders wider than deep, a waist, tapered limbs with hands and boots. Skirts hang from the hip and lie over the lap when seated; cloaks hang open over ordinary clothes. Shirts show under waistcoats, sleeves are rolled, hair is cropped, long or in a bun. Those standing rest on one leg, fold their arms or put a hand on a hip. |
| 42   | `snapshots/42-people-in-the-scene.png` (the green, before left, after right) | People belong to the scene: lit in two flat tones close to the ground's instead of rounded shading, no dark outline, unbleached linen, and shadows that start at their feet. They get up to speed, slow down, turn and settle into what they do; shoulders swing against hips; those standing shift their weight, look about and talk with their hands. Two at one place stand beside each other. |
| 43   | `snapshots/43-cats.png` (walking, sitting, washing, stalking and asleep) | Cats about the village: ginger, tabby, grey, black and patched, a dozen dabs long, so a big head, two ears, a tail and two colours at most. They sleep by doors and on the green, sit by the stalls and the fire, wash, and stalk lizards. Parson Puss is the black one with a white collar. |
| 44   | `snapshots/44-parson-puss.png` (left as the game draws him, right with dabs a quarter the size, which it does not) | Parson Puss is properly black and white: collar and bib, muzzle and socks. |
| 45   | `snapshots/45-finer-dabs.png` (left before, right after) | The smallest dab is 8.3 cm, a third less than the 12.5 cm it was, for everything alike: enough for hands, belts and a cat's tail, and still few enough to be pixel art. |
| 46   | `snapshots/46-sheep.png` (blackface ewes and lambs, an old brown breed with its shepherd, hill sheep on the move, a flock half in shade) | Sheep on every fourth field, which is left to grass. One pale lumpy mass on four pegs, lit on its back and dull beneath, so that face, legs and fleece tell four breeds apart. A flock is of one breed and wears its owner's dab of dye on the rump; now and then one is black. They graze, look up and chew, lie down and drift; lambs keep by their mothers and play; the ram has curled horns. |
| 47   | `snapshots/47-farms.png` (300, 95 and 200 m in two worlds; then an orchard, a vineyard and strips in spring, autumn and winter) | Farms, ten ways of working the land: strips, small hedged closes, half-reaped corn with stooks, hay meadows, orchards, vineyards, pasture, market gardens, dye flowers and hops (`art/farms.wgsl` for the ground, `art/farm_plants.wgsl` for what stands on it). The planner picks a kind from slope, warmth, water and distance, and each village leans towards some. Farmland is no longer rectangles set down in the woods: farms share out the open land and meet along one hedge, fence or balk, and every boundary strays with the place (`farm_warp`). Farms run right up to the hedges of house plots, which are then the boundary of both. House plots stray with it too, more towards the back, and houses stand a little out of line. `farm0` to `farm9` in a sweep shot looks at the first farm of a kind. |
| 48   | `snapshots/48-house-variety.png` (60 and 150 m in two worlds) | Homes are laid out each in its own way (`HomePlan`, settlement.rs), and still look like one small village (Benjamin: "keep it appropriate to a small village vibe… I preferred the yellowed, wheaty roofs"). They are cottages, low hipped cots, halls with a gabled wing, longhouses with a byre on the end, or have a long back roof down over a low room. Some stand side on and some gable on, close to the street or back behind a garden, a little or well out of line. The barn is down one side, across the back or not there; some have a sty. Nearly every roof is golden thatch; tile is rare. Frames, porches, dormers and end chimneys differ too (`trim_sdf`, art/houses.wgsl). |
| 49   | `snapshots/49-wolves.png` (at bay, howling, the leader at bay, stalking) | Wolves, an early enemy (`art/wolves.wgsl`). Told by the outline: high shoulders, deep chest, long legs, a heavy ruff, dark above and pale below. Mostly grey, some tawny, dark or pale; the leader is the biggest and near black with a frosted ruff. What they are about to do shows in the outline too: level in single file on the trail, flat when stalking, stretched at the run, hackles up and teeth bare in a half ring at bay, throat to the sky to howl. |
| 49   | `snapshots/49-cattle.png` (red, pied, white park and Highland herds) | Cattle, on the same pastures as the sheep. Where a sheep is a cloud a cow is a table: a straight back, square hips, flat deep sides, a heavy head hung low. Four breeds: red with white face and socks; black and white in large patches, no two alike; white with black ears, nose and feet; and shaggy tawny, dun or black Highlands with a fringe and a yard of horn. They swing their heads down to graze, flick ears and tails, and lie chewing. |

## Look audit

`worldgen/viewer/tools/look_audit/` renders a camera sweep (zoom, pan, turn, tilt) through
`worldgen-viewer --cdlod-sweep` and scores it on nine checks a player would notice: screen-locked
seams while panning, jumps while zooming, grain changes, things moving with zoom, size
agreement, view angle and void, saturation against the references, palette crispness, and
turns. Re-run it after a visual change and compare with the last numbers.

## Settlements

`cdlod/settlement.rs` lays out a settlement at each start: a square, streets from it, and
parcels fronting both, once, from the place and a seed. The rules and their sources are in its
header and in `docs/research/place-generation.md`.

What changes over time is three small values per parcel (`ParcelState`): its purpose, its level
(how far it is built up) and its condition (100 sound, 0 a ruin).
The picture glides to a change over a few seconds (`Settlement::ease`).
`Settlement::set_parcel` changes one, `Settlement::grow` sets them all as if the place had grown
by itself. Streets, bridges and promenades follow from which parcels are in use. To try it:
`worldgen-viewer --cdlod-sweep shots.txt out continents 9`, where a line of `shots.txt` is
`name 200 45 36 0 0 0.42 6:market:80` (the last part, repeatable, is parcel:purpose:level, and
`:condition` if it is not sound). Add `glide` and the second of each shot to see the change happen.

Buildings, hedges, stalls and bridges are distance fields traced per pixel (`art/houses.wgsl`),
laid in cells fixed to the object. Paths, yards, paving and fields are painted by the ground
shader (`art/ground.wgsl`) from a small storage buffer.

Is it beautiful? Up close it reads as a hamlet: warm thatch with dark courses, a bright
gable against a shaded side, worn yards, tilled rows. Step 05 added smoke, the
oak on the green, contact shade at wall bases and paths to water and fields. Still missing
against the hamlet reference: people, fences, paths to the next village. Smoke at 300 m
reads as long white streamers at some yaws and should shorten with zoom.

## Trees as fields

Trees are signed distance fields traced once per art pixel (`forest_common.wgsl`,
`forest_map.wgsl`, `forest.wgsl` in `worldgen/viewer/src/cdlod/`).

- **Forest map.** A compute pass writes one texel per 24 m lattice cell for 512 × 512 cells
  round the focus (recentred in 32-cell steps): the trunk foot's offset in its cell, the
  ground height, and height + material + form. It reads the land cover (canopy, species,
  mix, stand age), keeps trees off water, banks, cliffs, paths, plots and the hearth, and
  plants the landmark oak. It reruns only when the view's tile, clearings or window change.
- **Forms.** Broadleaf (ellipsoid crown), conifer (whorls of boughs on a leader, `art/conifers.wgsl`), high crown on
  a bare bole (pines, umbrella pine, palm), narrow (birch, aspen) and willow. Crowns carry
  foliage clumps at two scales; each tree is turned its own way.
- **Trace.** The forest map pass also lists every tree cell; trees are drawn as one
  instanced screen box each (drawn indirect, the box the tree's world bounds project to),
  and each box sphere-traces only its own tree, writing depth so crowns overlap correctly.
  Normal and occlusion come from the field. `surf_class` 0.92 marks a standing thing for
  the light pass's selective outline and the post pass's cluster cleanup.
- **Band limit** (`px` = metres per art pixel): clumps and tiers fade as they near 2 px;
  boles draw back into the crown below about 8 px tall; a crown under about 4 px fades its
  own lit and shaded sides into the ground's slope normal and the stand's mean shade.
- **Far canopy** (`canopy.wgsl`) is drawn by the ground shader: a height field of
  world-fixed crown-group domes at 192, 96 and 48 m plus the trees themselves as 24 m
  domes, each octave fading in once it spans 2 to 4 px. Each lattice cell shows either its
  traced tree or its canopy patch: the share of traced trees rises from 0 at 1 px of
  lattice to 1 at 2 px, chosen per cell by its seed, so nothing pops as a whole.
- **Shadows** are traced from the sun camera through the same boxes into a 1024² shadow
  map, redrawn only when the view's shadow window or the forest changes.
- **Houses** (`house_fields.wgsl`) are drawn the same way: one box per house, a sphere
  trace of walls, gabled roof and chimney in the house's frame. Eaves and chimney sink into
  the roof below about 2 px; painted details need a pixel to show.

## Next

1. Tree shadows: crisper and longer, readable at valley zoom (the valley reference's
   diagonal conifer shadows); a contact shadow under each trunk.
2. Steep terrain still shows mesh facets as flat posterised polygons (see
   `03-plateau-1200.png` in the project files). Cliffs need an authored treatment.
3. Rivers: thinner and brighter, tapering at the source; drop the green fringe at map zooms.
4. Middle zoom (700 m to 3.5 km), from the step 06 ladder: the ground becomes large flat
   patches with few pixel clusters, so swatches need a coarser set for this band; hills
   read mostly through shadow, and rock patches look like shade (grey-violet) rather than
   stone; a straight canal-like river segment shows south-west of the plateau start.
5. Repaint the swatches by hand; per-tier swatch sets for the map zooms.
