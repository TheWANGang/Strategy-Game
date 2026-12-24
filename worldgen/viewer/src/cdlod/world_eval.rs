//! Unified fast worldgen + synthesized-surface evaluation suite (`--world-eval`).
//!
//! Combines macro geological/hydrological correctness, grid-bias audits, contextual
//! traversability histograms, sub-cell GPU `LatPoint` (`synth_at`) lattice checks,
//! and oblique-camera intrigue metrics (2D radial PSD, topographic prominence,
//! Horton/Strahler drainage hierarchy, shoreline fractal dimension, spatial novelty
//! JSD, and rendered frame palette/edge richness) into a single fast headless pass.

use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use glam::DVec3;
use serde::Serialize;

use super::config::ScaleConfig;
use super::ground::LatPointCpu;
use super::river_sdf::{RiverSegment, drawn_at, extract_river_network};
use super::tools::{cell_tan_slope, pick_focus_site};
use super::{CdlodRenderer, MAX_RIVER_SEGMENTS, NO_WATER};
use crate::world::{self, RouteKind, Terrain, World, flags};

const D8_DX: [i64; 8] = [1, 1, 0, -1, -1, -1, 0, 1];
const D8_DY: [i64; 8] = [0, 1, 1, 1, 0, -1, -1, -1];

/// `MAT_ROCK` in `art/materials.wgsl`.
const MAT_ROCK: u32 = 5;

