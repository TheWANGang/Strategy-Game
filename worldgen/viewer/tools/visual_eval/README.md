# Visual Analysis Suite (`--visual-eval`)

Evaluates **rendered clarity, shader hygiene, physics-to-pixel alignment, zoom continuity, and temporal stability** on curated golden sites — deliberately separate from `--world-eval` (geology/hydrology/traversability).

Supports instant shader iteration via `VIEWER_SHADER_DIR`.

## Usage

```powershell
worldgen/viewer/target/fast/worldgen-viewer.exe --visual-eval <out_dir> [preset=continents] [seed=4001] [w=640] [h=360]
python worldgen/viewer/tools/visual_eval/report.py <out_dir>
```

## Key Metrics

- **Clarity & Anti-Noise:** `tex_to_form_ratio`, `orphan_dab_pct`, `checkerboard_pct`, structure tensor `coherence_mean` & `noise_energy_pct`, `quadrant_saliency_cv`.
- **Colour & Value Hygiene:** `val_dark/mid/bright_pct`, `clip_black/white_pct`, `sat_mean/p95`, `hue_clusters`, `palette_5bit`.
- **Projection Integrity:** `sky_hole_pct` (detects ortho ground clipping).
- **Physics-to-Pixel (GPU `LatPoint`):** `water_depth_lum_rho`, `river_flow_alignment`, `false_white_collar_pct`, `normal_light_rho`.
- **Zoom & Temporal:** `zoom_lum_drift` (`close` vs `mid` crop), `pan_diff_pct` (exact integer-art-pixel pan), `flicker_pct` & Valve `contrast_dip_pct`.
- **Water that nothing holds:** `unheld water at N of M shore edges`: a wet dab beside dry ground more than 0.3 m below its surface (a wall of water, or ground left dry under the waterline). Still counts rivers standing above their banks on very steep ground.
