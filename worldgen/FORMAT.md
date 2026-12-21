# Generated World Data Format (`v2`)

Each generated world is written to its own directory containing three files:

1. `world.json` — metadata, presets/parameters, validation report, `plates`, `basins`,
   `places`, `routes` (with exact pixel polylines), `candidate_canals`, `starts`, `parcels`
   and `parcel_edges`.
2. `terrain.bin` — full-resolution planar raster for presentation/rendering
   (default `512 × 256`, **little-endian**, row-major `index = y * width + x`).
3. `terrain_summary.bin` — half-resolution immutable integer grid intended for `sim`
   (default `256 × 128`, ~128 KB, **little-endian**, row-major).

`y = 0` is the northernmost row; `x = 0` is the westernmost column. When `wrap_x` is
true, column `width - 1` connects seamlessly to column `0`.

---

## `terrain.bin`

### Header (32 bytes)

| Offset | Type | Field | Notes |
|--------|------|-------|-------|
| `0..8` | `[u8; 8]` | `magic` | ASCII `SGWTERR1` |
| `8..12` | `u32` LE | `generator_version` | `3` |
| `12..16` | `u32` LE | `width` | Pixels |
| `16..20` | `u32` LE | `height` | Pixels |
| `20..24` | `u32` LE | `flags` | Bit `0`: `wrap_x`, bit `1`: `wrap_y` |
| `24..28` | `f32` LE | `sea_level_m` | Currently `0.0` |
| `28..32` | `u32` LE | `reserved` | `0` |

### Planar arrays (from offset `32`, each length `width * height`)

Total body size is **`82 * width * height` bytes** (`10,747,936` bytes total at `512 × 256`):

| Order | Name | Element | Notes |
|-------|------|---------|-------|
| 1 | `elevation_m` | `f32` | Physical terrain height in metres (`~ -4400..+5000`) |
| 2 | `water_level_m` | `f32` | `0.0` for sea-level ocean; elevated for inland lakes |
| 3 | `bathymetry_m` | `f32` | Water depth in metres (`> 0` in water/lakes, `0` on land) |
| 4 | `slope` | `f32` | Central-difference slope magnitude (metres / pixel) |
| 5 | `temperature_c` | `f32` | Annual mean temperature in °C |
| 6 | `moisture` | `f32` | Normalized annual moisture / precipitation (`0.0..=1.0`) |
| 7 | `wind_x` | `f32` | Unit prevailing wind east component |
| 8 | `wind_y` | `f32` | Unit prevailing wind south component |
| 9 | `flow_accum` | `u32` | Upstream drainage cell count (scales river width) |
| 10 | `basin_id` | `u32` | Connected water basin ID (`0` on land; see `basins` in `world.json`) |
| 11 | `plate_id` | `u16` | Tectonic plate ID (see `plates` in `world.json`) |
| 12 | `flow_dir` | `u8` | D8 downstream direction `0..7` (`E, SE, S, SW, W, NW, N, NE`), `255` = sink/ocean |
| 13 | `material_id` | `u8` | Painterly surface material (`MaterialId` enum below) |
| 14 | `biome_id` | `u8` | Coarse biome (`BiomeId` enum below) |
| 15 | `resource_mask` | `u8` | Resource bitmask (below) |
| 16 | `flags` | `u8` | Cell flags bitmask (below) |
| 17 | `shade_seed` | `u8` | Deterministic per-pixel hash `0..=255` for painterly jitter |
| 18 | `parcel_id` | `u32` | Parcel the cell belongs to (see `parcels` in `world.json`) |
| 19 | `cover` | `u8` | Land cover class (`CoverClass` below) |
| 20 | `canopy` | `u8` | Share of the ground under tree crowns, `0..=255` |
| 21 | `species_a` | `u8` | Dominant tree species (`Species` below), `0` = no trees |
| 22 | `species_b` | `u8` | Second tree species |
| 23 | `species_mix` | `u8` | Share of the dominant species, `128..=255` (`255` = pure stand) |
| 24 | `stand_age` | `u8` | `0` = just disturbed (fire, windthrow, flood), `255` = old growth |
| 25 | `precip_mm` | `f32` | Annual precipitation (mm), with orographic rain and rain shadow |
| 26 | `warm_month_c` | `f32` | Warmest-month mean (°C), including aspect (sun-facing slopes warmer) |
| 27 | `cold_month_c` | `f32` | Coldest-month mean (°C), including frost pockets and exposure |
| 28 | `rock` | `u8` | Bedrock at the surface (`Rock` below) |
| 29 | `deposit` | `u8` | Surface deposit over the rock (`Deposit` below) |
| 30 | `soil_texture` | `u8` | `Texture` below |
| 31 | `soil_base` | `u8` | Base status: `0` strongly acid .. `255` lime-rich |
| 32 | `soil_depth` | `u8` | Soil depth in decimetres (`0` = bare rock) |
| 33 | `drainage` | `u8` | `0` excessive, `1` free, `2` moderate, `3` poor, `4` waterlogged |
| 34 | `flood` | `u8` | `0` never, `1` occasional, `2` frequent, `3` tidal |
| 35 | `landform` | `u8` | Landform element (`Landform` below) |
| 36 | `habitat` | `u8` | Potential natural habitat (`Habitat` below) |
| 37 | `heat_load` | `u8` | Sun exposure from aspect: `0` shaded, `128` flat, `255` sun-facing |
| 38 | `exposure` | `u8` | Wind exposure: `0` sheltered hollow .. `255` bare summit |
| 39 | `cold_pool` | `u8` | Cold-air pooling (frost pocket strength) `0..=255` |