#[derive(Debug, Clone, Serialize)]
pub struct SuiteReport {
    pub preset: String,
    pub seeds: Vec<SeedReport>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SeedReport {
    pub seed: u64,
    pub world_w_km: f32,
    pub world_h_km: f32,
    pub gen_ms: u64,
    pub eval_ms: u64,
    pub status: String,
    pub warnings: Vec<String>,
    pub correctness: CorrectnessReport,
    pub intrigue: IntrigueReport,
    pub sites: Vec<SiteReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CorrectnessReport {
    pub river_reach_water_pct: f32,
    pub river_segment_count: usize,
    pub uphill_river_segments: usize,
    pub stranded_mouths: usize,
    pub mouth_pinch_inversions: usize,
    pub lake_count: u32,
    pub terrain_d8_bias: f32,
    pub river_d8_bias: f32,
    pub local_ring_anomalies: usize,
    pub max_local_ring_score: f32,
    pub isolated_sea_spikes: usize,
    pub major_river_km_per_100km2: f32,
    pub slope_bands: Vec<SlopeBandStats>,
    pub routes_total: usize,
    pub land_road_max_slope_deg: f32,
    pub pass_max_slope_deg: f32,
    pub subcell: Option<SubcellAudit>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SlopeBandStats {
    pub band: String,
    pub cells: usize,
    pub lt_10_pct: f32,
    pub b10_25_pct: f32,
    pub b25_40_pct: f32,
    pub gt_40_pct: f32,
    pub p50_deg: f32,
    pub p90_deg: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct SubcellAudit {
    pub lattices_checked: usize,
    pub dabs_checked: usize,
    pub beach_dabs: usize,
    pub subcell_beach_cliff_pct: f32,
    pub subcell_water_step_glitches: usize,
    pub subcell_deep_water_speckle_pct: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct IntrigueReport {
    pub psd_beta: f32,
    pub psd_ring_spike_db: f32,
    pub psd_ring_spike_k: usize,
    pub psd_curve: Vec<[f32; 2]>,
    pub prominent_peaks_180m_per_100km2: f32,
    pub prominent_peaks_350m_per_100km2: f32,
    pub max_prominence_m: f32,
    pub max_strahler_order: u8,
    pub mean_strahler_rb: f32,
    pub coast_fractal_dim: f32,
    pub jsd_500m: f32,
    pub jsd_2km: f32,
    pub jsd_6km: f32,
    pub novelty_ratio_6km_500m: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct SiteReport {
    pub name: String,
    pub x_m: f32,
    pub z_m: f32,
    pub elev_m: f32,
    pub slope_tan: f32,
    pub frames: Vec<FrameMetrics>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FrameMetrics {
    pub zoom: String,
    pub file: String,
    pub palette_colours_5bit: usize,
    pub lum_std: f32,
    pub sat_mean: f32,
    pub edge_density: f32,
    pub shadow_share: f32,
}

pub(super) fn big_buffers(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let a = adapter.limits();
    wgpu::Limits {
        max_storage_buffer_binding_size: a.max_storage_buffer_binding_size,
        max_buffer_size: a.max_buffer_size,
        ..wgpu::Limits::default()
    }
}

/// CLI:
/// `worldgen-viewer --world-eval <out_dir> [preset=continents] [first_seed=4001] [count=2] [w=640] [h=360]`
///
/// Env knobs:
/// - `EVAL_ZOOMS=close,mid,far` (default; also supports `plan`)
/// - `EVAL_NO_IMAGES=1` (skips writing rendered PNG snapshots)
/// - `EVAL_NO_GPU=1` (macro CPU-only mode; skips rendering and sub-cell GPU lattice audit)
/// - `EVAL_NO_DIAG=1` (skips writing diagnostic elevation/slope/cover PNGs)
/// - `EVAL_HABITATS=1` adds a near and a middle view of every habitat the world has
/// - `EVAL_STEEP=1` adds the steepest places from all eight sides, with the share of each
///   picture that shows no ground (any at all is a fault)
/// - `EVAL_LAKES=1` adds lakes, their outlets and stretches of coast (`shore_sites`)
/// - `EVAL_SITES=<sites.tsv>` (reuses exact site coordinates for A/B comparison)
/// - `EVAL_DUMP=<dump.view.json>` (evaluates the dump's world instead of the seed list: its
///   preset, seed, players, room and shape; adds a `dump` site at the frame's target and
///   renders the dumped frame itself as `<seed>-dump-view.png`)
/// - `EVAL_RIVERS=1` adds close-ups of the streams as drawn (`river_closeups`), looking up
///   each from below at half-widths of 60, 20 and 8 m, as `<seed>-river-<site>-<zoom>.png`,
///   and measures their shorelines; `EVAL_RIVERS=only` renders nothing else
pub fn run_world_eval(args: &[String]) -> Result<(), String> {
    let t_suite = std::time::Instant::now();
    let out_dir = args.first().ok_or("missing out_dir")?.clone();
    let preset = args.get(1).cloned().unwrap_or_else(|| "continents".into());
    let first_seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(4001);
    let count: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2);
    let w: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(640);
    let h: u32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(360);

    let no_images = std::env::var_os("EVAL_NO_IMAGES").is_some();
    let no_gpu = std::env::var_os("EVAL_NO_GPU").is_some();
    let no_diag = std::env::var_os("EVAL_NO_DIAG").is_some();
    let only_zooms: Vec<String> = std::env::var("EVAL_ZOOMS")
        .ok()
        .map(|s| {
            s.split(',')
                .map(|z| z.trim().to_string())
                .filter(|z| !z.is_empty())
                .collect()
        })
        .unwrap_or_else(|| vec!["close".into(), "mid".into(), "far".into()]);
    let rivers = std::env::var("EVAL_RIVERS").ok().filter(|v| v != "0");
    let rivers_only = rivers.as_deref() == Some("only");
    let reuse_sites_path = std::env::var("EVAL_SITES").ok();
    let dump: Option<super::view_dump::ViewDump> = match std::env::var("EVAL_DUMP") {
        Ok(path) => {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("EVAL_DUMP {path}: {e}"))?;
            let d: super::view_dump::ViewDump =
                serde_json::from_str(&text).map_err(|e| format!("EVAL_DUMP {path}: {e}"))?;
            if d.recipe.is_none() {
                return Err(format!("EVAL_DUMP {path}: the dump has no world recipe"));
            }
            Some(d)
        }
        Err(_) => None,
    };
    // The worlds to evaluate: the dump's, or `count` seeds from `first_seed` (6 players, Normal room).
    let recipes: Vec<super::view_dump::WorldRecipe> = match &dump {
        Some(d) => vec![d.recipe.clone().expect("checked above")],
        None => (first_seed..first_seed + count)
            .map(|seed| super::tools::recipe(&preset, seed))
            .collect(),
    };

    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;

    let gpu = if no_gpu {
        None
    } else {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        }))
        .map_err(|e| format!("no adapter: {e}"))?;
        let info = adapter.get_info();
        println!("world-eval GPU: {} ({:?}, {:?})", info.name, info.backend, info.device_type);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("world eval"),
            required_limits: big_buffers(&adapter),
            ..Default::default()
        }))
        .map_err(|e| format!("no device: {e}"))?;
        Some((device, queue))
    };

    let zooms: [(&str, f32, f32); 4] = [
        ("close", 350.0, 36.0),
        ("mid", 1400.0, 36.0),
        ("far", 5000.0, 36.0),
        ("plan", 2500.0, 80.0),
    ];
    let subcell_sites: HashSet<&str> = ["beach", "mouth", "ford", "peak"].into_iter().collect();

    let mut sites_tsv = String::from("seed\tsite\tx_m\tz_m\telev_m\tslope\n");
    let mut summary_tsv = String::from(
        "seed\tstatus\twarns\triver_ok%\tuphill\tstranded\tpinch\td8_terr\td8_riv\t\
         rings\tring_max\tspikes\triv_km_100km2\t\
         beach_cliff%\twater_step\tdeep_speckle%\tpsd_beta\tring_db\tpeaks350\t\
         strahler_max\tstrahler_rb\tcoast_fd\tjsd_500m\tjsd_6km\tnovelty\n",
    );
    let mut seed_reports = Vec::new();

    for recipe in &recipes {
        let seed = recipe.seed;
        let preset = &recipe.preset;
        let t_gen = std::time::Instant::now();
        let world = world::generate(preset, seed, recipe.players, recipe.room, &recipe.shape)
            .map_err(|e| e.to_string())?;
        if let Some(d) = &dump {
            let print = super::view_dump::WorldPrint::of(&world, d.world.river_segments);
            if print.terrain_fnv != d.world.terrain_fnv {
                println!(
                    "EVAL_DUMP: this world's terrain differs from the dump's ({} vs {}): the generator changed since",
                    print.terrain_fnv, d.world.terrain_fnv
                );
            }
        }
        let gen_ms = t_gen.elapsed().as_millis() as u64;
        let t_eval = std::time::Instant::now();
        let scale = ScaleConfig::default();
        let (ww_m, wh_m) = scale.world_size_m(world.terrain.width, world.terrain.height);

        let (river_segs, _mouths, _) = extract_river_network(&world, &scale, MAX_RIVER_SEGMENTS);

        let mut correctness = evaluate_correctness(&world, &scale, &river_segs);
        let intrigue = evaluate_intrigue(&world, &scale);

        if !no_diag {
            write_diagnostic_maps(&out_dir, seed, &world, &scale)?;
        }

        let mut sites = match &reuse_sites_path {
            Some(path) => load_sites_tsv(path, seed, &scale)?,
            None => pick_world_sites(&world, &scale, seed),
        };
        if let Some(d) = &dump {
            let t = &world.terrain;
            let cx = ((d.frame.target_m[0] / scale.cell_m) as usize).min(t.width - 1);
            let cy = ((d.frame.target_m[2] / scale.cell_m) as usize).min(t.height - 1);
            sites.insert(0, ("dump".to_string(), cx, cy));
        }

        let mut site_reports = Vec::new();
        let mut subcell_acc = SubcellAccum::default();
        let mut shores: Vec<(&str, ShoreAudit)> = Vec::new();

        if let Some((device, queue)) = &gpu {
            let mut renderer = CdlodRenderer::new(device, scale);
            renderer.load_world(device, queue, &world);
            renderer.set_recipe(recipe.clone());
            // Judge the rivers as they are drawn, not as first extracted.
            correctness = evaluate_correctness(&world, &scale, renderer.drawn_rivers());

            // `EVAL_STEEP=1`: the steepest places from all eight sides, and how much of each
            // picture shows no ground. (They lie well inside the world, so any is a fault.)
            if std::env::var("EVAL_STEEP").is_ok() {
                for (k, (slope, target)) in steep_sites(&world, scale.cell_m).into_iter().enumerate() {
                    for turn in 0..8 {
                        let half_w = [40.0_f32, 70.0, 140.0, 250.0][(turn + k) % 4];
                        let yaw = turn as f32 * 45.0;
                        let rgba = renderer.render_snapshot(device, queue, target, half_w, yaw, 36.0, w, h)?;
                        println!("  steep {k} (slope {slope:.1}) yaw {yaw:.0} {half_w:.0} m: {:.2}% no ground", sky_share(&rgba, w, h) * 100.0);
                        if !no_images {
                            write_png(&Path::new(&out_dir).join(format!("{seed}-steep-{k}-{yaw:.0}-{half_w:.0}m.png")), w, h, &rgba)?;
                        }
                    }
                }
            }
            // `EVAL_HABITATS=1`: a near and a middle view of every habitat the world has.
            // (`EVAL_HABITATS=Cliff,Scree`: only those.)
            if let Ok(only) = std::env::var("EVAL_HABITATS") {
                for (name, target) in habitat_sites(&world, scale.cell_m as f32) {
                    if only != "1" && !only.split(',').any(|o| o == name) {
                        continue;
                    }
                    for (zl, half_w) in [("70m", 70.0_f32), ("400m", 400.0)] {
                        let rgba = renderer.render_snapshot(device, queue, target, half_w, 20.0, 36.0, w, h)?;
                        write_png(&Path::new(&out_dir).join(format!("{seed}-hab-{name}-{zl}.png")), w, h, &rgba)?;
                    }
                }
            }
            // `EVAL_LAKES=1`: lakes whole and at their outlets, and stretches of coast.
            if std::env::var("EVAL_LAKES").is_ok() {
                for (name, target, half_w) in shore_sites(&world, scale.cell_m) {
                    let rgba = renderer.render_snapshot(device, queue, target, half_w, 20.0, 36.0, w, h)?;
                    if !no_images {
                        write_png(&Path::new(&out_dir).join(format!("{seed}-shore-{name}.png")), w, h, &rgba)?;
                    }
                }
            }
            if rivers.is_some() {
                let near = dump.as_ref().map(|d| [d.frame.target_m[0] as f32, d.frame.target_m[2] as f32]);
                for site in river_closeups(renderer.drawn_rivers(), near) {
                    let mut frames = Vec::new();
                    let mut note = String::new();
                    for (zl, half_w) in [("60m", 60.0_f32), ("20m", 20.0), ("8m", 8.0)] {
                        let rgba = renderer.render_snapshot(device, queue, site.target, half_w, site.yaw_deg, 36.0, w, h)?;
                        if zl == "20m" {
                            if let Some(pts) = renderer.read_ground_lattice(device, queue)? {
                                let sh = audit_shore(&pts);
                                note = format!("walls {:.1}% of {} shore points, worst {:.1} m", sh.wall_pct, sh.points, sh.worst_m);
                                shores.push((site.name, sh));
                            }
                        }
                        let file = format!("{seed}-river-{}-{zl}.png", site.name);
                        if !no_images {
                            write_png(&Path::new(&out_dir).join(&file), w, h, &rgba)?;
                        }
                        let mut fm = compute_frame_metrics(&rgba, w, h);
                        fm.zoom = zl.to_string();
                        fm.file = file;
                        frames.push(fm);
                    }
                    println!(
                        "  river {:<11} at {:.0},{:.0} y {:.0} | {:.1} m wide, {:.2} m deep, falls {:.0}% | {note}",
                        site.name, site.target.x, site.target.z, site.target.y, site.width_m, site.depth_m, site.slope * 100.0
                    );
                    site_reports.push(SiteReport {
                        name: format!("river-{}", site.name),
                        x_m: site.target.x as f32,
                        z_m: site.target.z as f32,
                        elev_m: site.target.y as f32,
                        slope_tan: site.slope,
                        frames,
                    });
                }
            }

            for (name, cx, cy) in sites.iter().filter(|_| !rivers_only) {
                let t = &world.terrain;
                let idx = cy * t.width + cx;
                let elev_m = t.elevation_m[idx];
                let slope_tan = cell_tan_slope(t, *cx, *cy, scale.cell_m as f32);
                let target = DVec3::new(
                    (*cx as f64 + 0.5) * scale.cell_m,
                    (elev_m.max(t.sea_level_m) * scale.relief_scale) as f64,
                    (*cy as f64 + 0.5) * scale.cell_m,
                );
                sites_tsv += &format!(
                    "{seed}\t{name}\t{:.0}\t{:.0}\t{elev_m:.1}\t{slope_tan:.3}\n",
                    target.x, target.z
                );

                let mut frames = Vec::new();
                if let (Some(d), "dump") = (&dump, name.as_str()) {
                    // The dumped frame itself: its camera, size and time.
                    let f = &d.frame;
                    renderer.time_override_s = Some(f.time_s);
                    let rgba = renderer.render_snapshot(
                        device,
                        queue,
                        DVec3::from_array(f.target_m),
                        f.half_width_m,
                        f.yaw_deg,
                        f.pitch_deg,
                        f.out_px[0],
                        f.out_px[1],
                    )?;
                    renderer.time_override_s = None;
                    let (fw, fh) = (f.out_px[0].max(64), f.out_px[1].max(64));
                    if let Some(pts) = renderer.read_ground_lattice(device, queue)? {
                        subcell_acc.audit_lattice(&pts, t.sea_level_m);
                    }
                    let file = format!("{seed}-dump-view.png");
                    if !no_images {
                        write_png(&Path::new(&out_dir).join(&file), fw, fh, &rgba)?;
                    }
                    let mut fm = compute_frame_metrics(&rgba, fw, fh);
                    fm.zoom = "view".to_string();
                    fm.file = file;
                    frames.push(fm);
                }
                let need_subcell = subcell_sites.contains(name.as_str());
                for (zl, half_w, pitch) in zooms {
                    let in_zooms = only_zooms.iter().any(|z| z == zl);
                    let run_for_subcell = need_subcell && zl == "close";
                    if !in_zooms && !run_for_subcell {
                        continue;
                    }
                    let rgba = renderer.render_snapshot(device, queue, target, half_w, 45.0, pitch, w, h)?;
                    if run_for_subcell {
                        if let Some(pts) = renderer.read_ground_lattice(device, queue)? {
                            subcell_acc.audit_lattice(&pts, t.sea_level_m);
                        }
                    }
                    if in_zooms {
                        let file = format!("{seed}-{name}-{zl}.png");
                        if !no_images {
                            write_png(&Path::new(&out_dir).join(&file), w, h, &rgba)?;
                        }
                        let mut fm = compute_frame_metrics(&rgba, w, h);
                        fm.zoom = zl.to_string();
                        fm.file = file;
                        frames.push(fm);
                    }
                }
                site_reports.push(SiteReport {
                    name: name.clone(),
                    x_m: target.x as f32,
                    z_m: target.z as f32,
                    elev_m,
                    slope_tan,
                    frames,
                });
            }
            correctness.subcell = subcell_acc.finish();
        } else {
            for (name, cx, cy) in &sites {
                let t = &world.terrain;
                let idx = cy * t.width + cx;
                let elev_m = t.elevation_m[idx];
                let slope_tan = cell_tan_slope(t, *cx, *cy, scale.cell_m as f32);
                let target = DVec3::new(
                    (*cx as f64 + 0.5) * scale.cell_m,
                    (elev_m.max(t.sea_level_m) * scale.relief_scale) as f64,
                    (*cy as f64 + 0.5) * scale.cell_m,
                );
                sites_tsv += &format!(
                    "{seed}\t{name}\t{:.0}\t{:.0}\t{elev_m:.1}\t{slope_tan:.3}\n",
                    target.x, target.z
                );
                site_reports.push(SiteReport {
                    name: name.clone(),
                    x_m: target.x as f32,
                    z_m: target.z as f32,
                    elev_m,
                    slope_tan,
                    frames: Vec::new(),
                });
            }
        }

        let mut warnings = collect_warnings(&correctness, &intrigue);
        for (name, sh) in &shores {
            if sh.wall_pct > 1.0 {
                warnings.push(format!(
                    "river {name}: water stands over lower dry ground along {:.1}% of its shore (worst {:.1} m)",
                    sh.wall_pct, sh.worst_m
                ));
            }
        }
        let status = if warnings.is_empty() { "PASS" } else { "WARN" }.to_string();
        let eval_ms = t_eval.elapsed().as_millis() as u64;

        let (bc, ws, ds) = match &correctness.subcell {
            Some(sc) => (
                format!("{:.1}", sc.subcell_beach_cliff_pct),
                format!("{}", sc.subcell_water_step_glitches),
                format!("{:.2}", sc.subcell_deep_water_speckle_pct),
            ),
            None => ("n/a".into(), "n/a".into(), "n/a".into()),
        };

        summary_tsv += &format!(
            "{seed}\t{status}\t{}\t{:.1}\t{}\t{}\t{}\t{:.2}\t{:.2}\t\
             {}\t{:.2}\t{}\t{:.1}\t\
             {bc}\t{ws}\t{ds}\t\
             {:.2}\t{:.2}\t{:.2}\t{}\t{:.2}\t{:.2}\t{:.3}\t{:.3}\t{:.2}\n",
            warnings.len(),
            correctness.river_reach_water_pct,
            correctness.uphill_river_segments,
            correctness.stranded_mouths,
            correctness.mouth_pinch_inversions,
            correctness.terrain_d8_bias,
            correctness.river_d8_bias,
            correctness.local_ring_anomalies,
            correctness.max_local_ring_score,
            correctness.isolated_sea_spikes,
            correctness.major_river_km_per_100km2,
            intrigue.psd_beta,
            intrigue.psd_ring_spike_db,
            intrigue.prominent_peaks_350m_per_100km2,
            intrigue.max_strahler_order,
            intrigue.mean_strahler_rb,
            intrigue.coast_fractal_dim,
            intrigue.jsd_500m,
            intrigue.jsd_6km,
            intrigue.novelty_ratio_6km_500m,
        );

        println!(
            "seed {seed} [{status}] gen={gen_ms}ms eval={eval_ms}ms | \
             riv={:.0}% uphill={} d8={:.2}/{:.2} rings={}({:.2}) spikes={} riv_dens={:.1} | \
             beach_cliff={bc}% wstep={ws} dspeck={ds}% | \
             psd={:.2} ring={:.1}dB pk350={:.1} Rb={:.2} nov={:.2}x",
            correctness.river_reach_water_pct,
            correctness.uphill_river_segments,
            correctness.terrain_d8_bias,
            correctness.river_d8_bias,
            correctness.local_ring_anomalies,
            correctness.max_local_ring_score,
            correctness.isolated_sea_spikes,
            correctness.major_river_km_per_100km2,
            intrigue.psd_beta,
            intrigue.psd_ring_spike_db,
            intrigue.prominent_peaks_350m_per_100km2,
            intrigue.mean_strahler_rb,
            intrigue.novelty_ratio_6km_500m,
        );
        for wmsg in &warnings {
            println!("  ! {wmsg}");
        }

        seed_reports.push(SeedReport {
            seed,
            world_w_km: (ww_m / 1000.0) as f32,
            world_h_km: (wh_m / 1000.0) as f32,
            gen_ms,
            eval_ms,
            status,
            warnings,
            correctness,
            intrigue,
            sites: site_reports,
        });
    }

    let elapsed_ms = t_suite.elapsed().as_millis() as u64;
    let report = SuiteReport {
        preset,
        seeds: seed_reports,
        elapsed_ms,
    };
    let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    std::fs::write(Path::new(&out_dir).join("report.json"), json).map_err(|e| e.to_string())?;
    std::fs::write(Path::new(&out_dir).join("sites.tsv"), sites_tsv).map_err(|e| e.to_string())?;
    std::fs::write(Path::new(&out_dir).join("summary.tsv"), summary_tsv).map_err(|e| e.to_string())?;
    println!("world-eval done in {elapsed_ms} ms -> {out_dir}");
    Ok(())
}

