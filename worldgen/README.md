# worldgen (experimental)

Standalone procedural world generator for exploring [ADR 0008](../docs/adr/game-design/0008-generated-geography.md)
and [ADR 0012](../docs/adr/architecture/0012-worldgen-and-sim-boundary.md) on the
`explore/worldgen` branch.

Everything is self-contained in this directory (its own `[workspace]` in `Cargo.toml`)
so the root workspace, `sim`, and CI stay untouched while we experiment.

**Scope:** terrain generation, feature recognition, graph extraction, validation, and
binary/JSON export. **No rendering, no simulation, no networking.**

See [FORMAT.md](FORMAT.md) for the exact binary/JSON schema and
[ADR 0013](../docs/adr/presentation/0013-rendering-generated-worlds.md) for rendering guidance.

## Pipeline

1. **Macro preset shaping** (`archipelago`, `continents`, `inland-sea`, `frontier`).
2. **Static fake tectonics** (domain-warped Voronoi plates with velocity vectors creating
   fold belts, subduction trenches, island arcs, and divergent rifts) + fBm/ridged noise.
3. **Sea-level calibration + light particle hydraulic erosion.**
4. **Hydrology** — Priority-Flood sink filling, connected water basin labeling (ocean,
   inland sea, lakes), D8 flow routing, flow accumulation, river & estuary flags.
5. **Climate & surface** — latitude/elevation temperature, 3-band prevailing winds,
   upwind moisture transport with orographic uplift & rain shadows, Whittaker biomes,
   *Noita*-style `MaterialId`, shade jitter seed, seasonal ice, and causal resource deposits
   (food, timber, stone, iron, industrial coal, modern/offshore oil).
6. **Feature recognition & validation** — harbours (16-ray shelter scoring), river mouths,
   straits, mountain passes, inland hubs, open sea zones, pruned A* routes with exact
   pixel polylines, diagnostic candidate canal isthmuses, and multi-era start fairness checks.

## Running

```powershell
# Generate all four presets into worldgen/out/
cargo run --release --manifest-path worldgen/Cargo.toml -- --preset all --seed 42 --out worldgen/out

# Generate a single preset
cargo run --release --manifest-path worldgen/Cargo.toml -- --preset inland-sea --seed 123 --players 4 --out worldgen/out

# Inspect stats only without writing files
cargo run --release --manifest-path worldgen/Cargo.toml -- --preset continents --seed 7 --no-write

# Run checks & tests
cargo clippy --manifest-path worldgen/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path worldgen/Cargo.toml
```

*(Note: on Windows, ensure your `rustup` toolchain bin directory `~/.cargo/bin` precedes any legacy system Rust install on `PATH`.)*
