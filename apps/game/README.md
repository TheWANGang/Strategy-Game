# The game

The game itself, in a window and in the browser: the generated world drawn as a 2.5D isometric
view ([ADR 0024](../../docs/adr/presentation/0024-rendering-generated-worlds.md)), the
[game of the villages](#the-game-of-the-villages) played in it, and the tools that draw worlds without a window.
It generates worlds in the browser (WebAssembly) and renders them with `wgpu` on **WebGPU**.

It began as a viewer for evaluating generated worlds, in `worldgen/viewer`, and parts of the code
and the docs still call it the viewer. The rules are in [`crates/sim`](../../crates/sim/README.md),
the world generator in [`worldgen`](../../worldgen/README.md).

**Changing what is drawn? Read [RENDERING.md](RENDERING.md) first**: how to keep it fast.

Its own Cargo workspace, like `worldgen`: run `cargo` in this folder, not in the root. CI runs its tests.

## Try it

Published to GitHub Pages from `main`, and from every branch that changes it, by
[`viewer-pages.yml`](../../.github/workflows/viewer-pages.yml). Needs a WebGPU browser:
recent Chrome or Edge, Firefox 141+ on Windows, or Safari 26.

Link to a world with `?preset=frontier&seed=7&size=0` (`size`: 0 = 512×512, 1 = 768×768,
2 = 1024×1024). `&pixels=2` draws one pixel for every 2×2 on the screen (1 to 3, also View > Pixel size):
much faster on a dense (Retina, 4K) screen, and chunkier. The world is drawn about 120 times a
second at most; View > Frame cap has 60 too, which spares the battery on a faster screen.
`&fps=30` sets another cap and `&fps=0` none (natively `VIEWER_FPS=30`). Input still draws at once.

## Controls

- Drag: pan. Right-drag: rotate. Scroll: zoom (the camera tilts lower as you zoom in).
- Q / E: rotate 45°. WASD or arrows: pan. R: home view. O: overlay. Tab: panel.
- Hover a cell for its data (elevation, climate, flags, resources).
- Side panel: preset, seed, size; layer (composite or diagnostic views); relief, terraces,
  grain, sun; strategic overlay (routes, places, starts, shown faintly through terrain).

- View > Railways (or `RAILWAYS=1`): lines between the settlements with trains running on
  them, off by default
  ([ADR 0035](../../docs/adr/presentation/0035-railways-as-a-drawn-layer.md)).
- "Build railways" in the World panel (or `VIEWER_RAIL=1` natively, `?rail=1` in the
  browser): a builder of its own. No lines are generated. Place a station (small, medium
  passenger, medium cargo, medium hybrid, large passenger, large cargo). The ghost shows
  the heading; [ and ] or the Rotate buttons turn it, before placement and on a selected
  station. Stations draw as soon as they are placed. Each station has a connection at
  both ends of its track. While laying track, a ghost shows the
  line, viaducts, embankments and cuttings; the ghost turns red if the curve is too tight
  or the climb is too steep for the distance. Lay track by clicking two station ends
  (the surveyor routes and levels it) or by adding spline handles, then drag handles, and
  set a stretch to earth, bridge or tunnel. Right-click undoes the last track point.
  Copy or save the network as JSON.
- View > People (or `CITIZENS=1`; off by default): roads between the villages, travellers on
  them, villagers about their errands, and passengers where
  railways run ([ADR 0037](../../docs/adr/presentation/0037-people-one-look-many-movers.md)).
- `WARSHIPS=1` (not used in the app yet; no menu entry): an aircraft carrier steaming in open water
  (`src/cdlod/ships.rs`, `art/ships.wgsl`). `--cdlod` and sweep shots take `ship` as a site.
- `SHEEP=1`, `CATTLE=1` or both, with People on (not used in the app yet; no menu entry): beasts on village
  pastures (`src/cdlod/citizens_flock.rs`, `art/sheep.wgsl`, `art/cattle.wgsl`).
  `--cdlod-anim` and sweep shots take `flock0`, `flock1`, ... as a site.
- View > Birds (or `BIRDS=1`; off by default): birds, each kind where it belongs, and close to
  the ground butterflies, thistledown, spring petals and autumn leaves (`src/cdlod/birds.rs`,
  `art/birds.wgsl`). The headless tools take `bird-kite`, `bird-kite2`, ... as a site: rook, gull,
  kite, eagle, goose, swallow, dove, starling, stork or swan.
- Ox carts carry goods on cart roads, in the game of the villages (`src/cdlod/citizens_carts.rs`, `art/wagons.wgsl`).
  In the headless tools `CARTS=1`, with `CITIZENS=1`, makes every road a cart road with all goods on it;
  `--cdlod-anim` and sweep shots then take `cart0`, `cart1`, ... as a site.
- `WOLVES=1` (not used in the app yet; no menu entry): packs of wolves that raid towards the villages (`src/cdlod/citizens_wolves.rs`, `art/wolves.wgsl`).
  `--cdlod-anim` and sweep shots take `pack0`, `pack1`, ... as a site; with `RUST_LOG=info` they print when the pack does what.

## The game of the villages

The game opens on its main menu (`src/menu.rs`): go on, a new game, play together, settings, and the tools for looking at worlds. A new game
starts with a band of settlers (`src/band.rs`) that founds the first village where the player likes, and later more. To try things out,
`VIEWER_TOWN=1` natively or `?town=1` in the browser skips the band and starts in a village that is there. This is the first step of
[ADR 0032](../../docs/adr/game-design/0032-core-gameplay-loop.md). Open posts for jobs (farmer,
tree keeper, herder, woodcutter, hunter, fisher, priest, builder) and put up houses, farms, orchards, animal farms, woodcutter's huts, huntsman's
cabins, docks, churches and a trading post, so that everybody has food of two kinds,
warmth, a home, a church and a trading post. Content villages with a free bed grow.

Its design, how to play it and where it stands: [docs/iulia-demo](../../docs/iulia-demo/README.md).

- Money (`sim::town::market`): the player's treasury pays everybody who works, and gets what people spend at the market
  and a tax on savings. Each village has its own prices, which follow supply and demand. Salaries follow them once a week, unless
  the player sets one. People take the best paid job open to them. All villages share the treasury. Food goes bad.
- Each village has its own people and stock. For 320 grain, 240 wood and 8 idle people it can found
  another in a parcel next to its own (`cdlod/neighbour.rs` finds the places, a small step each frame). One
  with a trading post can send goods to others by road, 200 m a day and as many as the road carries (`sim::town::transport`), and
  traders are drawn on the way (`cdlod/citizens_traders.rs`). A merchant comes with every village founded, and trades between all of them (`sim::town::merchants`). A neighbour that runs itself lives next door from the start (`sim::town::settled`, laid out by `CdlodRenderer::neighbour_village`). V goes to the next village.
- Click a good in the stores to see where it goes in a day, and drag what each kind of workplace and each other town gets
  (`src/town/shares.rs`, `sim::town::shares`). It says beforehand what that would change. What the player has not set goes by itself.
- A parcel has resources, each with its own rule for where it is found (`src/resources.rs`).
  Docks go on shores by water that carries boats, some way off if need be (`cdlod/settlement/docks.rs`), and fish
  the stretch of sea they are sent to (`cdlod/grounds.rs`, `sim::town::fishing`), where their boats are seen (`cdlod/boats.rs`). Boats with goods sail between docks (`cdlod/cargo_boats.rs`, `sim::town::lanes`), also to a village across the water (`cdlod/overseas.rs`). Settlers sail from a dock to shores that no road reaches (`town/voyages.rs`, `sim::town::voyage`). Orchards need fruit (parcels with warm summers). Cabins need hunt (parcels with a large forest). Hunt is used
  up and grows back, but once it is all gone it never does, and the cabins are ruins
  (`Town::is_ruin`; drawn by `ParcelState::condition`).
- Made in a day, fully staffed: farm (4) 18 grain, orchard (4) 12 fruit and 4 wood, hut (2) 10 wood, dock (2) up to 10
  meat, cabin (3) 20 meat. Each person eats one food a day and one more of another kind if there is
  any; each home of four burns one wood. A hut makes less where there
  are fewer trees, a cabin a tenth less for each building within 150 m; hover a plot to see.
- Happy peasants who can read become townsfolk once a house is made into a townhouse for them. That opens
  the bakery, brewery, alehouse, workshop, iron mine, blacksmith and schoolhouse.
  Quarries need stone (parcels with hills), mines iron (some with mountains). Tools double farms and
  quarries.
- A cider press (2 cider makers) makes 40 cider a day out of 10 fruit, and a brewery as much beer out of 10 grain.
  A bakery (2 bakers) makes 24 bread out of 12 grain: one more kind of food, where there is no fruit.
- An animal farm (2 herders) makes 10 meat a day out of 3 grain for each. Animals get only what is
  left when 5 days' grain is put by for people.
- Farms, orchards, animal farms, churches and trading posts cost wood. Asking for more farmers, keepers or herders than
  there are places starts a farm by itself, which they build; there is a switch for it.
- A church needs priests who can read. If nobody can, one at a time teaches themself; after that
  the church teaches one in ten of those it serves. Each level of education makes people work
  10% faster in any job (only teachers go beyond the first); they are given work first.
- People are groups, not individuals: everybody with the same class, education and job is one
  entry with an amount ("Who does what" in the ledger). A need's bar settles at the share of people who
  have it met.
- Food, warmth and a home are needs; a second kind of food, a church, drinks and a trading post wants. Needs make 35% of
  happiness and wants the rest. Below 50% people work 10% slower, below 25% 20%; from 50%
  newcomers come, and from 75% people learn at church.
- People without work gather their own food and wood, and those who go hungry or cold in a job quit to do the same. Only
  those who go without a need for some two weeks leave; the ledger says who and when.
- Building graphics are placeholders: whatever the renderer already had.
- On a window 900 points wide or more the interface (`src/town/desk.rs`) has the town's panel, tabs that open
  windows, a drawer with the buildings, banners of the player's towns, the clock and a map. Below that it is the ledger
  (`src/town/ledger.rs`), whose pages the windows show too.
- The camera decides which town is turned to (`TownPlay::look_at`): the one in the middle of the view, and none from
  600 m of half width up or where nobody lives. Then a summary of all towns takes the panel's place, and close to the
  ground a card tells what a new town there would have and be joined to.
- Everything wears the dress of the town turned to (`Dress` in `src/style.rs`): colours, paper and trim. Until towns
  have a culture it goes by the climate of their parcel (`src/climate.rs`). The settings (the cog by the clock) have the
  interface's size (90% unless chosen, 100% on a phone), which is kept between visits, and a choice of dress for trying them out, which is not. A test checks
  that all text has a contrast of 4.5 to 1 in every dress. `cargo test --profile fast draws_the_interface -- --ignored`
  draws the pages and dresses to `target/ledger`, without a GPU.
- The clock tells the time of year, with 12 days to a season, and the world shows it (`src/cdlod/season.rs`), in twelve looks a
  year: light green leaves, heather in flower, trees that turn and stand bare, stubble and plough, faded grass. Snow lies by
  how cold each place gets (`winter_snow` in `art/weather.wgsl`): a dusting in a mild valley, a white village in a cool one.
  Without the village game it is summer, or what `TREE_SEASON` says (`winter`, `"late autumn"`).
- Views of the map (`src/town/views.rs`) lay one thing at a time over the world and the map in the corner. A view is one texture
  that the interface draws over the finished picture, and costs nothing while none is open. Which water carries a boat is
  worked out in `src/waterways.rs`.
- With no tool in hand, a click or a tap on a building opens a card on how it is doing (`src/town/workplace.rs`): who works there, what
  they make, use and are paid, what is in store, and what holds it back. The rules count people by job and goods by village, so where
  there are several of a kind the card gives figures for all of them together, and says so. A click on open ground or Esc closes it.
- It is played in slow real time, a day every 10 seconds: Space pauses, 1 to 3 set the speed (1×, 3×, 10×). `src/town/watch.rs` slows time down when something goes wrong, and looks after a player who has stepped away. Settings has turns instead (`src/town/turns.rs`): Enter starts one and ends it. Pick a building, then click a marked plot;
  right-click, Esc or a tap on the seal puts the tool away. A building that cannot go up anywhere yet
  says why on its button, and in full with what would help when it is picked (`src/town/reasons.rs`).
- The cards by the clock, or C, deal you four secret ambitions, of which you keep two and throw the others away. After that they show yours.
  Once most can be fulfilled the game is to open with the deal again (`DEALT_AT_START` in `src/town/ambitions.rs`). A bell rings when anybody fulfils one, and the first to
  fulfil both ends the game: all cards are turned over, and you can carry on in the same world. The rules
  are `sim::ambition`, the cards `src/town/ambitions.rs` and `src/town/hand.rs`, their pictures `tools/gen_ambitions.py`. Most cards wait for rules that do not exist yet
  and say so (`Ambition::waits_for`); "Try the ambitions" in the World panel (Tab) fulfils them by hand.
  `cargo test --profile fast draws_the_ambitions -- --ignored` draws them to `target/ledger`.
- The signpost by the clock, or N, hides the names over the world: buildings, villages, merchants and goods on the
  road. A building under the pointer still says what it is, and a tool in hand still shows what it needs.
- The rules are `sim::town` (`crates/sim/src/town`), one tick a day; `src/town.rs` is the
  clock and the clicks, `src/town/desk.rs` and `src/town/ledger.rs` the interface, `src/town/hall.rs` its page of the guild hall. Buildings go on the plots the settlement was planned with
  (`Settlement::clear_for_game`, `CdlodRenderer::set_parcel`). How wooded a plot is comes from
  worldgen's canopy (`trees_round`).
- The people to be seen are the village's own (`TownPlay::new_folk`, `CdlodRenderer::set_folk`): one
  for each, at their job, by a clock that stops with the game. The world's other roads and all
  travellers are left out.
- "Nobody knows the land yet" for a new game, `?unknown=1` or `VIEWER_UNKNOWN=1`: a new game shows only the land near the first village,
  and a cloud covers the rest (`src/cdlod/unknown.rs`, its look in `art/unknown.wgsl`). "Send scouts" by the buildings sends two people
  without a job: click the ground to send them, Shift-click to go on from there, drag the way to go by somewhere else. They
  find their way by what has been seen, and each evening go round what turned out to be in it. The rules are
  `sim::town::scouts`, the rest `src/town/scouts.rs`. A band sees the land in the same way before it settles, and parties on
  foot share their controls (`src/lead.rs`). The more land has been seen, the further out the view goes (`Camera::stay_near`). Off unless asked for.
- Several can play in one world, from their bands on: as many as a room takes (`protocol::MAX_PEERS`, 8 for now). They meet in a lobby
  (`src/menu.rs`, `net::client::Phase`), where the host chooses the world. Each starts on land of their own, worked out from the world
  alone (`src/starts.rs`). Each has a `County` of their own with their villages and neighbours. The others' are in it too, as pictures sent
  every evening (`src/town/together.rs`, `sim::town::others`; `Village::whose` tells who has it and its number there); only goods cross
  over. Of another player's town only the name and what stands there can be seen (`TownPlay::is_closed`). This is a matter of what is
  shown: the other games do get its figures. Each saves their own game, with the room and who else played, so that they find each
  other again. New players are let in by whoever is there with the lowest seat, so it goes on when the host leaves. The words go over
  the same mesh as the shared table (`net::client::Msg::Piece`), signed with a key made for each visit. This needs the `net` feature,
  which the browser build has. To try it natively, run `cargo run -p signaling`, then the game several times with `--features net` and
  `VIEWER_SIGNAL=ws://127.0.0.1:9000`, and join by the room's name under "Play together".
- It saves itself every few seconds and when the page is left or covered, in the browser's storage for this page (natively
  in the app's folder), and opens again paused where it was. The main menu has a new game, which keeps the last one, and the way
  back to it. A save holds the state and not the orders (`src/town/save.rs`, `src/saves.rs`), so later rules go on with
  it: what is new starts as in a new game, and buildings move if their village is laid out differently. Something new in
  the state needs `#[serde(default)]`, and something renamed `#[serde(alias = "...")]`; the tests open saves of older
  builds. A band is saved too, before it settles. A game stays in the browser it was played in.

## Run locally

```bash
cargo install trunk            # once
cd apps/game
trunk serve --release          # then open http://127.0.0.1:8080
```

Natively (same code, Vulkan/Metal/DirectX):

```bash
cargo run --release --manifest-path apps/game/Cargo.toml -- continents 42
```

`VIEWER_PROFILE=1` prints where the window's frames spend their time, every two seconds.

Tests (shader validation, and reading a generated world through the format):

```bash
cargo test --release --manifest-path apps/game/Cargo.toml
```

## View dumps

A view dump (`*.view.json`) holds everything the renderer needs to draw one frame again: the
world's recipe and a fingerprint of it, the camera as asked for and every value derived from
it (pixel-snapped target, floating origin, view and sun matrices, shadow, tile and tree
windows, art pixel, animation time, season), borders and the regions behind them, the
environment switches the renderer reads, the build, shader and palette hashes, and the
picture's hash.

- Window: **F9** or View > Dump view (native: `view-dumps/view-<ms>.view.json` + `.png`; in
  the browser the json goes to the clipboard and the console).
- `--cdlod out.ppm ...` writes `out.ppm.view.json` beside the picture.
- Any headless tool with `VIEW_DUMP_DIR=dir` writes every frame it renders as `dir/NNNN.png` +
  `dir/NNNN.view.json` (visual and world evals, sweeps, animations).

Replay one, cold:

```bash
cargo run --release --no-default-features --manifest-path apps/game/Cargo.toml -- --view-replay dump.view.json [out.png]
```

It regenerates the world, draws the frame and compares the world fingerprint, every derived
value and the picture (with a diff image when the original is beside the dump). It prints
`REPRODUCED`, or `GAP:` and each difference the dump doesn't explain (exit code 3): state the
frame depends on that the dump doesn't hold yet.

With `VIEW_LATTICE=out.csv` a replay also writes the frame's ground points (bed, water level,
bank distance, flow, white water), to measure what a picture only shows.