fn collect_warnings(c: &CorrectnessReport, i: &IntrigueReport) -> Vec<String> {
    let mut w = Vec::new();
    if c.river_reach_water_pct < 98.0 {
        w.push(format!("river continuity {:.1}% < 98%", c.river_reach_water_pct));
    }
    if c.uphill_river_segments > 0 {
        w.push(format!("{} uphill river segments", c.uphill_river_segments));
    }
    if c.stranded_mouths > 0 {
        w.push(format!("{} stranded river mouths", c.stranded_mouths));
    }
    if c.mouth_pinch_inversions > 2 {
        w.push(format!("{} mouth pinch inversions", c.mouth_pinch_inversions));
    }
    if c.terrain_d8_bias > 1.45 {
        w.push(format!("terrain D8 grid bias {:.2} > 1.45", c.terrain_d8_bias));
    }
    if c.river_d8_bias > 1.45 {
        w.push(format!("river D8 grid bias {:.2} > 1.45", c.river_d8_bias));
    }
    if c.local_ring_anomalies > 0 {
        w.push(format!(
            "{} circular ring landform anomalies (max {:.2} > 0.76)",
            c.local_ring_anomalies, c.max_local_ring_score
        ));
    }
    if c.isolated_sea_spikes > 0 {
        w.push(format!(
            "{} isolated 1-cell sea spikes (causes 200m B-spline surf boxes)",
            c.isolated_sea_spikes
        ));
    }
    if let Some(sc) = &c.subcell {
        if sc.subcell_beach_cliff_pct > 4.0 {
            w.push(format!("subcell beach cliffs {:.1}% > 4%", sc.subcell_beach_cliff_pct));
        }
        if sc.subcell_water_step_glitches > 5 {
            w.push(format!("subcell water step glitches {} > 5", sc.subcell_water_step_glitches));
        }
        if sc.subcell_deep_water_speckle_pct > 1.5 {
            w.push(format!("subcell deep water speckle {:.2}% > 1.5%", sc.subcell_deep_water_speckle_pct));
        }
    }
    if i.psd_ring_spike_db > 6.5 {
        w.push(format!(
            "PSD ring spike {:.1} dB at k={} (> 6.5 dB)",
            i.psd_ring_spike_db, i.psd_ring_spike_k
        ));
    }
    if i.psd_beta < 1.3 || i.psd_beta > 3.6 {
        w.push(format!("PSD beta {:.2} outside [1.3, 3.6]", i.psd_beta));
    }
    if i.novelty_ratio_6km_500m < 1.15 {
        w.push(format!("low spatial novelty ratio {:.2}x < 1.15x", i.novelty_ratio_6km_500m));
    }
    w
}

// --- Correctness ---

fn evaluate_correctness(
    world: &World,
    scale: &ScaleConfig,
    river_segs: &[RiverSegment],
) -> CorrectnessReport {
    let t = &world.terrain;
    let (w, h) = (t.width, t.height);
    let cell_m = scale.cell_m as f32;

    // 1. River SDF continuity & pinch checks.
    let mut uphill = 0usize;
    let mut pinch_inversions = 0usize;
    for seg in river_segs {
        if seg.water_y_m[1] > seg.water_y_m[0] + 0.05 {
            uphill += 1;
        }
        let near_sea = seg.water_y_m[0].min(seg.water_y_m[1]) < t.sea_level_m + 12.0;
        if near_sea && seg.half_width_m[0] > 6.0 && seg.half_width_m[1] < seg.half_width_m[0] * 0.65 {
            pinch_inversions += 1;
        }
    }

    // Stranded river mouths: river cells with flow_dir >= 8 or pointing to land that isn't water/edge.
    let mut stranded_mouths = 0usize;
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            if (t.flags[i] & flags::IS_RIVER) == 0 {
                continue;
            }
            let fd = t.flow_dir[i] as usize;
            if fd >= 8 {
                // Terminal cell should be near water or lake.
                let touches_water = D8_DX.iter().zip(D8_DY.iter()).any(|(&dx, &dy)| {
                    t.index(x as i64 + dx, y as i64 + dy)
                        .is_some_and(|j| !t.is_land(j) || t.elevation_m[j] <= t.sea_level_m + 1.0)
                });
                if !touches_water {
                    stranded_mouths += 1;
                }
            }
        }
    }

    // 2. D8 grid-bias orientation histograms (8 bins over 0..180°: axis/diag vs off-axis).
    let mut terr_bins = [0.0f64; 8];
    for y in 2..h.saturating_sub(2) {
        for x in 2..w.saturating_sub(2) {
            let i = y * w + x;
            if !t.is_land(i) {
                continue;
            }
            let ew = t.elevation_m[y * w + (x - 1)];
            let ee = t.elevation_m[y * w + (x + 1)];
            let en = t.elevation_m[(y - 1) * w + x];
            let es = t.elevation_m[(y + 1) * w + x];
            let gx = (ee - ew) / (2.0 * cell_m);
            let gy = (es - en) / (2.0 * cell_m);
            let mag = (gx * gx + gy * gy).sqrt();
            if mag < 0.04 {
                continue;
            }
            let ang = gy.atan2(gx).rem_euclid(PI);
            let bin = ((ang / PI) * 8.0).floor() as usize % 8;
            terr_bins[bin] += mag as f64;
        }
    }
    let terrain_d8_bias = orientation_bias(&terr_bins);

    // For river segments (already folded into 0..π with 8 bins = 22.5° each:
    // bins 0,2,4,6 are 0°,45°,90°,135°; bins 1,3,5,7 are off-axis).
    let mut riv_bins = [0.0f64; 8];
    for seg in river_segs {
        let dx = seg.p1[0] - seg.p0[0];
        let dy = seg.p1[1] - seg.p0[1];
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1.0 {
            continue;
        }
        let ang = (dy.atan2(dx) + PI / 16.0).rem_euclid(PI);
        let bin = ((ang / PI) * 8.0).floor() as usize % 8;
        riv_bins[bin] += len as f64;
    }
    let river_d8_bias = orientation_bias(&riv_bins);

    // 3. Contextual slope & ancient-era traversability histograms.
    let mut bands: [Vec<f32>; 4] = Default::default();
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            if !t.is_land(i) {
                continue;
            }
            let deg = cell_tan_slope(t, x, y, cell_m).atan().to_degrees();
            let rel_e = t.elevation_m[i] - t.sea_level_m;
            let is_coast = (t.flags[i] & flags::IS_COAST) != 0;
            let b = if is_coast || rel_e < 8.0 {
                0
            } else if rel_e < 150.0 {
                1
            } else if rel_e < 700.0 {
                2
            } else {
                3
            };
            bands[b].push(deg);
        }
    }
    let band_names = ["coastal", "plains", "uplands", "alpine"];
    let slope_bands = bands
        .iter_mut()
        .enumerate()
        .map(|(k, v)| summarize_slope_band(band_names[k], v))
        .collect();

    // 4. Route slope sanity.
    let mut land_road_max_slope_deg = 0.0f32;
    let mut pass_max_slope_deg = 0.0f32;
    for r in &world.manifest.routes {
        if r.kind != RouteKind::LandRoad && r.kind != RouteKind::MountainPass {
            continue;
        }
        for &[px, py] in &r.path {
            let (ux, uy) = (px as usize, py as usize);
            if ux < w && uy < h {
                let deg = cell_tan_slope(t, ux, uy, cell_m).atan().to_degrees();
                if r.kind == RouteKind::LandRoad {
                    land_road_max_slope_deg = land_road_max_slope_deg.max(deg);
                } else {
                    pass_max_slope_deg = pass_max_slope_deg.max(deg);
                }
            }
        }
    }

    let (local_ring_anomalies, max_local_ring_score) = detect_local_ring_anomalies(t, cell_m);
    let isolated_sea_spikes = detect_isolated_sea_spikes(t);
    let land_cells = (0..w * h).filter(|&i| t.is_land(i)).count();
    let land_100km2 = ((land_cells as f32 * cell_m * cell_m) / 1.0e8).max(0.01);
    let major_river_m: f32 = river_segs
        .iter()
        .filter(|s| 0.5 * (s.half_width_m[0] + s.half_width_m[1]) >= 8.0)
        .map(|s| ((s.p1[0] - s.p0[0]).powi(2) + (s.p1[1] - s.p0[1]).powi(2)).sqrt())
        .sum();
    let major_river_km_per_100km2 = (major_river_m / 1000.0) / land_100km2;

    CorrectnessReport {
        river_reach_water_pct: world.manifest.stats.river_drains_to_ocean_pct,
        river_segment_count: river_segs.len(),
        uphill_river_segments: uphill,
        stranded_mouths,
        mouth_pinch_inversions: pinch_inversions,
        lake_count: world.manifest.stats.lake_count,
        terrain_d8_bias,
        river_d8_bias,
        local_ring_anomalies,
        max_local_ring_score,
        isolated_sea_spikes,
        major_river_km_per_100km2,
        slope_bands,
        routes_total: world.manifest.routes.len(),
        land_road_max_slope_deg,
        pass_max_slope_deg,
        subcell: None,
    }
}