### `MaterialId` (`u8`)

| Value | Name | Value | Name |
|-------|------|-------|------|
| `0` | `DeepOcean` | `11` | `Savanna` |
| `1` | `Ocean` | `12` | `Steppe` |
| `2` | `CoastalShelf` | `13` | `Desert` |
| `3` | `InlandLake` | `14` | `TemperateForest` |
| `4` | `River` | `15` | `TropicalRainforest` |
| `5` | `SeaIce` | `16` | `BorealForest` |
| `6` | `Sand` | `17` | `Tundra` |
| `7` | `Alluvium` | `18` | `HighlandRock` |
| `8` | `Marsh` | `19` | `MountainPeak` |
| `9` | `Grassland` | `20` | `AlpineSnow` |
| `10` | `FarmlandPlain` | `21` | `GlacierIce` |

### `BiomeId` (`u8`)
`0=Ocean`, `1=Lake`, `2=PolarIce`, `3=Tundra`, `4=BorealForest`, `5=TemperateForest`,
`6=Grassland`, `7=Steppe`, `8=Desert`, `9=Savanna`, `10=TropicalRainforest`,
`11=Wetland`, `12=Alpine`.

### `resource_mask` bits (`u8`)
- `1 << 0` `FOOD`
- `1 << 1` `TIMBER`
- `1 << 2` `STONE`
- `1 << 3` `IRON`
- `1 << 4` `COAL` (industrial era, present from turn 1)
- `1 << 5` `OIL` (modern era, present from turn 1 — also on coastal shelves)

### Land cover (`cover.rs`)

What grows on each cell is decided once, in worldgen, so the sim and every renderer agree
(ADR 0023 §7, ADR 0025). The renderer only adds decoration: each tree's exact place and shape.

`CoverClass`: `0=Water`, `1=ClosedForest` (canopy ≥ 60%), `2=OpenWoodland` (25–60%),
`3=Scrub`, `4=Meadow`, `5=Heath`, `6=Wetland`, `7=Bare` (rock, scree, sand, desert),
`8=Ice`, `9=OpenFertile` (open, well-watered floodplain where farming can start, ADR 0025).

`Species`: `0=None`, `1=Spruce`, `2=Fir`, `3=ScotsPine`, `4=Larch`, `5=MountainPine`
(krummholz), `6=Birch`, `7=Oak`, `8=Beech`, `9=Lime`, `10=Aspen`, `11=Willow`, `12=Alder`,
`13=Umbrella` (stone pine, acacia), `14=Palm`, `15=TropicalBroadleaf`, `16=HolmOak`.

A cell is **forest for the rules** when `canopy >= 128`: it is `Forest` in
`terrain_summary.bin` and carries the `TIMBER` resource bit.

### Landscape (`geology.rs`, `landforms.rs`, `climate.rs`, `landscape.rs`)

The world's regional climate is `params.climate` in `world.json` (`ClimateRegime`:
`oceanic` (default), `fjordland`, `continental`, `boreal`, `mediterranean`, `semi-arid`,
`subtropical`, `subarctic`). Within it, variety comes from the site. `habitat` is the
**potential natural** habitat: what the site carries left alone. `cover` (above) is what
actually stands there after disturbance and age.

`Rock`: `0=Granite`, `1=Schist`, `2=Basalt`, `3=Sandstone`, `4=Limestone`, `5=Chalk`,
`6=Shale`.

`Deposit`: `0=Bedrock` (soil formed in place), `1=Peat`, `2=Alluvium`, `3=Colluvium`,
`4=Scree`, `5=Till`, `6=BeachSand`, `7=DuneSand`, `8=Mud` (estuarine), `9=Loess`.

`Texture`: `0=Sand`, `1=Loam`, `2=Clay`, `3=Silt`, `4=Peat`, `5=Stony`.

`Landform`: `0=Water`, `1=Plain`, `2=Floodplain`, `3=ValleyFloor`, `4=Footslope`,
`5=Slope`, `6=Shoulder`, `7=Ridge`, `8=Summit`, `9=Plateau`, `10=Scarp`, `11=Gorge`,
`12=Hollow`, `13=Shore`, `14=SeaCliff`.

`Habitat`:

