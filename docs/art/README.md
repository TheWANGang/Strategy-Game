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

## Next

1. Ground swatches drawn at art-pixel size (grass, meadow, steppe, soil, sand), sampled
   in world space, to replace the procedural speckle at close zoom (brief 5.2).
2. Trees: authored silhouettes with a lit and a shaded side and a crisp cast shadow
   (brief 5.3). Note that ADR 0028 §4 says "no hand-drawn sprite sheets"; the brief
   suggests sprites or baked impostors. That needs a decision before the work starts.
3. Rivers: thinner, brighter, tapering to 1–2 pixels at the source; drop the green
   fringe at map zooms.
