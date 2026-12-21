# Look audit

Measures whether the viewer feels like a real place while the camera moves. Each check
asks a question a player would notice without being told:

| # | Check | Measured by | Pass bar |
|---|-------|-------------|----------|
| 1 | Nothing stays fixed to the screen while panning (LOD squares, seams) | `panheat-*.png`: change per screen pixel across aligned pan steps | no straight or closed bright shape |
| 2 | The picture does not jump while zooming | `zoom[].pop`: overlap error of each 10% zoom step over the median | every step ≤ 1.5 |
| 3 | The pixel grain stays steady | `frames[].edges` and the art scale per zoom | one art scale, or changes too small to see |
| 4 | Things on the ground stay put while zooming | code review: what scales or moves with zoom | nothing on the ground moves |
| 5 | Sizes agree with each other | code review: drawn size against real size | one shared exaggeration, under ~2× |
| 6 | The view angle feels like land | pitch per zoom, `frames[].void` | void < 5% |
| 7 | Colours sit with the references | `frames[].sat`, `lum_std` against `refs` | sat 0.38–0.51, spread 37–57 |
| 8 | Pixels are crisp and on palette | `frames[].colours` (5-bit bins) | close to the palette size (~150) |
| 9 | Every turn looks right | `turn*` frames, by eye | no seam or lighting flip |

## Run

Needs a Vulkan adapter (in a cloud container: `apt-get install mesa-vulkan-drivers`), and
Python with numpy, scipy and Pillow. About 2.5 minutes for 138 frames on lavapipe.

```bash
cargo build --release --manifest-path worldgen/viewer/Cargo.toml
cd /tmp/audit
python3 $REPO/worldgen/viewer/tools/look_audit/make_shots.py shots.txt
$REPO/worldgen/viewer/target/release/worldgen-viewer --cdlod-sweep shots.txt frames continents 42 1280 720 start
python3 $REPO/worldgen/viewer/tools/look_audit/metrics.py shots.txt frames out path/to/refs
```

`out/metrics.json` holds every number; `out/panheat-*.png` are the pan heatmaps (a seam
shows as a bright line or shape that stays put). The sweep renders through `render_live`,
the same path the interactive viewer uses, but with no input smoothing or frame timing, so
it says nothing about frame rate.