/// Scans sliding land windows for closed circular ridges/trenches. A real annular feature has
/// opposite radial slopes on its inner and outer sides; one-sided slopes around a valley, hill,
/// or island are not rings, even when their gradients happen to point toward a common centre.
fn detect_local_ring_anomalies(t: &Terrain, cell_m: f32) -> (usize, f32) {
    let (w, h) = (t.width, t.height);
    if w < 24 || h < 24 {
        return (0, 0.0);
    }
    let mut gx = vec![0.0f32; w * h];
    let mut gy = vec![0.0f32; w * h];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            gx[i] = (t.elevation_m[i + 1] - t.elevation_m[i - 1]) / (2.0 * cell_m);
            gy[i] = (t.elevation_m[i + w] - t.elevation_m[i - w]) / (2.0 * cell_m);
        }
    }
    let mut hits: Vec<(usize, usize, f32)> = Vec::new();
    let mut max_score = 0.0f32;
    for cy in (10..h - 10).step_by(2) {
        for cx in (10..w - 10).step_by(2) {
            if !t.is_land(cy * w + cx) && t.water_level_m[cy * w + cx] <= t.sea_level_m + 1.0 {
                continue;
            }
            for &rad in &[4.5f32, 6.5, 8.5] {
                let ri = (rad + 1.5).ceil() as isize;
                let mut inside_rad_sum = 0.0f32;
                let mut inside_rad_mag = 0.0f32;
                let mut outside_rad_sum = 0.0f32;
                let mut outside_rad_mag = 0.0f32;
                let mut inner_mag_sum = 0.0f32;
                let mut inner_pts = 0usize;
                let mut inside_pos_octants = 0u8;
                let mut inside_neg_octants = 0u8;
                let mut outside_pos_octants = 0u8;
                let mut outside_neg_octants = 0u8;
                let mut inside_pts = 0usize;
                let mut outside_pts = 0usize;
                for dy in -ri..=ri {
                    for dx in -ri..=ri {
                        let r = ((dx * dx + dy * dy) as f32).sqrt();
                        let i = (cy as isize + dy) as usize * w + (cx as isize + dx) as usize;
                        let g_x = gx[i];
                        let g_y = gy[i];
                        let mag = (g_x * g_x + g_y * g_y).sqrt();
                        if r < rad * 0.55 {
                            inner_mag_sum += mag;
                            inner_pts += 1;
                            continue;
                        }
                        if r < 1.0 {
                            continue;
                        }
                        if mag < 0.14 {
                            continue;
                        }
                        let rx = dx as f32 / r;
                        let ry = dy as f32 / r;
                        let s_align = (g_x * rx + g_y * ry) / mag;
                        let ang = (dy as f32).atan2(dx as f32).rem_euclid(2.0 * PI);
                        let oct = ((ang / (2.0 * PI)) * 8.0).floor() as u8 % 8;

                        // Sample both walls of the annulus separately. A circular moat has
                        // falling ground on one side and rising ground on the other; a bowl,
                        // dome, river valley, or coast has the same radial slope sign on both.
                        if r >= rad - 1.5 && r < rad - 0.55 {
                            inside_rad_sum += s_align * mag;
                            inside_rad_mag += mag;
                            inside_pts += 1;
                            if s_align > 0.72 {
                                inside_pos_octants |= 1 << oct;
                            } else if s_align < -0.72 {
                                inside_neg_octants |= 1 << oct;
                            }
                        } else if r > rad + 0.55 && r <= rad + 1.5 {
                            outside_rad_sum += s_align * mag;
                            outside_rad_mag += mag;
                            outside_pts += 1;
                            if s_align > 0.72 {
                                outside_pos_octants |= 1 << oct;
                            } else if s_align < -0.72 {
                                outside_neg_octants |= 1 << oct;
                            }
                        }
                    }
                }
                let inner_mean = inner_mag_sum / inner_pts.max(1) as f32;
                let inside_alignment = inside_rad_sum / inside_rad_mag.max(1e-3);
                let outside_alignment = outside_rad_sum / outside_rad_mag.max(1e-3);
                let inside_octs = inside_pos_octants.count_ones().max(inside_neg_octants.count_ones());
                let outside_octs = outside_pos_octants.count_ones().max(outside_neg_octants.count_ones());
                let closes_annulus = inside_pts >= 8
                    && outside_pts >= 8
                    && inside_octs >= 6
                    && outside_octs >= 6
                    && inside_alignment * outside_alignment < -0.35
                    && inner_mean < (inside_rad_mag / inside_pts.max(1) as f32) * 0.55;
                if closes_annulus {
                    let score = inside_alignment.abs().min(outside_alignment.abs());
                    max_score = max_score.max(score);
                    if score > 0.80 {
                        if hits.iter().all(|&(hx, hy, _)| {
                            let d2 = (hx as isize - cx as isize).pow(2) + (hy as isize - cy as isize).pow(2);
                            d2 > 144
                        }) {
                            hits.push((cx, cy, score));
                        }
                    }
                }
            }
        }
    }
    (hits.len(), max_score)
}

/// Counts isolated 1-cell land spikes surrounded by open sea (`>= 7` of 8 neighbours underwater),
/// which B-spline macro interpolation turns into 200 m rectangular white surf boxes!
fn detect_isolated_sea_spikes(t: &Terrain) -> usize {
    let (w, h) = (t.width, t.height);
    let mut spikes = 0usize;
    for y in 2..h.saturating_sub(2) {
        for x in 2..w.saturating_sub(2) {
            let i = y * w + x;
            if !t.is_land(i) || t.elevation_m[i] < t.sea_level_m + 4.0 {
                continue;
            }
            let sea_nbs = D8_DX
                .iter()
                .zip(D8_DY.iter())
                .filter(|&(&dx, &dy)| {
                    let j = (y as i64 + dy) as usize * w + (x as i64 + dx) as usize;
                    !t.is_land(j) && t.elevation_m[j] < t.sea_level_m - 0.5
                })
                .count();
            if sea_nbs >= 7 {
                spikes += 1;
            }
        }
    }
    spikes
}

fn orientation_bias(bins: &[f64; 8]) -> f32 {
    let on_axis = bins[0] + bins[2] + bins[4] + bins[6];
    let off_axis = bins[1] + bins[3] + bins[5] + bins[7];
    if off_axis < 1e-6 {
        return 1.0;
    }
    (on_axis / off_axis) as f32
}

fn summarize_slope_band(name: &str, v: &mut Vec<f32>) -> SlopeBandStats {
    if v.is_empty() {
        return SlopeBandStats {
            band: name.to_string(),
            cells: 0,
            lt_10_pct: 0.0,
            b10_25_pct: 0.0,
            b25_40_pct: 0.0,
            gt_40_pct: 0.0,
            p50_deg: 0.0,
            p90_deg: 0.0,
        };
    }
    v.sort_by(f32::total_cmp);
    let n = v.len() as f32;
    let lt10 = v.iter().filter(|&&d| d < 10.0).count() as f32 * 100.0 / n;
    let b10_25 = v.iter().filter(|&&d| (10.0..25.0).contains(&d)).count() as f32 * 100.0 / n;
    let b25_40 = v.iter().filter(|&&d| (25.0..40.0).contains(&d)).count() as f32 * 100.0 / n;
    let gt40 = v.iter().filter(|&&d| d >= 40.0).count() as f32 * 100.0 / n;
    let p50 = v[((v.len() - 1) as f32 * 0.50) as usize];
    let p90 = v[((v.len() - 1) as f32 * 0.90) as usize];
    SlopeBandStats {
        band: name.to_string(),
        cells: v.len(),
        lt_10_pct: lt10,
        b10_25_pct: b10_25,
        b25_40_pct: b25_40,
        gt_40_pct: gt40,
        p50_deg: p50,
        p90_deg: p90,
    }
}

// --- Habitat close-ups ---

/// Where each land habitat lies widest: its name and the middle of the 9 x 9 cells that hold
/// the most of it (highest ground first among equals, so views are not all shore).
fn habitat_sites(world: &World, cell: f32) -> Vec<(String, DVec3)> {
    let t = &world.terrain;
    let (w, h) = (t.width, t.height);
    let mut best = vec![(0usize, 0usize); 64];
    for y in 4..h - 4 {
        for x in 4..w - 4 {
            let i = y * w + x;
            let k = t.habitat[i] as usize;
            if !t.is_land(i) || t.bathymetry_m[i] > 0.0 || k >= best.len() {
                continue;
            }
            let n = (0..81).filter(|j| t.habitat[(y + j / 9 - 4) * w + x + j % 9 - 4] as usize == k).count();
            if n > best[k].0 {
                best[k] = (n, i);
            }
        }
    }
    best.iter()
        .enumerate()
        .filter(|(_, b)| b.0 >= 3)
        .map(|(k, b)| {
            let (x, z) = ((b.1 % w) as f64 + 0.5, (b.1 / w) as f64 + 0.5);
            let y = t.elevation_m[b.1] as f64;
            (format!("{:?}", worldgen::landscape::Habitat::from_u8(k as u8)), DVec3::new(x * cell as f64, y, z * cell as f64))
        })
        .collect()
}

/// Lakes from the biggest down to the common small ones, each whole and at its outlet, and
/// three stretches of coast: name, middle and half-width of the view (m).
fn shore_sites(world: &World, cell_m: f64) -> Vec<(String, DVec3, f32)> {
    let t = &world.terrain;
    let w = t.width;
    let at = |x: f64, y: f64, h: f32| DVec3::new((x + 0.5) * cell_m, h as f64, (y + 0.5) * cell_m);
    let mut lakes: std::collections::BTreeMap<u32, Vec<usize>> = Default::default();
    for i in 0..w * t.height {
        if t.is_land(i) && t.bathymetry_m[i] > 0.0 {
            lakes.entry(t.basin_id[i]).or_default().push(i);
        }
    }
    let mut lakes: Vec<Vec<usize>> = lakes.into_values().filter(|l| l.len() >= 4).collect();
    lakes.sort_by_key(|l| std::cmp::Reverse(l.len()));
    let mut sites = Vec::new();
    for (name, share) in [("biggest", 0.0), ("big", 0.03), ("middling", 0.2), ("small", 0.6)] {
        let Some(l) = lakes.get((lakes.len() as f32 * share) as usize) else {
            continue;
        };
        let span = |f: &dyn Fn(usize) -> usize| {
            let (a, b) = l.iter().map(|&i| f(i)).fold((usize::MAX, 0), |(a, b), v| (a.min(v), b.max(v)));
            (0.5 * (a + b) as f64, (b - a) as f64 + 1.0)
        };
        let ((cx, sx), (cy, sy)) = (span(&|i| i % w), span(&|i| i / w));
        let level = t.water_level_m[l[0]];
        let half_w = ((0.5 * sx).max(0.9 * sy) * 1.25 * cell_m).max(250.0) as f32;
        sites.push((name.to_string(), at(cx, cy, level), half_w));
        let out = l.iter().max_by_key(|&&i| t.flow_accum[i]).unwrap();
        sites.push((format!("{name}-outlet"), at((out % w) as f64, (out / w) as f64, level), 200.0));
    }
    let coast: Vec<usize> = (0..w * t.height)
        .filter(|&i| {
            let (x, y) = (i % w, i / w);
            let sea = |dx: i64, dy: i64| t.index(x as i64 + dx, y as i64 + dy).is_some_and(|j| !t.is_land(j));
            t.is_land(i) && x > 30 && y > 30 && x + 30 < w && y + 30 < t.height && (sea(1, 0) || sea(0, 1) || sea(-1, 0) || sea(0, -1))
        })
        .collect();
    for (k, half_w) in [400.0, 1_500.0, 4_000.0].into_iter().enumerate() {
        if let Some(&i) = coast.get(coast.len() * (2 * k + 1) / 6) {
            sites.push((format!("coast-{k}"), at((i % w) as f64, (i / w) as f64, t.sea_level_m), half_w));
        }
    }
    sites
}

