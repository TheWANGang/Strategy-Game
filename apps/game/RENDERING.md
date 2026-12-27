# Writing fast rendering code

Read this before you add to or change anything the viewer draws. Most of it was learnt by
making the renderer fast after the fact
([the job board](https://github.com/TheWANGang/Strategy-Game/issues/22)), which cost far more
than writing it this way would have. The look itself is a separate matter: see
[art/README.md](art/README.md).

The slowest machine we have measured is a MacBook Neo. Full screen there is 2816x1762, five
million pixels. 60 frames a second leaves 16.7 ms for everything, and we are not there yet:
at that size a still view takes 21 to 31 ms. Treat every millisecond as already spent.

## First, do not pessimise

This is not a call for clever code. It is a call not to make the GPU do work that nobody asked
for. Most of our wins came from deleting such work, and the pictures stayed the same.

Before you add a pass, a texture read, a buffer or a layer of detail, answer four questions in
the pull request:

1. **Who sees it?** At which zooms, and how large on screen? Below about two dabs it is noise.
   Fade it out and then skip the work, not only the result.
2. **What does it cost where it is not seen?** Off screen, behind a house, in clear weather, at
   the far zoom: the answer should be nothing.
3. **Can something we already have carry it?** A spare channel, an existing pass, a colour worked
   out once per dab. An extra pass is the last resort.
4. **What did you measure?** The cost in ms, on a real GPU, still and zooming.

If nothing in the game needs it yet, leave it out. Extra rendering is easy to add later and very
hard to notice missing. Do not add quality settings, fallbacks or effects "for later" either.

## How a frame is made

| Pass (name in the profile) | Works per | Runs |
|---|---|---|
| `lattice expand`: synthesise ground points | point | when ground enters, or the zoom steps |
| `ground look`: material and normal | dab | when its look goes stale; water every other frame |
| `tree parts`, `prop sites` | object | when the view changes |
| `shadow` | triangle | when the shadow window moves, or what stands in it changes |
| `ground light`, and which grass tufts show | dab | when light or shadow changed there |
| `things`, `things blocks`: trees, houses, props, into an atlas | dab | after a zoom, a turn or a change to what stands there; in a pan, only for the strip that comes into view |
| `things light` | dab | every frame |
| `gbuf`: what each pixel shows, and whatever moves by itself | pixel | every frame |
| `light` (compose): borders, weather, fire | pixel | every frame |

The further down this list, the more often the code runs. **Move work up it.** One dab is nine
pixels at the default size, so the same line costs nine times as much per pixel as per dab, and
the ground's passes need not run at all in a still view.

## Rules, and what taught us each

**Count the texture and buffer reads per pixel.** They set the cost of the full-screen passes on
the Neo, not the size of what is read. Packing the G-buffer from 28 to 20 bytes a pixel saved
nothing, and the one extra read it needed cost about 1.5 ms. Replacing nine depth reads per pixel
by a look at a small map of busy tiles took `gbuf` from 9.0 to 6.6 ms.

**Work out nothing that cannot be seen.** Cull before the expensive part, on the CPU or in a
compute pass. Up to half of the ground's window was corners outside the view. Grass judged
130,000 sites at six vertices each, on screen or not; one compute pass now lists the tufts that
show, and the draw is indirect.

**Keep what has not changed.** Give every result a key made of all it depends on, and redo only
what is stale. One walking villager used to light the whole ground again, every frame; now only
the ground that their shadow touches. A house going up used to do that and make every tree again
too, wherever it was; now a settlement says where it has changed (`Settlement::take_changes`), and
only that ground is renewed. Anything new that settlements draw has to be told there. If a result
depends on the exact zoom or on the clock, it is never kept: ask whether it has to.

A pan is not a change. The picture moves by whole pixels (`snap_to_pixels`), so what was drawn for
the last frame is still right, a few pixels along. The things atlas is a ring that scrolls with the
view (`things.rs`). What you draw into it may depend on the place in the world and on the zoom, but
not on where the view looks, or it will show a seam. If it can change by itself, it belongs in
`ThingsKey` in `mod.rs`, or with what moves.

**Let nothing arrive all at once.** A steady 20 ms feels better than 12 ms with spikes of 80.
Work that a zoom or a turn makes stale is spread over frames, block by block (`GroundSpread`),
with the old result shown until then. Where the spacing of the ground doubles or halves, points,
looks and light are carried over so that they can wait their turn too. Results that must agree with each other, such as shadows on
neighbouring blocks, may not be spread: half old and half new shows as a chequerboard.

**Never drop content to fit a budget.** A full buffer has to mean coarser, not missing. Our
ground lost the top and bottom of the view on big screens because a cap cut it off. Write the
test that says everything in view is there, for every screen size and zoom.

**Compile branches out.** For rare features (fire, fog, rain) build a second pipeline with an
`override` constant and choose it on the CPU, as `Compose` in `src/cdlod/mod.rs` does. A branch
that is never taken still costs registers.

**Make rare pipelines when they are first needed.** Every pipeline made at start-up holds up the
first picture, most of all in the browser. What is off by default (trains, ships, people, birds,
weather) gets its pipelines in `Forest::make_ready` or beside its first use. What ordinary play
always needs stays at start-up, so that nobody meets a pause.

**Remember that Apple GPUs draw in tiles.** `discard` and writing depth in a fragment shader stop
them from skipping hidden pixels, so draw such things last and small. Draw what hides the most
first. Each extra full-screen pass loads and stores the whole picture again. Heavy vertex work
and many tiny triangles cost more there than on a desktop card.

**Mind memory in the browser.** Dropping a `wgpu` buffer does not free it there until the garbage
collector runs: call `destroy()` on large ones. Grow buffers in steps with room to spare, never on
every frame of a zoom. WebGPU promises only 128 MB for one storage binding and 8 storage buffers a
stage.

## Measure, do not guess

Several of our guesses were wrong, and only measuring told us.

**While playing** (native only), a line every two seconds with FPS, zoom and ms by pass:

```bash
VIEWER_PROFILE=1 cargo run --release
```

**Before and after**, the same route through two builds, with times by pass and whether the
pictures differ:

```bash
python3 tools/perf.py run out/mine <old viewer> <new viewer> --rounds 2 --regions --spread 8,8,2 --sites start,wood --zooms 22,70,300,5848 --moves still,pan,zoom,zoom-in --frames 14 --fps 20 --size 2816x1762 --no-hash
```

- **Leave out `--no-hash` and pass `--spread 1,1,1`** to check pictures. A pure speed-up should
  differ in no frame at all. With the spread on, frames may differ a little while moving.
- **Measure at the size people play.** The missing ground above never showed at 960x600. Check
  the closest zoom (22 m), 70 m, a middle one and the furthest, at 2816x1762.
- **Look at zooming and turning, and at the worst frame**, not only at the mean of a still view.
- **Measure a village at work too** (`--moves build`: a house goes up). In play something is nearly always being built.
- **Only a real GPU counts.** Software renderers are good for comparing pictures and poor for
  timing: one change that saved 60% there saved 3% on the Neo.
- **Look at the pictures too**, and make sure that they show what you changed. A check of light
  on land proves nothing if the scene is all water.
- One change at a time, and quote numbers with the machine, the size and the zoom.

## Before you open the pull request

- [ ] The four questions above are answered for anything new that is drawn.
- [ ] No new per-pixel read that could be per dab, per tile or per frame.
- [ ] Nothing new runs in a still view, off screen, or at zooms where it cannot be seen.
- [ ] Before and after times are quoted: still, panning and zooming, near and far, at 2816x1762.
- [ ] Pictures are the same, or the change is meant and shown.
- [ ] Tests pass, and it builds for `wasm32-unknown-unknown`.