## River close-ups

`strategy-game --anim-ab out_dir --a <viewer dir> [--b <viewer dir>] [--sites cascade,bend]
[--zooms 20,60] [--seconds 4] [--fps 12] [--size 640x360] [--seed 42]` animates river reaches
with two sets of shaders side by side (A left, B right; the built-in ones where none is given)
and prints how fast the water's pattern is seen to move against how fast the water flows.
Open `out_dir/index.html` to watch them. A worktree of another commit serves as a side; both
sides share this build's engine, so compare shaders, not Rust changes.

`--weather-a clear --weather-b storm` sets each side's weather: clear, cloudy, overcast, rain,
storm or snow. Anywhere else, `VIEWER_WEATHER=storm` or the View > Weather tick box does.

`EVAL_RIVERS=1` adds river close-ups to `--world-eval` (`EVAL_RIVERS=only` skips the rest): one
reach of each kind (steepest, cascade, gentle, head, bend, confluence, widest, mouth, and the
reach nearest a view dump's target with `EVAL_DUMP=dump.view.json`) at half-widths of 60, 20
and 8 m, as `<seed>-river-<kind>-<zoom>.png`. For each it prints the share of the shoreline
where water stands more than 0.5 m above the dry ground beside it.

## How it works

- `world.rs` reads `terrain.bin` and `world.json` exactly as
  [`FORMAT.md`](../../worldgen/FORMAT.md) describes. Even in-browser generation goes through the
  encoded format, so the format stays the contract.
- `stylized.rs`: the rendering engine, independent of egui. It draws the world as a smooth
  mesh at about 330 pixels tall and scales it up in whole pixels.
  - `stylized.wgsl`: light falls into four bands whose colours shift hue: shadows go
    blue-violet, light goes warm. Small clumps of texture push light across band edges, so
    it reads as painted. Sun shadows come from a shadow map fitted around the view.
    - Trees are a trunk plus about 30 small camera-facing leaf cards. Each card is lit as
      part of one rounded crown and as a small clump of its own.
    - Rivers are ribbons along smoothed, slightly meandering courses.
    - Diagnostic layers swap the terrain colours for flat data colours.
  - `stylized_post.wgsl`: soft outlines in a darker, cooler shade of the object's own
    colour (never black), highlights on ground creases, haze with distance, sky, a slight
    vignette.
  - `stylized_overlay.wgsl`: routes and places, drawn once faintly through terrain and once
    against the scene's depth.
  - When trees would be under about 7 pixels per cell, they turn into a canopy texture.
- `renderer.rs`: settings and helpers shared by the engine, the UI and snapshots.
- `snapshot.rs`: renders one frame natively, without a window, for checking the look:
  `cargo run --release -- --snapshot out.ppm continents 42 45 8` (preset, seed, rotation,
  zoom; `SNAPSHOT_LAYER=3` or `SNAPSHOT_OVERLAY=1` for layers and the overlay; `SNAPSHOT_REGIONS=1`, plus `SNAPSHOT_PARCELS=1`, for the dummy region and parcel borders). Uses any Vulkan device, including Mesa's software driver.
- `app.rs`: the egui tool UI. The renderer doesn't depend on egui.
