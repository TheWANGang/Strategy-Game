# Unified World Evaluation Suite (`--world-eval`)

A fast headless evaluation suite that audits both **Correctness** (macro geology/hydrology + sub-cell GPU `synth_at` lattice invariants) and **Intrigue** (adapted for our 36° oblique strategy camera) in a single pass.

## Usage

Build the fast headless binary (no UI / no WebRTC):

```powershell
cargo +1.97.0 build --profile fast --no-default-features --manifest-path worldgen/viewer/Cargo.toml
```

Run the suite on the hardware GPU (Vulkan `HighPerformance`):

```powershell
worldgen/viewer/target/fast/worldgen-viewer.exe --world-eval <out_dir> [preset=continents] [first_seed=4001] [count=2] [w=640] [h=360]
```

Generate annotated visual contact sheets + radial PSD plots:

```powershell
python worldgen/viewer/tools/world_eval/report.py <out_dir>
```

## Environment Knobs

- `EVAL_ZOOMS=close,mid` — subset of zooms (`close`, `mid`, `far`, `plan`); default is `close,mid,far`.
- `EVAL_NO_IMAGES=1` — skips saving site PNG renders (still runs `close` GPU lattice audit and computes frame metrics).
- `EVAL_NO_GPU=1` — fast CPU-only macro metrics sweep (no Vulkan device required).
- `EVAL_NO_DIAG=1` — skips writing `<seed>-diag-{elev,slope,cover}.png`.
- `EVAL_SITES=<sites.tsv>` — reuses exact coordinates from a previous run for A/B comparisons.

## Outputs

- `report.json` — structured per-seed metrics, warnings, PSD curve, slope histograms, and frame stats.
- `summary.tsv` — compact one-row-per-seed scorecard for fast diffing.
- `sites.tsv` — sampled archetype site coordinates (`beach`, `cliff`, `mouth`, `source`, `ford`, `peak`, `plateau`, `wood`).
- `<seed>-diag-{elev,slope,cover}.png` — raw world diagnostic maps.
- `<seed>-sheet.png` — contact sheet produced by `report.py`.