/// The steepest places, a couple of kilometres apart and as far from the world's edge.
fn steep_sites(world: &World, cell_m: f64) -> Vec<(f32, DVec3)> {
    let t = &world.terrain;
    let mut cells: Vec<(f32, usize, usize)> = Vec::new();
    for y in 30..t.height.saturating_sub(30) {
        for x in 30..t.width.saturating_sub(30) {
            if t.is_land(y * t.width + x) {
                cells.push((cell_tan_slope(t, x, y, cell_m as f32), x, y));
            }
        }
    }
    cells.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut sites: Vec<(f32, usize, usize)> = Vec::new();
    for c in cells {
        if sites.len() == 6 {
            break;
        }
        if sites.iter().all(|s| s.1.abs_diff(c.1) + s.2.abs_diff(c.2) > 14) {
            sites.push(c);
        }
    }
    let at = |x: usize, y: usize| {
        DVec3::new((x as f64 + 0.5) * cell_m, t.elevation_m[y * t.width + x] as f64, (y as f64 + 0.5) * cell_m)
    };
    sites.into_iter().map(|(s, x, y)| (s, at(x, y))).collect()
}

/// Share of the picture's pixels that show the sky (art/light.wgsl `sky_colour`).
fn sky_share(rgba: &[u8], w: u32, h: u32) -> f32 {
    let (top, horizon) = ([0.36_f32, 0.54, 0.80], [0.75_f32, 0.83, 0.89]);
    let mut n = 0u32;
    for y in 0..h {
        let k = ((y as f32 + 0.5) / h as f32).powf(0.85);
        for x in 0..w {
            let p = ((y * w + x) * 4) as usize;
            let sky = (0..3).all(|c| (rgba[p + c] as f32 - (top[c] + (horizon[c] - top[c]) * k) * 255.0).abs() < 2.0);
            n += sky as u32;
        }
    }
    n as f32 / (w * h) as f32
}

// --- River close-ups ---

pub(super) struct RiverSite {
    pub(super) name: &'static str,
    pub(super) target: DVec3,
    pub(super) yaw_deg: f32,
    width_m: f32,
    depth_m: f32,
    slope: f32,
}

/// One stream reach of each kind, from the drawn segments: the steepest, a typical steep one,
/// a gentle one, a channel head, the tightest bend, the biggest confluence, the widest river
/// and a mouth; and the reach nearest `near`.
pub(super) fn river_closeups(segs: &[RiverSegment], near: Option<[f32; 2]>) -> Vec<RiverSite> {
    let len = |s: &RiverSegment| ((s.p1[0] - s.p0[0]).powi(2) + (s.p1[1] - s.p0[1]).powi(2)).sqrt().max(0.5);
    let slope = |s: &RiverSegment| (s.water_y_m[0] - s.water_y_m[1]).max(0.0) / len(s);
    let hw = |s: &RiverSegment| 0.5 * (s.half_width_m[0] + s.half_width_m[1]);
    let mouth = |s: &RiverSegment| s.meta[1] >= 1.0;
    let key = |p: [f32; 2]| (p[0].to_bits(), p[1].to_bits());
    let mut donors: HashMap<(u32, u32), Vec<f32>> = HashMap::new();
    for s in segs {
        donors.entry(key(s.p1)).or_default().push(s.half_width_m[1]);
    }
    // The second widest stream coming into the segment's start: a confluence's size.
    let joins = |s: &RiverSegment| {
        let mut v = donors.get(&key(s.p0)).cloned().unwrap_or_default();
        v.sort_by(|a, b| b.total_cmp(a));
        v.get(1).copied().unwrap_or(0.0)
    };
    let head = |s: &RiverSegment| !donors.contains_key(&key(s.p0));
    let pick = |score: &dyn Fn(&RiverSegment) -> f32| {
        segs.iter().map(|s| (score(s), s)).filter(|x| x.0.is_finite()).max_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    };
    let only = |ok: bool, v: f32| if ok { v } else { f32::NEG_INFINITY };
    let mut found: Vec<(&'static str, Option<&RiverSegment>)> = Vec::new();
    if let Some(n) = near {
        found.push((
            "dump",
            pick(&|s| {
                let p = drawn_at(s.p0);
                -((p[0] - n[0]).powi(2) + (p[1] - n[1]).powi(2))
            }),
        ));
    }
    found.push(("steepest", pick(&|s| only(!mouth(s), slope(s)))));
    found.push(("cascade", pick(&|s| only(!mouth(s) && hw(s) > 1.5, -(slope(s) - 0.15).abs()))));
    found.push(("gentle", pick(&|s| only(!mouth(s) && hw(s) > 1.5, -(slope(s) - 0.01).abs()))));
    found.push(("head", pick(&|s| only(head(s), -(slope(s) - 0.2).abs()))));
    found.push(("bend", pick(&|s| only(!mouth(s) && slope(s) < 0.1, s.curv[0].abs() * hw(s).sqrt()))));
    // Another place than the bend: the sharpest bend is often a big confluence itself.
    let bend = found.last().and_then(|f| f.1).map_or([f32::MAX; 2], |s| s.p0);
    let apart = |s: &RiverSegment| (s.p0[0] - bend[0]).hypot(s.p0[1] - bend[1]) > 300.0;
    found.push(("confluence", pick(&|s| only(!mouth(s) && apart(s), joins(s)))));
    found.push(("widest", pick(&|s| only(!mouth(s), hw(s)))));
    found.push(("mouth", pick(&|s| only(mouth(s), hw(s)))));
    found
        .into_iter()
        .filter_map(|(name, s)| {
            let s = s?;
            let p = drawn_at(s.p0);
            let d = [s.p1[0] - s.p0[0], s.p1[1] - s.p0[1]];
            Some(RiverSite {
                name,
                target: DVec3::new(p[0] as f64, s.water_y_m[0] as f64, p[1] as f64),
                // The eye stands downstream, a little to one side.
                yaw_deg: d[0].atan2(d[1]).to_degrees() + 35.0,
                width_m: 2.0 * hw(s),
                depth_m: s.depth_m[0],
                slope: slope(s),
            })
        })
        .collect()
}

struct ShoreAudit {
    points: usize,
    wall_pct: f32,
    worst_m: f32,
}

/// The shoreline in a lattice: wet points with a dry neighbour. Where that dry ground lies
/// more than 0.5 m under the water, the water stands as a wall.
fn audit_shore(pts: &[LatPointCpu]) -> ShoreAudit {
    let map: HashMap<[i32; 3], usize> = pts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.key[3] != 0)
        .map(|(i, p)| ([p.key[0], p.key[1], p.key[2]], i))
        .collect();
    let wet = |p: &LatPointCpu| p.f0[1] > NO_WATER * 0.5 && p.f0[1] > p.f0[0] + 0.02;
    let (mut points, mut walls, mut worst) = (0usize, 0usize, 0.0_f32);
    for p in pts.iter().filter(|p| p.key[3] != 0 && wet(p)) {
        let mut over: Option<f32> = None;
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            if let Some(&j) = map.get(&[p.key[0] + dx, p.key[1] + dz, p.key[2]]) {
                if !wet(&pts[j]) {
                    let h = p.f0[1] - pts[j].f0[0];
                    over = Some(over.map_or(h, |o| o.max(h)));
                }
            }
        }
        if let Some(h) = over {
            points += 1;
            worst = worst.max(h);
            if h > 0.5 {
                walls += 1;
            }
        }
    }
    ShoreAudit { points, wall_pct: 100.0 * walls as f32 / points.max(1) as f32, worst_m: worst }
}

// --- Sub-cell GPU LatPoint audit ---

#[derive(Default)]
struct SubcellAccum {
    lattices: usize,
    dabs: usize,
    beach_dabs: usize,
    beach_cliff_dabs: usize,
    water_step_glitches: usize,
    deep_water_dabs: usize,
    deep_water_speckle: usize,
}

impl SubcellAccum {
    fn audit_lattice(&mut self, pts: &[LatPointCpu], sea_level_m: f32) {
        // Build (cx, cz) -> index map for valid points at the active spacing.
        let mut spacing = 0.0f32;
        let mut map: HashMap<(i32, i32), usize> = HashMap::with_capacity(pts.len() / 2);
        for (idx, p) in pts.iter().enumerate() {
            if p.key[3] == 0 {
                continue;
            }
            let sp = f32::from_bits(p.key[2] as u32);
            if !sp.is_finite() || sp <= 0.05 {
                continue;
            }
            if spacing == 0.0 {
                spacing = sp;
            } else if (sp - spacing).abs() > 0.01 {
                continue;
            }
            map.insert((p.key[0], p.key[1]), idx);
        }
        if map.is_empty() || spacing <= 0.0 {
            return;
        }
        self.lattices += 1;

        for (&(cx, cz), &idx) in &map {
            let p = &pts[idx];
            if p.pk[0] == 0 && p.pk[2] == 0 {
                continue; // off-screen / not looked yet
            }
            let (Some(&iw), Some(&ie), Some(&in_), Some(&is_)) = (
                map.get(&(cx - 1, cz)),
                map.get(&(cx + 1, cz)),
                map.get(&(cx, cz - 1)),
                map.get(&(cx, cz + 1)),
            ) else {
                continue;
            };
            let (pw, pe, pn, ps) = (&pts[iw], &pts[ie], &pts[in_], &pts[is_]);
            self.dabs += 1;

            let bed = p.f0[0];
            let water = p.f0[1];
            let gx = (pe.f0[0] - pw.f0[0]) / (2.0 * spacing);
            let gz = (ps.f0[0] - pn.f0[0]) / (2.0 * spacing);
            let bed_grad = (gx * gx + gz * gz).sqrt();
            let is_wet = water > NO_WATER * 0.5 && water - bed > 0.2;

            if !is_wet {
                let rel = bed - sea_level_m;
                if rel > 0.3 && rel < 5.5 {
                    self.beach_dabs += 1;
                    let mat_id = p.pk[0] & 0xFF;
                    if bed_grad > 0.5317 || mat_id == MAT_ROCK {
                        self.beach_cliff_dabs += 1;
                    }
                }
            } else {
                // Water-surface step discontinuity on gentle beds.
                if bed_grad < 0.35 {
                    let mut stepped = false;
                    for q in [pw, pe, pn, ps] {
                        if q.f0[1] > NO_WATER * 0.5 && q.f0[1] - q.f0[0] > 0.2 {
                            if (water - q.f0[1]).abs() / spacing > 0.8 {
                                stepped = true;
                                break;
                            }
                        }
                    }
                    if stepped {
                        self.water_step_glitches += 1;
                    }
                }
                // Deep calm water checkerboard/speckle check using perceptual luminance delta > 0.06
                // across lit neighbours (odd fine-lattice slots stay unlit `pk[2] == 0` at low `grow`).
                if water - bed > 3.0 && p.pk[2] != 0 && [pw, pe, pn, ps].iter().all(|q| q.pk[2] != 0) {
                    self.deep_water_dabs += 1;
                    let lum_pk = |pk: u32| -> f32 {
                        let r = (pk & 0xFF) as f32 / 255.0;
                        let g = ((pk >> 8) & 0xFF) as f32 / 255.0;
                        let b = ((pk >> 16) & 0xFF) as f32 / 255.0;
                        0.2126 * r + 0.7152 * g + 0.0722 * b
                    };
                    let lc = lum_pk(p.pk[2]);
                    if [pw, pe, pn, ps].iter().all(|q| (lum_pk(q.pk[2]) - lc).abs() > 0.06) {
                        self.deep_water_speckle += 1;
                    }
                }
            }
        }
    }