| Value | Name | Value | Name | Value | Name |
|-------|------|-------|------|-------|------|
| `0` | `DeepSea` | `16` | `MixedBroadleaf` | `32` | `Moorland` |
| `1` | `ShallowSea` | `17` | `BeechWood` | `33` | `Steppe` |
| `2` | `Lake` | `18` | `OakBirchWood` | `34` | `SemiDesert` |
| `3` | `Tarn` | `19` | `PineWood` | `35` | `SaltFlat` |
| `4` | `River` | `20` | `TemperateRainforest` | `36` | `Badlands` |
| `5` | `SeaCliff` | `21` | `MontaneConifer` | `37` | `AlpineMeadow` |
| `6` | `RockyShore` | `22` | `SubalpineScrub` | `38` | `AlpineHeath` |
| `7` | `Beach` | `23` | `Taiga` | `39` | `FellField` |
| `8` | `Dunes` | `24` | `Sclerophyll` | `40` | `Scree` |
| `9` | `SaltMarsh` | `25` | `Maquis` | `41` | `Cliff` |
| `10` | `Mangrove` | `26` | `Garrigue` | `42` | `LimestonePavement` |
| `11` | `Reedbed` | `27` | `DryWoodland` | `43` | `Glacier` |
| `12` | `Fen` | `28` | `SubtropicalForest` | `44` | `Tundra` |
| `13` | `Bog` | `29` | `CalcareousGrassland` | `45` | `SeaIce` |
| `14` | `SwampWoodland` | `30` | `AcidGrassland` | | |
| `15` | `RiparianWoodland` | `31` | `Heathland` | | |

`material_id` and `biome_id` are now derived from `habitat`, so older consumers keep
working.

### `flags` bits (`u8`)
- `1 << 0` `IS_LAND`
- `1 << 1` `IS_COAST`
- `1 << 2` `IS_RIVER`
- `1 << 3` `IS_ESTUARY`
- `1 << 4` `IS_HARBOUR_SITE`
- `1 << 5` `IS_STRAIT`
- `1 << 6` `IS_PASS`
- `1 << 7` `SEASONAL_ICE`

---

## `terrain_summary.bin`

### Header (24 bytes)

| Offset | Type | Field | Notes |
|--------|------|-------|-------|
| `0..8` | `[u8; 8]` | `magic` | ASCII `SGWSUMM1` |
| `8..12` | `u32` LE | `generator_version` | `3` |
| `12..16` | `u32` LE | `summary_width` | Pixels |
| `16..20` | `u32` LE | `summary_height` | Pixels |
| `20..24` | `u32` LE | `flags` | Bit `0`: `wrap_x`, bit `1`: `wrap_y` |

### Planar arrays (from offset `24`, each length `summary_width * summary_height`)

1. `elevation_u8` (`u8`): `0` = water/sea level, `1..=255` = land scaled over `0..5500m`.
2. `terrain_class` (`u8`): `0=DeepWater`, `1=CoastalWater`, `2=InlandWater`, `3=Plains`,
   `4=Forest`, `5=Marsh`, `6=Desert`, `7=Hills`, `8=Mountains`, `9=Ice`. `Forest` comes
   from land cover (`canopy >= 128`), not from the biome.
3. `basin_id` (`u16` LE): clamped water basin ID.

---

## `world.json`

See [`src/types.rs`](src/types.rs) (`WorldManifest`). Key sections:
- `params` & `chosen_seed` — exact parameters and winning retry seed.
  Scale parameters (ADR 0026): `metres_per_cell` (ground distance per cell, default 100), `landform_scale` (hills and valleys across the map, 1.0 = original), `relief` (multiplies all heights and depths) and `latitude_centre` (latitude at the middle of the map, 0 = equator). Heights in `terrain.bin` are always real metres; horizontal distance is `metres_per_cell` per cell.
- `places` — `{ id, kind, x, y, elevation_m, basin_id, capacity, score, resources }`.
- `routes` — `{ id, kind, a, b, length, capacity, risk, seasonal_closure, build_cost, max_elevation_m, path: [[x, y], ...] }`.
- `candidate_canals` — recognized low narrow isthmuses with `path`, `elevation_profile_m`, `estimated_locks`, `estimated_cost`, and `shortcut_ratio`.
- `starts` — candidate start sites with `early_score`, `industrial_score`, `modern_score`, `overall_score`.
- `plates` & `basins` — tectonic plate vectors and water basin metadata.
- `validation` & `stats` — pass/fail checks and aggregate counts.

---

## Parcels

Parcels are small natural areas, the units game state is built on: a few dozen cells of
land, more of water. Land and water never share a parcel. Borders settle along rivers and
ridges where they can; deserts, ice and high mountains get larger parcels.

- `terrain.bin` field `parcel_id` gives each cell's parcel.
- `world.json` `parcels`: `{ id, water, cells, x, y, mean_elevation_m }`, where `(x, y)` is
  a cell inside the parcel.
- `world.json` `parcel_edges`: `{ a, b, kind, length }` for each pair of parcels sharing a
  border (`a < b`), with the border's length in cell sides. `kind` is `Open`, `River`,
  `Ridge`, `Coast` or `Sea`.
