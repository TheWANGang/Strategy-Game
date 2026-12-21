//! Standalone visual quality, clarity, shader-artifact & temporal stability evaluation (`--visual-eval`).
//!
//! Deliberately separated from `--world-eval` (geology/hydrology/traversability): this tool
//! evaluates the *rendered picture* and *motion* on a fixed set of golden sites, supporting fast
//! shader iteration with `VIEWER_SHADER_DIR`.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use glam::DVec3;
use serde::Serialize;

use super::config::ScaleConfig;
use super::ground::LatPointCpu;
use super::tools::pick_focus_site;
use super::{ART_SCALE, CdlodRenderer, NO_WATER};
use crate::world;

#[derive(Debug, Clone, Serialize)]
pub struct VisualSuiteReport {
    pub preset: String,
    pub seed: u64,
    pub width: u32,
    pub height: u32,
    pub status: String,
    pub warnings: Vec<String>,
    pub elapsed_ms: u64,
    pub sites: Vec<VisualSiteReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VisualSiteReport {
    pub name: String,
    pub x_m: f32,
    pub z_m: f32,
    pub warnings: Vec<String>,
    pub frames: Vec<VisualFrameReport>,
    pub rot_frames: Vec<RotFrameReport>,
    pub anim_gif_frames: Vec<String>,
    pub pan_gif_frames: Vec<String>,
    pub zoom_lum_drift: Option<f32>,
    pub pan_diff_pct: Option<f32>,
    pub temporal: Option<TemporalReport>,
    pub physics_alignment: Option<PhysicsAlignmentReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RotFrameReport {
    pub zoom: String,
    pub yaw_deg: f32,
    pub file: String,
    pub tex_to_form_ratio: f32,
    pub orphan_dab_pct: f32,
    pub sky_hole_pct: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct VisualFrameReport {
    pub zoom: String,
    pub file: String,
    pub tex_to_form_ratio: f32,
    pub orphan_dab_pct: f32,
    pub checkerboard_pct: f32,
    pub coherence_mean: f32,
    pub noise_energy_pct: f32,
    pub sky_hole_pct: f32,
    pub val_dark_pct: f32,
    pub val_mid_pct: f32,
    pub val_bright_pct: f32,
    pub clip_black_pct: f32,
    pub clip_white_pct: f32,
    pub sat_mean: f32,
    pub sat_p95: f32,
    pub hue_clusters: usize,
    pub palette_5bit: usize,
    pub edge_density: f32,
    pub quadrant_saliency_cv: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct TemporalReport {
    pub frames: usize,
    pub changed_pct: f32,
    pub flicker_pct: f32,
    pub lum_std_min: f32,
    pub lum_std_max: f32,
    pub contrast_dip_pct: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct PhysicsAlignmentReport {
    pub zoom: String,
    pub wet_dabs: usize,
    pub dry_dabs: usize,
    pub water_depth_lum_rho: f32,
    pub river_flow_alignment: f32,
    pub pure_white_water_pct: f32,
    pub shallow_patchiness_ratio: f32,
    pub water_center_doming_m: f32,
    pub bank_grey_rim_pct: f32,
    pub river_components: usize,
    pub false_white_collar_pct: f32,
    pub normal_light_rho: f32,
}

fn big_buffers(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let a = adapter.limits();
    wgpu::Limits {
        max_storage_buffer_binding_size: a.max_storage_buffer_binding_size,
        max_buffer_size: a.max_buffer_size,
        ..wgpu::Limits::default()
    }
}

/// CLI:
/// `worldgen-viewer --visual-eval <out_dir> [preset=continents] [seed=4001] [w=640] [h=360]`
///
/// Env knobs:
/// - `VISUAL_TAGS=ford,mouth,beach,peak,wood,plateau`
/// - `VISUAL_NO_IMAGES=1` (skips saving site PNG frames)
pub fn run_visual_eval(args: &[String]) -> Result<(), String> {
    let t_start = std::time::Instant::now();
    let out_dir = args.first().ok_or("missing out_dir")?.clone();
    let preset = args.get(1).cloned().unwrap_or_else(|| "continents".into());
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(4001);
    let w: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(640);
    let h: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(360);
    let no_images = std::env::var_os("VISUAL_NO_IMAGES").is_some();
    let no_gifs = std::env::var_os("VISUAL_NO_GIFS").is_some();
    let tags: Vec<String> = std::env::var("VISUAL_TAGS")
        .ok()
        .map(|s| {
            s.split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect()
        })
        .unwrap_or_else(|| {
            vec![
                "ford", "mouth", "outlet", "source", "peak", "wood", "plateau",
            ]
            .into_iter()
            .map(String::from)
            .collect()
        });

    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;

    let world = world::generate(&preset, seed, 6, 1, &world::Shape::default())
        .map_err(|e| e.to_string())?;
    let scale = ScaleConfig::default();

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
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
    println!(
        "visual-eval GPU: {} ({:?}, {:?})",
        info.name, info.backend, info.device_type
    );
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("visual eval"),
        required_limits: big_buffers(&adapter),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;

    let mut renderer = CdlodRenderer::new(&device, scale);
    renderer.load_world(&device, &queue, &world);
    renderer.set_recipe(super::tools::recipe(&preset, seed));

    let zooms: [(&str, f32, f32); 5] = [
        ("superclose", 70.0, 36.0), // exact MIN_HALF_W_M max viewer zoom
        ("vclose", 180.0, 36.0),
        ("close", 400.0, 36.0),
        ("mid", 1400.0, 36.0),
        ("far", 5000.0, 36.0),
    ];
    let rot_zooms: [(&str, f32, f32); 3] = [
        ("superclose", 70.0, 36.0),
        ("close", 400.0, 36.0),
        ("mid", 1400.0, 36.0),
    ];
    let rot_yaws: [f32; 4] = [45.0, 135.0, 225.0, 315.0];
    let yaw = 45.0_f32;
    let bursts_dir = Path::new(&out_dir).join("bursts");
    if !no_images && !no_gifs {
        std::fs::create_dir_all(&bursts_dir).map_err(|e| e.to_string())?;
    }

    let mut site_reports = Vec::new();
    let mut all_warnings = Vec::new();
    let mut summary_tsv = String::from(
        "site\tsuper_t2f\tclose_t2f\tclose_orphan%\tclose_sky%\tpan_diff%\tflicker%\t\
         depth_rho\tflow_align\twhite%\tpatchy_x\tdome_m\tgrey_rim%\tfrags\tnorm_rho\n",
    );

    for tag in &tags {
        let mut target = pick_focus_site(&world, &scale, tag);
        if target.y == 0.0 {
            let cx =
                ((target.x / scale.cell_m) as usize).min(world.terrain.width.saturating_sub(1));
            let cz =
                ((target.z / scale.cell_m) as usize).min(world.terrain.height.saturating_sub(1));
            target.y = world.terrain.surface_m(cz * world.terrain.width + cx) as f64;
        }

        let mut frames = Vec::new();
        let mut rot_frames = Vec::new();
        let mut anim_gif_frames = Vec::new();
        let mut pan_gif_frames = Vec::new();
        let mut close_rgba: Option<Vec<u8>> = None;
        let mut mid_rgba: Option<Vec<u8>> = None;
        let mut phys_align: Option<PhysicsAlignmentReport> = None;
        let mut unheld = (0usize, 0usize);

        renderer.time_override_s = Some(0.0);
        for (zl, half_w, pitch) in zooms {
            let rgba =
                renderer.render_snapshot(&device, &queue, target, half_w, yaw, pitch, w, h)?;
            if matches!(zl, "superclose" | "vclose" | "close") {
                if let Some((_, pts)) = renderer.read_ground_lattice(&device, &queue)? {
                    let (n, edges) = unheld_water(&pts);
                    unheld = (unheld.0 + n, unheld.1 + edges);
                }
            }
            if zl == "superclose" {
                if matches!(
                    tag.as_str(),
                    "ford"
                        | "mouth"
                        | "outlet"
                        | "beach"
                        | "peak"
                        | "source"
                        | "stony"
                        | "waterfall"
                ) {
                    if let Some((n, pts)) = renderer.read_ground_lattice(&device, &queue)? {
                        // The sun this frame was lit by (the view dump's frame record), not a
                        // copy of it that can drift from the renderer's.
                        let sun_dir = renderer
                            .last_frame()
                            .map(|f| glam::Vec3::from_array(f.sun_dir))
                            .ok_or("no frame record")?;
                        phys_align = Some(analyze_lattice_physics(zl, n, &pts, sun_dir));
                    }
                }
            } else if zl == "close" {
                close_rgba = Some(rgba.clone());
            } else if zl == "mid" {
                mid_rgba = Some(rgba.clone());
            }
            let file = format!("{seed}-{tag}-{zl}.png");
            if !no_images {
                write_png(&Path::new(&out_dir).join(&file), w, h, &rgba)?;
            }
            let mut m = analyze_frame(&rgba, w, h);
            m.zoom = zl.to_string();
            m.file = file;
            frames.push(m);
        }

        // Per-site rotation matrix: 4 compass angles x (superclose, close, mid).
        for (zl, half_w, pitch) in rot_zooms {
            for &ry in &rot_yaws {
                let rgba =
                    renderer.render_snapshot(&device, &queue, target, half_w, ry, pitch, w, h)?;
                let file = format!("{seed}-{tag}-rot-{zl}-{ry:.0}.png");
                if !no_images {
                    write_png(&Path::new(&out_dir).join(&file), w, h, &rgba)?;
                }
                let fm = analyze_frame(&rgba, w, h);
                rot_frames.push(RotFrameReport {
                    zoom: zl.to_string(),
                    yaw_deg: ry,
                    file,
                    tex_to_form_ratio: fm.tex_to_form_ratio,
                    orphan_dab_pct: fm.orphan_dab_pct,
                    sky_hole_pct: fm.sky_hole_pct,
                });
            }
        }

        // Zoom mean-luminance conservation: compare close view against central footprint of mid.
        let zoom_lum_drift = match (&close_rgba, &mid_rgba) {
            (Some(c), Some(m)) => Some(mean_lum_full(c, w, h) - mean_lum_center_crop(m, w, h, 3)),
            _ => None,
        };

        // Static-land pan invariance + pan GIF burst on ford/mouth/wood/stony/waterfall.
        let pan_diff_pct = if matches!(
            tag.as_str(),
            "wood" | "mouth" | "ford" | "stony" | "waterfall"
        ) {
            let half_w = 400.0_f32;
            let shift_art_px = 4_i32;
            let shift_px = shift_art_px * ART_SCALE as i32;
            let px_m = (2.0 * half_w) / w as f32;
            let yaw_rad = yaw.to_radians();
            let right_x = yaw_rad.cos() as f64;
            let right_z = -yaw_rad.sin() as f64;
            let panned = DVec3::new(
                target.x + right_x * (shift_px as f64 * px_m as f64),
                target.y,
                target.z + right_z * (shift_px as f64 * px_m as f64),
            );
            let panned_rgba =
                renderer.render_snapshot(&device, &queue, panned, half_w, yaw, 36.0, w, h)?;
            let diff = close_rgba
                .as_ref()
                .map(|base| pan_diff(base, &panned_rgba, w, h, shift_px));

            if !no_images && !no_gifs {
                for step in 0..10i32 {
                    let off = (step - 4) * (ART_SCALE as i32 * 2);
                    let pt = DVec3::new(
                        target.x + right_x * (off as f64 * px_m as f64),
                        target.y,
                        target.z + right_z * (off as f64 * px_m as f64),
                    );
                    let rgba =
                        renderer.render_snapshot(&device, &queue, pt, half_w, yaw, 36.0, w, h)?;
                    let rel = format!("bursts/{seed}-{tag}-pan-{step:02}.png");
                    write_png(&Path::new(&out_dir).join(&rel), w, h, &rgba)?;
                    pan_gif_frames.push(rel);
                }
            }
            diff
        } else {
            None
        };

        // Temporal burst & animation GIF on water sites (flicker & Valve dual-phase contrast dip).
        let temporal = if matches!(tag.as_str(), "ford" | "mouth" | "stony" | "waterfall") {
            let n_frames = if !no_images && !no_gifs { 10 } else { 4 };
            let mut seq = Vec::with_capacity(4);
            for k in 0..n_frames {
                renderer.time_override_s = Some(k as f32 * 0.2);
                let rgba =
                    renderer.render_snapshot(&device, &queue, target, 400.0, yaw, 36.0, w, h)?;
                if !no_images && !no_gifs {
                    let rel = format!("bursts/{seed}-{tag}-anim-{k:02}.png");
                    write_png(&Path::new(&out_dir).join(&rel), w, h, &rgba)?;
                    anim_gif_frames.push(rel);
                }
                if k < 4 {
                    seq.push(rgba);
                }
            }
            renderer.time_override_s = Some(0.0);
            Some(analyze_temporal(&seq, w, h))
        } else {
            None
        };

        let site_warns = collect_site_warnings(tag, &frames, pan_diff_pct, &temporal, &phys_align);
        for sw in &site_warns {
            all_warnings.push(format!("{tag}: {sw}"));
        }

        let mf = &frames[0]; // macro (85m)
        let cf = &frames[2]; // close (400m)
        let fmt_opt = |o: Option<f32>, prec: usize| match o {
            Some(v) => format!("{v:.prec$}"),
            None => "n/a".into(),
        };
        let fmt_opt_u = |o: Option<usize>| match o {
            Some(v) => format!("{v}"),
            None => "n/a".into(),
        };
        summary_tsv += &format!(
            "{tag}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            mf.tex_to_form_ratio,
            cf.tex_to_form_ratio,
            cf.orphan_dab_pct,
            cf.sky_hole_pct,
            fmt_opt(pan_diff_pct, 2),
            fmt_opt(temporal.as_ref().map(|t| t.flicker_pct), 1),
            fmt_opt(phys_align.as_ref().map(|p| p.water_depth_lum_rho), 2),
            fmt_opt(phys_align.as_ref().map(|p| p.river_flow_alignment), 2),
            fmt_opt(phys_align.as_ref().map(|p| p.pure_white_water_pct), 1),
            fmt_opt(phys_align.as_ref().map(|p| p.shallow_patchiness_ratio), 2),
            fmt_opt(phys_align.as_ref().map(|p| p.water_center_doming_m), 2),
            fmt_opt(phys_align.as_ref().map(|p| p.bank_grey_rim_pct), 1),
            fmt_opt_u(phys_align.as_ref().map(|p| p.river_components)),
            fmt_opt(phys_align.as_ref().map(|p| p.normal_light_rho), 2),
        );

        if unheld.1 > 0 {
            println!(
                "  {tag}: unheld water at {} of {} shore edges",
                unheld.0, unheld.1
            );
        }
        println!(
            "site {tag:7} | macro_t2f={:.2} close_t2f={:.2} sky={:.1}% pan={}% flick={}% | \
             white={}% patchy={}x dome={}m grey_rim={}% frags={} drho={} flow={}",
            mf.tex_to_form_ratio,
            cf.tex_to_form_ratio,
            cf.sky_hole_pct,
            fmt_opt(pan_diff_pct, 1),
            fmt_opt(temporal.as_ref().map(|t| t.flicker_pct), 1),
            fmt_opt(phys_align.as_ref().map(|p| p.pure_white_water_pct), 1),
            fmt_opt(phys_align.as_ref().map(|p| p.shallow_patchiness_ratio), 2),
            fmt_opt(phys_align.as_ref().map(|p| p.water_center_doming_m), 2),
            fmt_opt(phys_align.as_ref().map(|p| p.bank_grey_rim_pct), 1),
            fmt_opt_u(phys_align.as_ref().map(|p| p.river_components)),
            fmt_opt(phys_align.as_ref().map(|p| p.water_depth_lum_rho), 2),
            fmt_opt(phys_align.as_ref().map(|p| p.river_flow_alignment), 2),
        );
        for sw in &site_warns {
            println!("  ! {sw}");
        }

        site_reports.push(VisualSiteReport {
            name: tag.clone(),
            x_m: target.x as f32,
            z_m: target.z as f32,
            warnings: site_warns,
            frames,
            rot_frames,
            anim_gif_frames,
            pan_gif_frames,
            zoom_lum_drift,
            pan_diff_pct,
            temporal,
            physics_alignment: phys_align,
        });
    }

    let status = if all_warnings.is_empty() {
        "PASS"
    } else {
        "WARN"
    }
    .to_string();
    let elapsed_ms = t_start.elapsed().as_millis() as u64;
    let report = VisualSuiteReport {
        preset,
        seed,
        width: w,
        height: h,
        status,
        warnings: all_warnings,
        elapsed_ms,
        sites: site_reports,
    };

    std::fs::write(
        Path::new(&out_dir).join("visual_report.json"),
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(Path::new(&out_dir).join("visual_summary.tsv"), summary_tsv)
        .map_err(|e| e.to_string())?;
    println!(
        "visual-eval done in {elapsed_ms} ms [{0}] -> {out_dir}",
        report.status
    );
    Ok(())
}

fn collect_site_warnings(
    _tag: &str,
    frames: &[VisualFrameReport],
    pan_diff_pct: Option<f32>,
    temporal: &Option<TemporalReport>,
    phys: &Option<PhysicsAlignmentReport>,
) -> Vec<String> {
    let mut w = Vec::new();
    for f in frames {
        if f.sky_hole_pct > 0.5 {
            w.push(format!(
                "{}: sky/clipping hole {:.1}% > 0.5%",
                f.zoom, f.sky_hole_pct
            ));
        }
        if f.orphan_dab_pct > 5.0 {
            w.push(format!(
                "{}: orphan dabs {:.1}% > 5%",
                f.zoom, f.orphan_dab_pct
            ));
        }
        if f.checkerboard_pct > 4.0 {
            w.push(format!(
                "{}: checkerboard dither {:.1}% > 4%",
                f.zoom, f.checkerboard_pct
            ));
        }
    }
    if let Some(pd) = pan_diff_pct {
        if pd > 25.0 {
            w.push(format!("pan diff {:.1}% > 25% (possible crawl/drift)", pd));
        }
    }
    if let Some(t) = temporal {
        if t.flicker_pct > 30.0 {
            w.push(format!("temporal flicker {:.1}% > 30%", t.flicker_pct));
        }
        if t.contrast_dip_pct > 15.0 {
            w.push(format!("contrast dip {:.1}% > 15%", t.contrast_dip_pct));
        }
    }
    if let Some(p) = phys {
        if p.wet_dabs > 100 && p.water_depth_lum_rho > -0.25 {
            w.push(format!(
                "weak depth-lum monotonicity rho={:.2}",
                p.water_depth_lum_rho
            ));
        }
        if p.pure_white_water_pct > 6.0 {
            w.push(format!(
                "pure-white water {:.1}% > 6%",
                p.pure_white_water_pct
            ));
        }
        if p.shallow_patchiness_ratio > 2.5 {
            w.push(format!(
                "patchy shallows {:.2}x mid > 2.5x",
                p.shallow_patchiness_ratio
            ));
        }
        if p.water_center_doming_m > 0.15 {
            w.push(format!(
                "raised river middle +{:.2}m above edge",
                p.water_center_doming_m
            ));
        }
        if p.bank_grey_rim_pct > 18.0 {
            w.push(format!(
                "desaturated grey bank rim {:.1}% > 18%",
                p.bank_grey_rim_pct
            ));
        }
        if p.false_white_collar_pct > 8.0 {
            w.push(format!(
                "false white collar {:.1}% > 8%",
                p.false_white_collar_pct
            ));
        }
    }
    w
}

// --- Frame metrics ---

fn lum_of(r: u8, g: u8, b: u8) -> f32 {
    0.2126 * (r as f32 / 255.0) + 0.7152 * (g as f32 / 255.0) + 0.0722 * (b as f32 / 255.0)
}

fn analyze_frame(rgba: &[u8], w: u32, h: u32) -> VisualFrameReport {
    let (uw, uh) = (w as usize, h as usize);
    let n = uw * uh;
    let mut lum = vec![0.0f32; n];
    let mut pal = HashSet::with_capacity(256);
    let mut hue_bins = [0.0f64; 12];
    let mut sats = Vec::with_capacity(n);
    let mut sat_sum = 0.0f64;
    let mut dark = 0usize;
    let mut mid = 0usize;
    let mut bright = 0usize;
    let mut clip_b = 0usize;
    let mut clip_w = 0usize;
    let mut sky_like = 0usize;

    for i in 0..n {
        let r = rgba[i * 4];
        let g = rgba[i * 4 + 1];
        let b = rgba[i * 4 + 2];
        let key = ((r as u16 >> 3) << 10) | ((g as u16 >> 3) << 5) | (b as u16 >> 3);
        pal.insert(key);
        let l = lum_of(r, g, b);
        lum[i] = l;
        if l < 0.25 {
            dark += 1;
        } else if l <= 0.70 {
            mid += 1;
        } else {
            bright += 1;
        }
        if r <= 3 && g <= 3 && b <= 3 {
            clip_b += 1;
        }
        if r >= 252 && g >= 252 && b >= 252 {
            clip_w += 1;
        }

        let rf = r as f32 / 255.0;
        let gf = g as f32 / 255.0;
        let bf = b as f32 / 255.0;
        // Detect sky gradient pixels (`art/light.wgsl`: SKY_TOP 0.36,0.54,0.80 -> SKY_HORIZON 0.75,0.83,0.89).
        if bf > gf && gf > rf && bf > 0.65 && (rf / bf) > 0.40 && (rf / bf) < 0.88 {
            let t = ((rf - 0.36) / (0.75 - 0.36)).clamp(0.0, 1.0);
            let eg = 0.54 + (0.83 - 0.54) * t;
            let eb = 0.80 + (0.89 - 0.80) * t;
            if (gf - eg).abs() < 0.045 && (bf - eb).abs() < 0.045 {
                sky_like += 1;
            }
        }

        let mx = rf.max(gf).max(bf);
        let mn = rf.min(gf).min(bf);
        let d = mx - mn;
        let s = if mx > 1e-4 { d / mx } else { 0.0 };
        sats.push(s);
        sat_sum += s as f64;
        if d > 0.08 {
            let hue = if (mx - rf).abs() < 1e-5 {
                ((gf - bf) / d).rem_euclid(6.0)
            } else if (mx - gf).abs() < 1e-5 {
                (bf - rf) / d + 2.0
            } else {
                (rf - gf) / d + 4.0
            };
            let hb = ((hue / 6.0) * 12.0).floor() as usize % 12;
            hue_bins[hb] += d as f64;
        }
    }

    sats.sort_by(f32::total_cmp);
    let sat_p95 = sats
        .get(((n.saturating_sub(1)) as f32 * 0.95) as usize)
        .copied()
        .unwrap_or(0.0);
    let hue_total: f64 = hue_bins.iter().sum();
    let hue_clusters = if hue_total > 1e-4 {
        hue_bins.iter().filter(|&&v| v / hue_total > 0.04).count()
    } else {
        0
    };

    // Texture-to-form contrast ratio via separable box blur (radius 8 -> ~sigma 5-7 px).
    let blurred = box_blur(&lum, uw, uh, 8);
    let mean_form = blurred.iter().map(|&v| v as f64).sum::<f64>() / n.max(1) as f64;
    let var_form = blurred
        .iter()
        .map(|&v| (v as f64 - mean_form).powi(2))
        .sum::<f64>()
        / n.max(1) as f64;
    let var_tex = lum
        .iter()
        .zip(blurred.iter())
        .map(|(&l, &b)| (l as f64 - b as f64).powi(2))
        .sum::<f64>()
        / n.max(1) as f64;
    let tex_to_form_ratio = (var_tex / var_form.max(1e-6)) as f32;

    // Orphan dab ratio (`1x1` isolated pixel islands with ΔL > 0.06 vs all 4 neighbors).
    let mut orphans = 0usize;
    let mut edges = 0usize;
    let mut quad_edges = [0usize; 12];
    let mut quad_cnt = [0usize; 12];
    for y in 1..uh.saturating_sub(1) {
        let qy = (y * 3 / uh).min(2);
        for x in 1..uw.saturating_sub(1) {
            let qx = (x * 4 / uw).min(3);
            let i = y * uw + x;
            let c = lum[i];
            let dl_w = (c - lum[i - 1]).abs();
            let dl_e = (c - lum[i + 1]).abs();
            let dl_n = (c - lum[i - uw]).abs();
            let dl_s = (c - lum[i + uw]).abs();
            if dl_w > 0.06 && dl_e > 0.06 && dl_n > 0.06 && dl_s > 0.06 {
                orphans += 1;
            }
            let is_edge = dl_e > 0.08 || dl_s > 0.08;
            if is_edge {
                edges += 1;
                quad_edges[qy * 4 + qx] += 1;
            }
            quad_cnt[qy * 4 + qx] += 1;
        }
    }
    let interior_n = ((uw.saturating_sub(2)) * (uh.saturating_sub(2))).max(1) as f32;

    // 2x2 checkerboard / dither density.
    let mut chk = 0usize;
    let mut chk_tot = 0usize;
    for y in 0..uh.saturating_sub(1) {
        for x in 0..uw.saturating_sub(1) {
            let i = y * uw + x;
            let a = lum[i];
            let b = lum[i + 1];
            let c = lum[i + uw];
            let d = lum[i + uw + 1];
            chk_tot += 1;
            if (a - d).abs() < 0.025 && (b - c).abs() < 0.025 && (a - b).abs() > 0.05 {
                chk += 1;
            }
        }
    }

    // Structure tensor coherence vs. high-energy isotropic chatter.
    let (coherence_mean, noise_energy_pct) = structure_tensor_stats(&lum, uw, uh);

    // Quadrant saliency coefficient of variation.
    let mut q_dens = Vec::with_capacity(12);
    for k in 0..12 {
        if quad_cnt[k] > 0 {
            q_dens.push(quad_edges[k] as f64 / quad_cnt[k] as f64);
        }
    }
    let q_mean = q_dens.iter().sum::<f64>() / q_dens.len().max(1) as f64;
    let q_var =
        q_dens.iter().map(|&v| (v - q_mean).powi(2)).sum::<f64>() / q_dens.len().max(1) as f64;
    let quadrant_saliency_cv = (q_var.sqrt() / q_mean.max(1e-4)) as f32;

    let nf = n.max(1) as f32;
    VisualFrameReport {
        zoom: String::new(),
        file: String::new(),
        tex_to_form_ratio,
        orphan_dab_pct: orphans as f32 * 100.0 / interior_n,
        checkerboard_pct: chk as f32 * 100.0 / chk_tot.max(1) as f32,
        coherence_mean,
        noise_energy_pct,
        sky_hole_pct: sky_like as f32 * 100.0 / nf,
        val_dark_pct: dark as f32 * 100.0 / nf,
        val_mid_pct: mid as f32 * 100.0 / nf,
        val_bright_pct: bright as f32 * 100.0 / nf,
        clip_black_pct: clip_b as f32 * 100.0 / nf,
        clip_white_pct: clip_w as f32 * 100.0 / nf,
        sat_mean: (sat_sum / n.max(1) as f64) as f32,
        sat_p95,
        hue_clusters,
        palette_5bit: pal.len(),
        edge_density: edges as f32 / interior_n,
        quadrant_saliency_cv,
    }
}

fn box_blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut tmp = vec![0.0f32; w * h];
    let mut dst = vec![0.0f32; w * h];
    for y in 0..h {
        let row = y * w;
        let mut sum = 0.0f32;
        let mut cnt = 0usize;
        for x in 0..r.min(w) {
            sum += src[row + x];
            cnt += 1;
        }
        for x in 0..w {
            if x + r < w {
                sum += src[row + x + r];
                cnt += 1;
            }
            if x > r {
                sum -= src[row + x - r - 1];
                cnt -= 1;
            }
            tmp[row + x] = sum / cnt.max(1) as f32;
        }
    }
    for x in 0..w {
        let mut sum = 0.0f32;
        let mut cnt = 0usize;
        for y in 0..r.min(h) {
            sum += tmp[y * w + x];
            cnt += 1;
        }
        for y in 0..h {
            if y + r < h {
                sum += tmp[(y + r) * w + x];
                cnt += 1;
            }
            if y > r {
                sum -= tmp[(y - r - 1) * w + x];
                cnt -= 1;
            }
            dst[y * w + x] = sum / cnt.max(1) as f32;
        }
    }
    dst
}

fn structure_tensor_stats(lum: &[f32], w: usize, h: usize) -> (f32, f32) {
    let mut coh_sum = 0.0f64;
    let mut coh_cnt = 0usize;
    let mut noise_cnt = 0usize;
    // Sample every 2 px with a 3x3 tensor window.
    let mut y = 2usize;
    while y + 2 < h {
        let mut x = 2usize;
        while x + 2 < w {
            let mut jxx = 0.0f32;
            let mut jyy = 0.0f32;
            let mut jxy = 0.0f32;
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    let yy = (y as isize + dy) as usize;
                    let xx = (x as isize + dx) as usize;
                    let gx = lum[yy * w + xx + 1] - lum[yy * w + xx - 1];
                    let gy = lum[(yy + 1) * w + xx] - lum[(yy - 1) * w + xx];
                    jxx += gx * gx;
                    jyy += gy * gy;
                    jxy += gx * gy;
                }
            }
            let trace = jxx + jyy;
            if trace > 0.015 {
                let disc = ((jxx - jyy) * (jxx - jyy) + 4.0 * jxy * jxy).sqrt();
                let coh = (disc / trace).clamp(0.0, 1.0);
                coh_sum += coh as f64;
                coh_cnt += 1;
                if trace > 0.06 && coh < 0.35 {
                    noise_cnt += 1;
                }
            }
            x += 2;
        }
        y += 2;
    }
    let mean_c = if coh_cnt > 0 {
        (coh_sum / coh_cnt as f64) as f32
    } else {
        0.0
    };
    let noise_pct = if coh_cnt > 0 {
        noise_cnt as f32 * 100.0 / coh_cnt as f32
    } else {
        0.0
    };
    (mean_c, noise_pct)
}

fn mean_lum_full(rgba: &[u8], w: u32, h: u32) -> f32 {
    let n = (w as usize) * (h as usize);
    let s: f64 = (0..n)
        .map(|i| lum_of(rgba[i * 4], rgba[i * 4 + 1], rgba[i * 4 + 2]) as f64)
        .sum();
    (s / n.max(1) as f64) as f32
}

fn mean_lum_center_crop(rgba: &[u8], w: u32, h: u32, div: usize) -> f32 {
    let (uw, uh) = (w as usize, h as usize);
    let cw = (uw / div).max(1);
    let ch = (uh / div).max(1);
    let x0 = (uw - cw) / 2;
    let y0 = (uh - ch) / 2;
    let mut s = 0.0f64;
    for y in y0..y0 + ch {
        for x in x0..x0 + cw {
            let i = (y * uw + x) * 4;
            s += lum_of(rgba[i], rgba[i + 1], rgba[i + 2]) as f64;
        }
    }
    (s / (cw * ch) as f64) as f32
}

fn pan_diff(base: &[u8], panned: &[u8], w: u32, h: u32, shift_px: i32) -> f32 {
    let (uw, uh) = (w as usize, h as usize);
    let mut diff = 0usize;
    let mut tot = 0usize;
    for y in 0..uh {
        for x in 0..uw {
            let px = x as i32 - shift_px;
            if px < 0 || px >= uw as i32 {
                continue;
            }
            let i0 = (y * uw + x) * 4;
            let i1 = (y * uw + px as usize) * 4;
            let dl = (lum_of(base[i0], base[i0 + 1], base[i0 + 2])
                - lum_of(panned[i1], panned[i1 + 1], panned[i1 + 2]))
            .abs();
            tot += 1;
            if dl > 0.05 {
                diff += 1;
            }
        }
    }
    diff as f32 * 100.0 / tot.max(1) as f32
}

fn analyze_temporal(seq: &[Vec<u8>], w: u32, h: u32) -> TemporalReport {
    let n = (w as usize) * (h as usize);
    let lums: Vec<Vec<f32>> = seq
        .iter()
        .map(|rgba| {
            (0..n)
                .map(|i| lum_of(rgba[i * 4], rgba[i * 4 + 1], rgba[i * 4 + 2]))
                .collect()
        })
        .collect();
    let mut stds = Vec::with_capacity(lums.len());
    for l in &lums {
        let m = l.iter().map(|&v| v as f64).sum::<f64>() / n.max(1) as f64;
        let v = l.iter().map(|&x| (x as f64 - m).powi(2)).sum::<f64>() / n.max(1) as f64;
        stds.push(v.sqrt() as f32);
    }
    let min_s = stds.iter().copied().fold(f32::INFINITY, f32::min);
    let max_s = stds.iter().copied().fold(0.0f32, f32::max);
    let dip = if max_s > 1e-5 {
        (max_s - min_s) * 100.0 / max_s
    } else {
        0.0
    };

    let mut changed = 0usize;
    let mut flicker = 0usize;
    if lums.len() >= 3 {
        for i in 0..n {
            let d1 = lums[1][i] - lums[0][i];
            let d2 = lums[2][i] - lums[1][i];
            if d1.abs() > 0.03 || d2.abs() > 0.03 {
                changed += 1;
                if d1 * d2 < -0.0004 {
                    flicker += 1;
                }
            }
        }
    }
    TemporalReport {
        frames: seq.len(),
        changed_pct: changed as f32 * 100.0 / n.max(1) as f32,
        flicker_pct: if changed > 0 {
            flicker as f32 * 100.0 / changed as f32
        } else {
            0.0
        },
        lum_std_min: min_s,
        lum_std_max: max_s,
        contrast_dip_pct: dip,
    }
}

// --- Physics-to-pixel alignment on GPU LatPoint ---

fn analyze_lattice_physics(
    zoom: &str,
    n: i32,
    pts: &[LatPointCpu],
    sun: glam::Vec3,
) -> PhysicsAlignmentReport {
    use std::collections::VecDeque;
    if n <= 2 || pts.len() != (n as usize) * (n as usize) {
        return PhysicsAlignmentReport {
            zoom: zoom.to_string(),
            wet_dabs: 0,
            dry_dabs: 0,
            water_depth_lum_rho: 0.0,
            river_flow_alignment: 0.0,
            pure_white_water_pct: 0.0,
            shallow_patchiness_ratio: 0.0,
            water_center_doming_m: 0.0,
            bank_grey_rim_pct: 0.0,
            river_components: 0,
            false_white_collar_pct: 0.0,
            normal_light_rho: 0.0,
        };
    }
    let mut spacing = 0.0f32;
    let mut map: HashMap<(i32, i32), usize> = HashMap::with_capacity(pts.len() / 2);
    for (idx, p) in pts.iter().enumerate() {
        if p.key[3] != 1 || p.pk[2] == 0 {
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

    let unpack_rgb = |pk: u32| -> (u8, u8, u8) {
        (
            (pk & 0xFF) as u8,
            ((pk >> 8) & 0xFF) as u8,
            ((pk >> 16) & 0xFF) as u8,
        )
    };
    let unpack_lum = |pk: u32| -> f32 {
        let (r, g, b) = unpack_rgb(pk);
        lum_of(r, g, b)
    };
    let unpack_sat = |pk: u32| -> f32 {
        let (r, g, b) = unpack_rgb(pk);
        let (rf, gf, bf) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
        let mx = rf.max(gf).max(bf);
        let mn = rf.min(gf).min(bf);
        if mx > 1e-4 { (mx - mn) / mx } else { 0.0 }
    };
    let unpack_normal = |pk: u32| -> glam::Vec3 {
        let nx = ((pk & 0xFF) as f32 / 255.0) * 2.0 - 1.0;
        let ny = (((pk >> 8) & 0xFF) as f32 / 255.0) * 2.0 - 1.0;
        let nz = (((pk >> 16) & 0xFF) as f32 / 255.0) * 2.0 - 1.0;
        glam::Vec3::new(nx, ny, nz).normalize_or_zero()
    };

    let mut depth_pairs: Vec<(f32, f32)> = Vec::new();
    let mut norm_pairs: Vec<(f32, f32)> = Vec::new();
    let mut align_sum = 0.0f64;
    let mut align_cnt = 0usize;
    let mut bank_wet = 0usize;
    let mut false_white = 0usize;
    let mut pure_white_wet = 0usize;
    let mut bank_rim_tot = 0usize;
    let mut bank_grey_rim = 0usize;
    let mut shallow_lums: Vec<f32> = Vec::new();
    let mut mid_lums: Vec<f32> = Vec::new();
    let mut doming_sum = 0.0f64;
    let mut doming_cnt = 0usize;
    let mut wet_set: HashSet<(i32, i32)> = HashSet::new();
    let mut wet_dabs = 0usize;
    let mut dry_dabs = 0usize;

    for (&(cx, cz), &idx) in &map {
        let p = &pts[idx];
        let bed = p.f0[0];
        let water = p.f0[1];
        let bank_d = p.f0[2];
        let lum = unpack_lum(p.pk[2]);
        let sat = unpack_sat(p.pk[2]);
        let is_wet = water > NO_WATER * 0.5 && water - bed > 0.15;

        if bank_d > -3.0 && bank_d < 3.0 {
            bank_rim_tot += 1;
            if sat < 0.14 && (0.22..=0.72).contains(&lum) {
                bank_grey_rim += 1;
            }
        }

        if is_wet {
            wet_dabs += 1;
            wet_set.insert((cx, cz));
            let depth = water - bed;
            if lum > 0.82 && sat < 0.25 {
                pure_white_wet += 1;
            }
            if depth < 2.2 {
                shallow_lums.push(lum);
            } else {
                mid_lums.push(lum);
            }
            // Cross-sectional 3D water doming: compare a mid-channel dab against a wet dab
            // perpendicular to the flow vector (never conflating longitudinal downstream drop!).
            let fx_d = p.f1[0];
            let fz_d = p.f1[1];
            let f_len_d = (fx_d * fx_d + fz_d * fz_d).sqrt();
            if bank_d < -4.0 && f_len_d > 0.08 && spacing > 0.1 {
                let px = -fz_d / f_len_d;
                let pz = fx_d / f_len_d;
                for side in [-1.0f32, 1.0f32] {
                    for step_m in [4.0f32, 8.0, 12.0] {
                        let ox = (cx as f32 + side * px * step_m / spacing).round() as i32;
                        let oz = (cz as f32 + side * pz * step_m / spacing).round() as i32;
                        if let Some(&q_idx) = map.get(&(ox, oz)) {
                            let q = &pts[q_idx];
                            if q.f0[1] > NO_WATER * 0.5
                                && q.f0[1] - q.f0[0] > 0.15
                                && q.f0[2] > bank_d + 1.5
                            {
                                doming_sum += (water - q.f0[1]) as f64;
                                doming_cnt += 1;
                                break;
                            }
                        }
                    }
                }
            }

            if p.f1[3] < 0.2 && depth_pairs.len() < 4000 {
                depth_pairs.push((depth, lum));
            }
            let fx = p.f1[0];
            let fz = p.f1[1];
            let f_spd = (fx * fx + fz * fz).sqrt();
            // False white collar on gentle, slow inland river banks.
            if bank_d > -4.0 && bank_d < 0.5 && f_spd < 0.45 && p.f1[3] < 0.25 {
                bank_wet += 1;
                if lum > 0.72 {
                    false_white += 1;
                }
            }
            // Flow-streak alignment using local luminance gradient perpendicular to flow.
            if f_spd > 0.15 {
                if let (Some(&iw), Some(&ie), Some(&in_), Some(&is_)) = (
                    map.get(&(cx - 1, cz)),
                    map.get(&(cx + 1, cz)),
                    map.get(&(cx, cz - 1)),
                    map.get(&(cx, cz + 1)),
                ) {
                    let gx = unpack_lum(pts[ie].pk[2]) - unpack_lum(pts[iw].pk[2]);
                    let gz = unpack_lum(pts[is_].pk[2]) - unpack_lum(pts[in_].pk[2]);
                    let g_len = (gx * gx + gz * gz).sqrt();
                    if g_len > 0.03 {
                        let tx = -gz / g_len;
                        let tz = gx / g_len;
                        let cos_a = ((tx * fx + tz * fz) / f_spd).abs();
                        align_sum += cos_a as f64;
                        align_cnt += 1;
                    }
                }
            }
        } else {
            dry_dabs += 1;
            if norm_pairs.len() < 4000 {
                let nvec = unpack_normal(p.pk[1]);
                norm_pairs.push((nvec.dot(sun), lum));
            }
        }
    }

    let variance = |v: &[f32]| -> f32 {
        if v.len() < 4 {
            return 0.0;
        }
        let m = v.iter().map(|&x| x as f64).sum::<f64>() / v.len() as f64;
        (v.iter().map(|&x| (x as f64 - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt() as f32
    };
    let s_std = variance(&shallow_lums);
    let m_std = variance(&mid_lums);
    let shallow_patchiness_ratio = if m_std > 1e-4 { s_std / m_std } else { 0.0 };
    let water_center_doming_m = if doming_cnt > 8 {
        (doming_sum / doming_cnt as f64) as f32
    } else {
        0.0
    };

    // Count connected components of wet dabs (flags rivers breaking apart at close range).
    let mut visited: HashSet<(i32, i32)> = HashSet::with_capacity(wet_set.len());
    let mut river_components = 0usize;
    let mut q = VecDeque::new();
    for &start in &wet_set {
        if !visited.insert(start) {
            continue;
        }
        let mut sz = 0usize;
        q.push_back(start);
        while let Some((x, z)) = q.pop_front() {
            sz += 1;
            for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let nb = (x + dx, z + dz);
                if wet_set.contains(&nb) && visited.insert(nb) {
                    q.push_back(nb);
                }
            }
        }
        if sz >= 4 {
            river_components += 1;
        }
    }

    PhysicsAlignmentReport {
        zoom: zoom.to_string(),
        wet_dabs,
        dry_dabs,
        water_depth_lum_rho: spearman_rho(&depth_pairs),
        river_flow_alignment: if align_cnt > 0 {
            (align_sum / align_cnt as f64) as f32
        } else {
            0.0
        },
        pure_white_water_pct: if wet_dabs > 0 {
            pure_white_wet as f32 * 100.0 / wet_dabs as f32
        } else {
            0.0
        },
        shallow_patchiness_ratio,
        water_center_doming_m,
        bank_grey_rim_pct: if bank_rim_tot > 0 {
            bank_grey_rim as f32 * 100.0 / bank_rim_tot as f32
        } else {
            0.0
        },
        river_components,
        false_white_collar_pct: if bank_wet > 0 {
            false_white as f32 * 100.0 / bank_wet as f32
        } else {
            0.0
        },
        normal_light_rho: spearman_rho(&norm_pairs),
    }
}

/// Water that nothing holds: a wet dab beside a dry one whose ground lies more than 0.3 m
/// under the water's surface. Water would run there, so it is a wall of water standing in the
/// air or ground left dry below the waterline. Returns (such edges, all wet-dry edges).
fn unheld_water(pts: &[LatPointCpu]) -> (usize, usize) {
    let map: HashMap<(i32, i32, i32), &LatPointCpu> = pts
        .iter()
        .filter(|p| p.key[3] == 1 && p.pk[2] != 0)
        .map(|p| ((p.key[0], p.key[1], p.key[2]), p))
        .collect();
    let wet = |p: &LatPointCpu| p.f0[1] > NO_WATER * 0.5 && p.f0[1] > p.f0[0];
    let (mut unheld, mut edges) = (0, 0);
    for (&(x, z, sp), p) in &map {
        if !wet(p) {
            continue;
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let Some(q) = map.get(&(x + dx, z + dz, sp)) else {
                continue;
            };
            if !wet(q) {
                edges += 1;
                unheld += usize::from(p.f0[1] - q.f0[0] > 0.3);
            }
        }
    }
    (unheld, edges)
}

fn spearman_rho(pairs: &[(f32, f32)]) -> f32 {
    let n = pairs.len();
    if n < 8 {
        return 0.0;
    }
    let ranks = |vals: Vec<f32>| -> Vec<f32> {
        let mut idx: Vec<usize> = (0..n).collect();
        idx.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]));
        let mut r = vec![0.0f32; n];
        for (rank, &i) in idx.iter().enumerate() {
            r[i] = rank as f32;
        }
        r
    };
    let rx = ranks(pairs.iter().map(|p| p.0).collect());
    let ry = ranks(pairs.iter().map(|p| p.1).collect());
    let mean = (n as f64 - 1.0) * 0.5;
    let mut num = 0.0f64;
    let mut dx2 = 0.0f64;
    let mut dy2 = 0.0f64;
    for i in 0..n {
        let a = rx[i] as f64 - mean;
        let b = ry[i] as f64 - mean;
        num += a * b;
        dx2 += a * a;
        dy2 += b * b;
    }
    let denom = (dx2 * dy2).sqrt();
    if denom < 1e-6 {
        0.0
    } else {
        (num / denom) as f32
    }
}

fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    let file = File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkerboard_detects_alternating_pattern() {
        let (w, h) = (16u32, 16u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let v = if (x + y) % 2 == 0 { 40u8 } else { 210u8 };
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = v;
                rgba[i + 1] = v;
                rgba[i + 2] = v;
                rgba[i + 3] = 255;
            }
        }
        let m = analyze_frame(&rgba, w, h);
        assert!(m.checkerboard_pct > 95.0, "got {}", m.checkerboard_pct);
        assert!(m.orphan_dab_pct > 95.0, "got {}", m.orphan_dab_pct);
    }

    #[test]
    fn spearman_detects_negative_monotonicity() {
        let pairs: Vec<(f32, f32)> = (0..20)
            .map(|i| (i as f32, 100.0 - i as f32 * 3.0))
            .collect();
        let rho = spearman_rho(&pairs);
        assert!(rho < -0.99, "got {rho}");
    }

    #[test]
    fn sky_hole_detector_flags_sky_gradient() {
        let (w, h) = (8u32, 8u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for px in rgba.chunks_exact_mut(4) {
            px[0] = (0.55 * 255.0) as u8;
            px[1] = (0.68 * 255.0) as u8;
            px[2] = (0.84 * 255.0) as u8;
            px[3] = 255;
        }
        let m = analyze_frame(&rgba, w, h);
        assert!(m.sky_hole_pct > 90.0, "got {}", m.sky_hole_pct);
    }
}