    fn finish(&self) -> Option<SubcellAudit> {
        if self.lattices == 0 {
            return None;
        }
        Some(SubcellAudit {
            lattices_checked: self.lattices,
            dabs_checked: self.dabs,
            beach_dabs: self.beach_dabs,
            subcell_beach_cliff_pct: if self.beach_dabs > 0 {
                self.beach_cliff_dabs as f32 * 100.0 / self.beach_dabs as f32
            } else {
                0.0
            },
            subcell_water_step_glitches: self.water_step_glitches,
            subcell_deep_water_speckle_pct: if self.deep_water_dabs > 0 {
                self.deep_water_speckle as f32 * 100.0 / self.deep_water_dabs as f32
            } else {
                0.0
            },
        })
    }
}

// --- Intrigue ---

fn evaluate_intrigue(world: &World, scale: &ScaleConfig) -> IntrigueReport {
    let t = &world.terrain;
    let cell_m = scale.cell_m as f32;
    let (psd_beta, psd_ring_spike_db, psd_ring_spike_k, psd_curve) = compute_radial_psd(t, 256);
    let (p180, p350, max_prom) = compute_prominence(t, cell_m);
    let (max_strahler_order, mean_strahler_rb) = compute_strahler(t);
    let coast_fractal_dim = compute_coast_fractal_dim(t);
    let (jsd_500m, jsd_2km, jsd_6km) = compute_spatial_novelty(t, cell_m);
    let novelty_ratio_6km_500m = jsd_6km / jsd_500m.max(0.02);

    IntrigueReport {
        psd_beta,
        psd_ring_spike_db,
        psd_ring_spike_k,
        psd_curve,
        prominent_peaks_180m_per_100km2: p180,
        prominent_peaks_350m_per_100km2: p350,
        max_prominence_m: max_prom,
        max_strahler_order,
        mean_strahler_rb,
        coast_fractal_dim,
        jsd_500m,
        jsd_2km,
        jsd_6km,
        novelty_ratio_6km_500m,
    }
}

/// In-place radix-2 Cooley-Tukey 1D FFT.
fn fft_1d(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let ang = -2.0 * PI / len as f32;
        let wlen_r = ang.cos();
        let wlen_i = ang.sin();
        let half = len >> 1;
        for i in (0..n).step_by(len) {
            let mut wr = 1.0f32;
            let mut wi = 0.0f32;
            for k in 0..half {
                let u_r = re[i + k];
                let u_i = im[i + k];
                let v_r = re[i + k + half] * wr - im[i + k + half] * wi;
                let v_i = re[i + k + half] * wi + im[i + k + half] * wr;
                re[i + k] = u_r + v_r;
                im[i + k] = u_i + v_i;
                re[i + k + half] = u_r - v_r;
                im[i + k + half] = u_i - v_i;
                let nwr = wr * wlen_r - wi * wlen_i;
                wi = wr * wlen_i + wi * wlen_r;
                wr = nwr;
            }
        }
        len <<= 1;
    }
}

fn compute_radial_psd(t: &Terrain, n: usize) -> (f32, f32, usize, Vec<[f32; 2]>) {
    let w = t.width;
    let h = t.height;
    let block = n.min(w).min(h).next_power_of_two();
    let block = if block > w || block > h { block / 2 } else { block };
    if block < 32 {
        return (0.0, 0.0, 0, Vec::new());
    }
    let ox = (w - block) / 2;
    let oy = (h - block) / 2;

    let mut mean = 0.0f64;
    for y in 0..block {
        for x in 0..block {
            mean += t.elevation_m[(oy + y) * w + (ox + x)] as f64;
        }
    }
    mean /= (block * block) as f64;

    let mut re = vec![0.0f32; block * block];
    let mut im = vec![0.0f32; block * block];
    for y in 0..block {
        let wy = 0.5 * (1.0 - (2.0 * PI * y as f32 / (block - 1) as f32).cos());
        for x in 0..block {
            let wx = 0.5 * (1.0 - (2.0 * PI * x as f32 / (block - 1) as f32).cos());
            let v = (t.elevation_m[(oy + y) * w + (ox + x)] as f64 - mean) as f32;
            re[y * block + x] = v * wx * wy;
        }
    }

    psd_from_grid(&mut re, &mut im, block)
}

fn psd_from_grid(re: &mut [f32], im: &mut [f32], n: usize) -> (f32, f32, usize, Vec<[f32; 2]>) {
    for y in 0..n {
        let s = y * n;
        fft_1d(&mut re[s..s + n], &mut im[s..s + n]);
    }
    let mut col_r = vec![0.0f32; n];
    let mut col_i = vec![0.0f32; n];
    for x in 0..n {
        for y in 0..n {
            col_r[y] = re[y * n + x];
            col_i[y] = im[y * n + x];
        }
        fft_1d(&mut col_r, &mut col_i);
        for y in 0..n {
            re[y * n + x] = col_r[y];
            im[y * n + x] = col_i[y];
        }
    }

    let k_max = n / 2;
    let mut sum_p = vec![0.0f64; k_max];
    let mut cnt_p = vec![0usize; k_max];
    let half = n as isize / 2;
    for y in 0..n {
        let ky = if y as isize <= half { y as isize } else { y as isize - n as isize };
        for x in 0..n {
            let kx = if x as isize <= half { x as isize } else { x as isize - n as isize };
            let r = ((kx * kx + ky * ky) as f64).sqrt().round() as usize;
            if r >= 1 && r < k_max {
                let rr = re[y * n + x] as f64;
                let ii = im[y * n + x] as f64;
                sum_p[r] += rr * rr + ii * ii;
                cnt_p[r] += 1;
            }
        }
    }

    // Fit log10(P) = a - beta * log10(k) on k in [3, k_fit_max].
    let k_fit_max = (k_max * 3 / 4).min(96);
    let mut pts = Vec::new();
    for k in 3..=k_fit_max {
        if cnt_p[k] > 0 && sum_p[k] > 1e-12 {
            let p = sum_p[k] / cnt_p[k] as f64;
            pts.push(((k as f64).log10(), p.log10(), k));
        }
    }
    if pts.len() < 4 {
        return (0.0, 0.0, 0, Vec::new());
    }
    let m = pts.len() as f64;
    let sx: f64 = pts.iter().map(|p| p.0).sum();
    let sy: f64 = pts.iter().map(|p| p.1).sum();
    let sxx: f64 = pts.iter().map(|p| p.0 * p.0).sum();
    let sxy: f64 = pts.iter().map(|p| p.0 * p.1).sum();
    let denom = m * sxx - sx * sx;
    let slope = if denom.abs() > 1e-9 { (m * sxy - sx * sy) / denom } else { 0.0 };
    let intercept = (sy - slope * sx) / m;
    let beta = (-slope) as f32;

    let mut max_spike_db = 0.0f32;
    let mut max_spike_k = 0usize;
    let mut curve = Vec::with_capacity(pts.len());
    for &(lx, ly, k) in &pts {
        let fit = intercept + slope * lx;
        let spike_db = ((ly - fit) * 10.0) as f32;
        if k >= 5 && spike_db > max_spike_db {
            max_spike_db = spike_db;
            max_spike_k = k;
        }
        curve.push([k as f32, ly as f32]);
    }
    (beta, max_spike_db, max_spike_k, curve)
}

/// Exact O(N log N) descending-elevation union-find topographic prominence.
fn compute_prominence(t: &Terrain, cell_m: f32) -> (f32, f32, f32) {
    let (w, h) = (t.width, t.height);
    let n = w * h;
    let mut order: Vec<usize> = (0..n).filter(|&i| t.is_land(i)).collect();
    if order.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    order.sort_by(|&a, &b| t.elevation_m[b].total_cmp(&t.elevation_m[a]));

    let land_area_100km2 = (order.len() as f32 * cell_m * cell_m) / 1.0e8;
    let mut parent = vec![usize::MAX; n];
    let mut peak_elev = vec![0.0f32; n];
    let mut active = vec![false; n];
    let mut prominences = Vec::new();

    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            let p = parent[x];
            parent[x] = parent[p];
            x = p;
        }
        x
    }

    for &i in &order {
        let e = t.elevation_m[i];
        active[i] = true;
        parent[i] = i;
        peak_elev[i] = e;
        let x = (i % w) as i64;
        let y = (i / w) as i64;

        let mut roots = Vec::with_capacity(8);
        for d in 0..8 {
            if let Some(j) = t.index(x + D8_DX[d], y + D8_DY[d]) {
                if active[j] {
                    let r = find(&mut parent, j);
                    if !roots.contains(&r) {
                        roots.push(r);
                    }
                }
            }
        }
        if roots.is_empty() {
            continue;
        }
        let mut best_root = i;
        let mut best_peak = peak_elev[i];
        for &r in &roots {
            if peak_elev[r] > best_peak {
                best_peak = peak_elev[r];
                best_root = r;
            }
        }
        for r in roots {
            if r == best_root {
                continue;
            }
            prominences.push(peak_elev[r] - e);
            parent[r] = best_root;
        }
        parent[i] = best_root;
    }

    // The highest peak's prominence equals its elevation above sea level.
    let top = t.elevation_m[order[0]] - t.sea_level_m;
    prominences.push(top.max(0.0));

    let c180 = prominences.iter().filter(|&&p| p >= 180.0).count() as f32;
    let c350 = prominences.iter().filter(|&&p| p >= 350.0).count() as f32;
    let max_p = prominences.iter().copied().fold(0.0f32, f32::max);
    let denom = land_area_100km2.max(0.01);
    (c180 / denom, c350 / denom, max_p)
}

/// Strahler stream orders & Horton bifurcation ratio on `flow_dir` (`flow_accum >= 10`).
fn compute_strahler(t: &Terrain) -> (u8, f32) {
    let (w, h) = (t.width, t.height);
    let n = w * h;
    let mut nodes: Vec<usize> = (0..n)
        .filter(|&i| t.is_land(i) && t.flow_accum[i] >= 10)
        .collect();
    if nodes.is_empty() {
        return (0, 0.0);
    }
    // Topological order: ascending flow_accum processes headwaters before confluences.
    nodes.sort_by_key(|&i| t.flow_accum[i]);

    let mut max_in = vec![0u8; n];
    let mut count_max = vec![0u8; n];
    let mut order = vec![0u8; n];
    let mut stream_counts = vec![0usize; 12];

    for &i in &nodes {
        let ord = if max_in[i] == 0 {
            1
        } else if count_max[i] >= 2 {
            max_in[i] + 1
        } else {
            max_in[i]
        };
        order[i] = ord;
        if (ord as usize) < stream_counts.len() {
            // Count a stream segment when order changes or at headwater.
            if max_in[i] == 0 || count_max[i] >= 2 {
                stream_counts[ord as usize] += 1;
            }
        }
        let fd = t.flow_dir[i] as usize;
        if fd < 8 {
            let x = (i % w) as i64;
            let y = (i / w) as i64;
            if let Some(j) = t.index(x + D8_DX[fd], y + D8_DY[fd]) {
                if t.is_land(j) && t.flow_accum[j] >= 10 {
                    if ord > max_in[j] {
                        max_in[j] = ord;
                        count_max[j] = 1;
                    } else if ord == max_in[j] {
                        count_max[j] = count_max[j].saturating_add(1);
                    }
                }
            }
        }
    }

    let max_ord = stream_counts
        .iter()
        .enumerate()
        .filter(|&(_, &c)| c > 0)
        .map(|(o, _)| o as u8)
        .max()
        .unwrap_or(0);

    let mut ratios = Vec::new();
    for o in 1..max_ord as usize {
        if stream_counts[o] > 0 && stream_counts[o + 1] > 0 {
            ratios.push(stream_counts[o] as f32 / stream_counts[o + 1] as f32);
        }
    }
    let mean_rb = if ratios.is_empty() {
        0.0
    } else {
        ratios.iter().sum::<f32>() / ratios.len() as f32
    };
    (max_ord, mean_rb)
}

/// Box-counting fractal dimension of the coastline across box sizes 1, 2, 4, 8, 16 cells.
fn compute_coast_fractal_dim(t: &Terrain) -> f32 {
    let (w, h) = (t.width, t.height);
    let mut coast = Vec::new();
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            if t.is_land(i) && (t.flags[i] & flags::IS_COAST) != 0 {
                coast.push((x, y));
            }
        }
    }
    if coast.len() < 16 {
        return 1.0;
    }
    let sizes = [1usize, 2, 4, 8, 16];
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for &s in &sizes {
        let mut boxes = HashSet::new();
        for &(x, y) in &coast {
            boxes.insert((x / s, y / s));
        }
        if !boxes.is_empty() {
            xs.push((1.0 / s as f64).ln());
            ys.push((boxes.len() as f64).ln());
        }
    }
    let m = xs.len() as f64;
    let sx: f64 = xs.iter().sum();
    let sy: f64 = ys.iter().sum();
    let sxx: f64 = xs.iter().map(|v| v * v).sum();
    let sxy: f64 = xs.iter().zip(ys.iter()).map(|(a, b)| a * b).sum();
    let denom = m * sxx - sx * sx;
    if denom.abs() < 1e-9 {
        1.0
    } else {
        ((m * sxy - sx * sy) / denom).clamp(1.0, 2.0) as f32
    }
}

/// Multi-window Jensen-Shannon divergence of `(elev, slope, rock, cover)` descriptors.
fn compute_spatial_novelty(t: &Terrain, cell_m: f32) -> (f32, f32, f32) {
    let (w, h) = (t.width, t.height);
    let mut bin_of = vec![u8::MAX; w * h];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            if !t.is_land(i) {
                continue;
            }
            let rel = t.elevation_m[i] - t.sea_level_m;
            let eb = if rel < 40.0 {
                0
            } else if rel < 200.0 {
                1
            } else if rel < 700.0 {
                2
            } else {
                3
            };
            let deg = cell_tan_slope(t, x, y, cell_m).atan().to_degrees();
            let sb = if deg < 8.0 { 0 } else if deg < 22.0 { 1 } else { 2 };
            let rb = (t.rock[i] as usize) % 4;
            let cb = (t.cover[i] as usize) % 4;
            bin_of[i] = (eb * 48 + sb * 16 + rb * 4 + cb) as u8;
        }
    }

    let sample_jsd = |dist_m: f32| -> f32 {
        let d = (dist_m / cell_m).round().max(3.0) as usize;
        let win = 5usize;
        let step = (d / 2).max(6);
        let mut sum = 0.0f64;
        let mut cnt = 0usize;
        let mut y = 2usize;
        while y + win + 1 < h {
            let mut x = 2usize;
            while x + win + d + 1 < w {
                let mut h1 = [0.0f64; 192];
                let mut h2 = [0.0f64; 192];
                let mut n1 = 0.0f64;
                let mut n2 = 0.0f64;
                for dy in 0..win {
                    for dx in 0..win {
                        let b1 = bin_of[(y + dy) * w + (x + dx)];
                        if b1 != u8::MAX {
                            h1[b1 as usize] += 1.0;
                            n1 += 1.0;
                        }
                        let b2 = bin_of[(y + dy) * w + (x + dx + d)];
                        if b2 != u8::MAX {
                            h2[b2 as usize] += 1.0;
                            n2 += 1.0;
                        }
                    }
                }
                if n1 >= 10.0 && n2 >= 10.0 {
                    for k in 0..192 {
                        h1[k] /= n1;
                        h2[k] /= n2;
                    }
                    sum += jensen_shannon(&h1, &h2);
                    cnt += 1;
                }
                x += step;
            }
            y += step;
        }
        if cnt == 0 { 0.0 } else { (sum / cnt as f64) as f32 }
    };

    (sample_jsd(500.0), sample_jsd(2000.0), sample_jsd(6000.0))
}

fn jensen_shannon(p: &[f64], q: &[f64]) -> f64 {
    let mut kl_pm = 0.0;
    let mut kl_qm = 0.0;
    for (&pi, &qi) in p.iter().zip(q.iter()) {
        let m = 0.5 * (pi + qi);
        if pi > 1e-12 && m > 1e-12 {
            kl_pm += pi * (pi / m).ln();
        }
        if qi > 1e-12 && m > 1e-12 {
            kl_qm += qi * (qi / m).ln();
        }
    }
    0.5 * (kl_pm + kl_qm) / 2.0f64.ln()
}

// --- Frame image metrics ---

fn compute_frame_metrics(rgba: &[u8], w: u32, h: u32) -> FrameMetrics {
    let (uw, uh) = (w as usize, h as usize);
    let mut pal = HashSet::with_capacity(512);
    let mut lum = vec![0.0f32; uw * uh];
    let mut sat_sum = 0.0f64;
    let mut shadow_cnt = 0usize;

    for i in 0..uw * uh {
        let r = rgba[i * 4];
        let g = rgba[i * 4 + 1];
        let b = rgba[i * 4 + 2];
        let key = ((r as u16 >> 3) << 10) | ((g as u16 >> 3) << 5) | (b as u16 >> 3);
        pal.insert(key);
        let rf = r as f32 / 255.0;
        let gf = g as f32 / 255.0;
        let bf = b as f32 / 255.0;
        let l = 0.2126 * rf + 0.7152 * gf + 0.0722 * bf;
        lum[i] = l;
        if l < 0.22 {
            shadow_cnt += 1;
        }
        let mx = rf.max(gf).max(bf);
        let mn = rf.min(gf).min(bf);
        if mx > 1e-4 {
            sat_sum += ((mx - mn) / mx) as f64;
        }
    }
    let n = (uw * uh).max(1) as f64;
    let mean_l = lum.iter().map(|&v| v as f64).sum::<f64>() / n;
    let var_l = lum.iter().map(|&v| (v as f64 - mean_l).powi(2)).sum::<f64>() / n;
    let mut edges = 0usize;
    for y in 0..uh.saturating_sub(1) {
        for x in 0..uw.saturating_sub(1) {
            let i = y * uw + x;
            let dx = (lum[i + 1] - lum[i]).abs();
            let dy = (lum[i + uw] - lum[i]).abs();
            if dx > 0.08 || dy > 0.08 {
                edges += 1;
            }
        }
    }

    FrameMetrics {
        zoom: String::new(),
        file: String::new(),
        palette_colours_5bit: pal.len(),
        lum_std: var_l.sqrt() as f32,
        sat_mean: (sat_sum / n) as f32,
        edge_density: edges as f32 / n as f32,
        shadow_share: shadow_cnt as f32 / n as f32,
    }
}

// --- Site picker ---

fn pick_world_sites(world: &World, scale: &ScaleConfig, seed: u64) -> Vec<(String, usize, usize)> {
    let t = &world.terrain;
    let (w, h) = (t.width, t.height);
    let cell_m = scale.cell_m as f32;
    let margin = ((2000.0 / cell_m) as usize).min(w / 6).min(h / 6).max(6);
    let min_sep = (4000.0 / cell_m).max(8.0);
    let mut out: Vec<(String, usize, usize)> = Vec::new();

    let mut push_unique = |label: &str, cx: usize, cy: usize| {
        if out.iter().any(|(_, ox, oy)| {
            let dx = *ox as f32 - cx as f32;
            let dy = *oy as f32 - cy as f32;
            dx * dx + dy * dy < (min_sep * 0.45).powi(2)
        }) {
            return false;
        }
        out.push((label.to_string(), cx, cy));
        true
    };

    // Beach & cliff from coast.
    let hash = |i: usize| {
        let mut z = (i as u64 ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z ^= z >> 31;
        (z >> 40) as f32 / (1u64 << 24) as f32
    };
    let mut best_beach: Option<(f32, usize, usize)> = None;
    let mut best_cliff: Option<(f32, usize, usize)> = None;
    for y in margin..h.saturating_sub(margin) {
        for x in margin..w.saturating_sub(margin) {
            let i = y * w + x;
            if !t.is_land(i) || (t.flags[i] & flags::IS_COAST) == 0 {
                continue;
            }
            let e = t.elevation_m[i] - t.sea_level_m;
            let mut max_near = e;
            for dy in -3i64..=3 {
                for dx in -3i64..=3 {
                    if let Some(j) = t.index(x as i64 + dx, y as i64 + dy) {
                        max_near = max_near.max(t.elevation_m[j] - t.sea_level_m);
                    }
                }
            }
            let j = hash(i);
            if e < 6.0 && max_near < 22.0 && best_beach.is_none_or(|b| j > b.0) {
                best_beach = Some((j, x, y));
            }
            if max_near > 65.0 && best_cliff.is_none_or(|b| max_near + j * 10.0 > b.0) {
                best_cliff = Some((max_near + j * 10.0, x, y));
            }
        }
    }
    if let Some((_, x, y)) = best_beach {
        push_unique("beach", x, y);
    }
    if let Some((_, x, y)) = best_cliff {
        push_unique("cliff", x, y);
    }

    // Standard land archetypes via existing focus picker.
    for tag in ["mouth", "source", "ford", "peak", "plateau", "wood"] {
        let p = pick_focus_site(world, scale, tag);
        let cx = ((p.x / scale.cell_m) as usize).clamp(1, w.saturating_sub(2));
        let cy = ((p.z / scale.cell_m) as usize).clamp(1, h.saturating_sub(2));
        push_unique(tag, cx, cy);
    }
    out
}

fn load_sites_tsv(path: &str, seed: u64, scale: &ScaleConfig) -> Result<Vec<(String, usize, usize)>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    Ok(text
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.first()?.parse::<u64>().ok()? == seed).then(|| {
                let x = (f[2].parse::<f64>().unwrap_or(0.0) / scale.cell_m) as usize;
                let y = (f[3].parse::<f64>().unwrap_or(0.0) / scale.cell_m) as usize;
                (f[1].to_string(), x, y)
            })
        })
        .collect())
}

// --- PNG & Diagnostic Map Writers ---

fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    let file = File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())
}

fn write_diagnostic_maps(out_dir: &str, seed: u64, world: &World, scale: &ScaleConfig) -> Result<(), String> {
    let t = &world.terrain;
    let (w, h) = (t.width, t.height);
    let cell_m = scale.cell_m as f32;
    let mut elev_rgba = vec![0u8; w * h * 4];
    let mut slope_rgba = vec![0u8; w * h * 4];
    let mut cover_rgba = vec![0u8; w * h * 4];

    let rock_pal: [[u8; 3]; 8] = [
        [180, 95, 85],
        [95, 165, 105],
        [105, 120, 185],
        [195, 175, 95],
        [165, 105, 175],
        [95, 175, 185],
        [205, 200, 190],
        [110, 110, 115],
    ];

    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let o = i * 4;
            let is_land = t.is_land(i);
            let rel = t.elevation_m[i] - t.sea_level_m;
            let ew = t.index(x as i64 - 1, y as i64).map_or(t.elevation_m[i], |j| t.elevation_m[j]);
            let ee = t.index(x as i64 + 1, y as i64).map_or(t.elevation_m[i], |j| t.elevation_m[j]);
            let en = t.index(x as i64, y as i64 - 1).map_or(t.elevation_m[i], |j| t.elevation_m[j]);
            let es = t.index(x as i64, y as i64 + 1).map_or(t.elevation_m[i], |j| t.elevation_m[j]);
            let gx = (ee - ew) / (2.0 * cell_m);
            let gy = (es - en) / (2.0 * cell_m);
            let shade = (0.72 + (-gx * 0.65 - gy * 0.65) * 2.2).clamp(0.32, 1.25);

            // Elevation hillshade map.
            let base_e = if !is_land {
                [38.0, 78.0, 128.0]
            } else if (t.flags[i] & flags::IS_RIVER) != 0 {
                [72.0, 148.0, 210.0]
            } else if rel < 20.0 {
                [198.0, 192.0, 140.0]
            } else if rel < 200.0 {
                [112.0, 162.0, 92.0]
            } else if rel < 700.0 {
                [152.0, 144.0, 96.0]
            } else if rel < 1500.0 {
                [132.0, 124.0, 118.0]
            } else {
                [232.0, 236.0, 242.0]
            };
            elev_rgba[o] = (base_e[0] * shade).clamp(0.0, 255.0) as u8;
            elev_rgba[o + 1] = (base_e[1] * shade).clamp(0.0, 255.0) as u8;
            elev_rgba[o + 2] = (base_e[2] * shade).clamp(0.0, 255.0) as u8;
            elev_rgba[o + 3] = 255;

            // Slope traversability map.
            let deg = (gx * gx + gy * gy).sqrt().atan().to_degrees();
            let s_rgb = if !is_land {
                [42, 74, 116]
            } else if (t.flags[i] & flags::IS_RIVER) != 0 {
                [80, 175, 240]
            } else if deg < 10.0 {
                [78, 168, 92]
            } else if deg < 25.0 {
                [222, 196, 86]
            } else if deg < 40.0 {
                [226, 122, 58]
            } else {
                [202, 48, 56]
            };
            slope_rgba[o] = s_rgb[0];
            slope_rgba[o + 1] = s_rgb[1];
            slope_rgba[o + 2] = s_rgb[2];
            slope_rgba[o + 3] = 255;

            // Rock/cover map.
            let r_rgb = if !is_land {
                [34, 62, 102]
            } else {
                rock_pal[(t.rock[i] as usize) % 8]
            };
            let canopy_tint = (t.canopy[i] as f32 / 255.0) * 0.4;
            cover_rgba[o] = (r_rgb[0] as f32 * (1.0 - canopy_tint) + 38.0 * canopy_tint) as u8;
            cover_rgba[o + 1] = (r_rgb[1] as f32 * (1.0 - canopy_tint) + 128.0 * canopy_tint) as u8;
            cover_rgba[o + 2] = (r_rgb[2] as f32 * (1.0 - canopy_tint) + 46.0 * canopy_tint) as u8;
            cover_rgba[o + 3] = 255;
        }
    }

    write_png(&Path::new(out_dir).join(format!("{seed}-diag-elev.png")), w as u32, h as u32, &elev_rgba)?;
    write_png(&Path::new(out_dir).join(format!("{seed}-diag-slope.png")), w as u32, h as u32, &slope_rgba)?;
    write_png(&Path::new(out_dir).join(format!("{seed}-diag-cover.png")), w as u32, h as u32, &cover_rgba)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terrain_from_elevation(width: usize, height: usize, elevation_m: Vec<f32>) -> Terrain {
        let n = width * height;
        let f32s = || vec![0.0; n];
        let u8s = || vec![0; n];
        Terrain {
            width,
            height,
            wrap_x: false,
            sea_level_m: 0.0,
            elevation_m,
            water_level_m: f32s(),
            bathymetry_m: f32s(),
            slope: f32s(),
            temperature_c: f32s(),
            moisture: f32s(),
            wind_x: f32s(),
            wind_y: f32s(),
            flow_accum: vec![0; n],
            basin_id: vec![0; n],
            plate_id: vec![0; n],
            flow_dir: u8s(),
            material_id: u8s(),
            biome_id: u8s(),
            resource_mask: u8s(),
            flags: vec![flags::IS_LAND; n],
            shade_seed: u8s(),
            parcel_id: vec![0; n],
            cover: u8s(),
            canopy: u8s(),
            species_a: u8s(),
            species_b: u8s(),
            species_mix: u8s(),
            stand_age: u8s(),
            precip_mm: f32s(),
            warm_month_c: f32s(),
            cold_month_c: f32s(),
            rock: u8s(),
            deposit: u8s(),
            soil_texture: u8s(),
            soil_base: u8s(),
            soil_depth: u8s(),
            drainage: u8s(),
            flood: u8s(),
            landform: u8s(),
            habitat: u8s(),
            heat_load: u8s(),
            exposure: u8s(),
            cold_pool: u8s(),
        }
    }

    #[test]
    fn ring_audit_detects_a_closed_annular_trench() {
        let (w, h) = (64usize, 64usize);
        let (cx, cy, radius, width) = (32.0f32, 32.0f32, 6.5f32, 0.9f32);
        let elevation = (0..w * h)
            .map(|i| {
                let dx = i % w;
                let dy = i / w;
                let r = ((dx as f32 - cx).powi(2) + (dy as f32 - cy).powi(2)).sqrt();
                100.0 - 30.0 * (-((r - radius) / width).powi(2)).exp()
            })
            .collect();
        let terrain = terrain_from_elevation(w, h, elevation);

        let (count, score) = detect_local_ring_anomalies(&terrain, 100.0);
        assert!(
            count > 0,
            "the synthetic circular trench should be detected"
        );
        assert!(
            score > 0.80,
            "the trench should have a strong closed-ring score, got {score:.3}"
        );
    }

    #[test]
    fn ring_audit_ignores_one_sided_radial_slopes() {
        let (w, h) = (64usize, 64usize);
        let (cx, cy) = (32.0f32, 32.0f32);
        for radial_slope in [20.0f32, -20.0] {
            let elevation = (0..w * h)
                .map(|i| {
                    let dx = i % w;
                    let dy = i / w;
                    let r = ((dx as f32 - cx).powi(2) + (dy as f32 - cy).powi(2)).sqrt();
                    100.0 + radial_slope * r
                })
                .collect();
            let terrain = terrain_from_elevation(w, h, elevation);

            let (count, _) = detect_local_ring_anomalies(&terrain, 100.0);
            assert_eq!(
                count, 0,
                "a monotonic bowl or dome is not a closed annular feature"
            );
        }
    }

    #[test]
    fn psd_detects_periodic_ring_spike() {
        let n = 64usize;
        let mut re = vec![0.0f32; n * n];
        let mut im = vec![0.0f32; n * n];
        let k_ring = 10.0f32;
        for y in 0..n {
            for x in 0..n {
                let dx = x as f32 - n as f32 * 0.5;
                let dy = y as f32 - n as f32 * 0.5;
                let r = (dx * dx + dy * dy).sqrt();
                re[y * n + x] = (2.0 * PI * k_ring * r / n as f32).cos();
            }
        }
        let (_beta, spike_db, spike_k, curve) = psd_from_grid(&mut re, &mut im, n);
        assert!(!curve.is_empty());
        assert!(spike_db > 10.0, "expected strong ring spike, got {spike_db} dB");
        assert!((spike_k as isize - k_ring as isize).abs() <= 2, "expected k~10, got {spike_k}");
    }

    #[test]
    fn jensen_shannon_bounds() {
        let a = [0.5, 0.5, 0.0, 0.0];
        let b = [0.0, 0.0, 0.5, 0.5];
        assert!(jensen_shannon(&a, &a) < 1e-6);
        assert!((jensen_shannon(&a, &b) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn orientation_bias_detects_axis_alignment() {
        let iso = [10.0; 8];
        assert!((orientation_bias(&iso) - 1.0).abs() < 1e-4);
        let biased = [30.0, 10.0, 30.0, 10.0, 30.0, 10.0, 30.0, 10.0];
        assert!((orientation_bias(&biased) - 3.0).abs() < 1e-4);
    }
}
