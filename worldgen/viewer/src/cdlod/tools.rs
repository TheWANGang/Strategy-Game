//! Headless tools that drive the renderer: snapshots, animations, sweeps and the coast
//! evaluation, plus the focus-site pickers they share with the app.

use glam::DVec3;

use super::*;
#[cfg(not(target_arch = "wasm32"))]
use crate::world;

pub(super) fn cell_tan_slope(t: &crate::world::Terrain, x: usize, y: usize, cell_m: f32) -> f32 {
    let e = t.elevation_m[y * t.width + x];
    let ew = t
        .index(x as i64 - 1, y as i64)
        .map(|k| t.elevation_m[k])
        .unwrap_or(e);
    let ee = t
        .index(x as i64 + 1, y as i64)
        .map(|k| t.elevation_m[k])
        .unwrap_or(e);
    let en = t
        .index(x as i64, y as i64 - 1)
        .map(|k| t.elevation_m[k])
        .unwrap_or(e);
    let es = t
        .index(x as i64, y as i64 + 1)
        .map(|k| t.elevation_m[k])
        .unwrap_or(e);
    let dx = (ee - ew) / (2.0 * cell_m);
    let dy = (es - en) / (2.0 * cell_m);
    (dx * dx + dy * dy).sqrt()
}

pub fn pick_focus_site(world: &World, scale: &ScaleConfig, focus_tag: &str) -> DVec3 {
    let t = &world.terrain;
    let w = t.width;
    let h = t.height;
    let cell_m = scale.cell_m as f32;
    let (ww_m, wh_m) = scale.world_size_m(w, h);

    // A place by its world metres (`at:8638,13176`), the same whatever is drawn there.
    let place = focus_tag.strip_prefix("at:").and_then(|p| p.split_once(','));
    if let Some((x, z)) = place.and_then(|(x, z)| Some((x.parse::<f64>().ok()?, z.parse::<f64>().ok()?))) {
        let cell = |v: f64, n: usize| ((v / scale.cell_m) as usize).min(n - 1);
        return DVec3::new(x, t.surface_m(cell(z, h) * w + cell(x, w)) as f64, z);
    }
    if focus_tag == "wood" || focus_tag == "spruce" {
        // Open woodland nearest the start, broadleaf (oak, beech, lime) or spruce and fir:
        // single trees with ground between them, for judging trees close up.
        let kinds = if focus_tag == "wood" { 7..=9 } else { 1..=2 };
        let (sx, sy) = world.manifest.starts.first().map_or((w / 2, h / 2), |s| (s.x as usize, s.y as usize));
        let top = t.canopy.iter().copied().max().unwrap_or(1).max(1) as f32;
        let mut best: Option<(i64, usize, usize)> = None;
        for y in 6..h.saturating_sub(6) {
            for x in 6..w.saturating_sub(6) {
                let i = y * w + x;
                let c = t.canopy[i] as f32 / top;
                if !kinds.contains(&t.species_a[i]) || c < 0.35 || (focus_tag == "wood" && c > 0.7) {
                    continue;
                }
                let d = (x as i64 - sx as i64).pow(2) + (y as i64 - sy as i64).pow(2);
                // Spruce also stands on crags and round the settlement's clearing: judge it on
                // gentle ground away from both.
                let steep = |k: usize| cell_tan_slope(t, x + k % 3 - 1, y + k / 3 - 1, scale.cell_m as f32) > 0.3;
                if focus_tag == "spruce" && (d < 64 || (0..9).any(steep)) {
                    continue;
                }
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, x, y));
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new((x as f64 + 0.5) * scale.cell_m, t.surface_m(y * w + x) as f64, (y as f64 + 0.5) * scale.cell_m);
        }
    } else if focus_tag == "ford" {
        let mut best: Option<(f32, usize, usize)> = None;
        for y in 6..h.saturating_sub(6) {
            for x in 6..w.saturating_sub(6) {
                let i = y * w + x;
                if (t.flags[i] & flags::IS_RIVER) == 0 || (t.flags[i] & flags::IS_COAST) != 0 {
                    continue;
                }
                let e = t.elevation_m[i];
                let accum = t.flow_accum[i];
                let sl = cell_tan_slope(t, x, y, cell_m);
                if e > 30.0 && e < 450.0 && accum >= 14 && accum <= 320 && sl < 0.09 {
                    let score = t.moisture[i] * 2.2 + (accum as f32).ln() * 0.25 - sl * 8.0;
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, x, y));
                    }
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new(
                (x as f64 + 0.5) * scale.cell_m,
                t.surface_m(y * w + x) as f64,
                (y as f64 + 0.5) * scale.cell_m,
            );
        }
    } else if focus_tag == "outlet" {
        // The lake outlet whose river falls furthest over its first two cells. (Lakes are land
        // cells holding water.)
        use super::river_sdf::{D8_DX, D8_DY};
        let downstream = |i: usize| {
            let d = t.flow_dir[i] as usize;
            (d < 8).then(|| t.index((i % w) as i64 + D8_DX[d], (i / w) as i64 + D8_DY[d])).flatten()
        };
        let lake = |i: usize| t.is_land(i) && t.bathymetry_m[i] > 0.0;
        let best = (0..w * h)
            .filter(|&i| lake(i))
            .filter_map(|i| {
                let out = downstream(i).filter(|&o| !lake(o) && (t.flags[o] & flags::IS_RIVER) != 0)?;
                let below = downstream(out)?;
                Some((t.water_level_m[i] - t.elevation_m[below], out))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, i)) = best {
            return DVec3::new(((i % w) as f64 + 0.5) * scale.cell_m, 0.0, ((i / w) as f64 + 0.5) * scale.cell_m);
        }
    } else if focus_tag == "rapid" {
        // The steepest river reach on low ground (the close camera looks at y = 0).
        let mut best: Option<(f32, usize, usize)> = None;
        for y in 6..h.saturating_sub(6) {
            for x in 6..w.saturating_sub(6) {
                let i = y * w + x;
                if (t.flags[i] & flags::IS_RIVER) == 0 || (t.flags[i] & flags::IS_COAST) != 0 {
                    continue;
                }
                let e = t.elevation_m[i];
                let sl = cell_tan_slope(t, x, y, cell_m);
                if e > 20.0 && e < 300.0 && t.flow_accum[i] >= 10 {
                    if best.is_none_or(|b| sl > b.0) {
                        best = Some((sl, x, y));
                    }
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new((x as f64 + 0.5) * scale.cell_m, 0.0, (y as f64 + 0.5) * scale.cell_m);
        }
    } else if focus_tag == "plateau" {
        let mut best: Option<(f32, usize, usize)> = None;
        for y in 8..h.saturating_sub(8) {
            for x in 8..w.saturating_sub(8) {
                let i = y * w + x;
                if !t.is_land(i) {
                    continue;
                }
                let e = t.elevation_m[i];
                let sl = cell_tan_slope(t, x, y, cell_m);
                if e > 300.0
                    && e < 1100.0
                    && sl < 0.11
                    && t.moisture[i] > 0.26
                    && t.moisture[i] < 0.72
                {
                    let score = (1.0 - sl * 6.0) + (t.flow_accum[i].min(50) as f32) * 0.04;
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, x, y));
                    }
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new(
                (x as f64 + 0.5) * scale.cell_m,
                t.surface_m(y * w + x) as f64,
                (y as f64 + 0.5) * scale.cell_m,
            );
        }
    } else if focus_tag == "peak" {
        let mut best: Option<(f32, usize, usize)> = None;
        for y in 12..h.saturating_sub(12) {
            for x in 12..w.saturating_sub(12) {
                let i = y * w + x;
                if !t.is_land(i) {
                    continue;
                }
                let e = t.elevation_m[i];
                let sl = cell_tan_slope(t, x, y, cell_m);
                // Prefer tall, dramatic rocky peaks with steep flanking slopes (not flat plateaus).
                let score = e + sl * 900.0;
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, x, y));
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new(
                (x as f64 + 0.5) * scale.cell_m,
                t.surface_m(y * w + x) as f64,
                (y as f64 + 0.5) * scale.cell_m,
            );
        }
    } else if focus_tag == "source" {
        let mut best: Option<(f32, usize, usize)> = None;
        for y in 12..h.saturating_sub(12) {
            for x in 12..w.saturating_sub(12) {
                let i = y * w + x;
                if !t.is_land(i) || (t.flags[i] & flags::IS_COAST) != 0 {
                    continue;
                }
                let accum = t.flow_accum[i];
                let e = t.elevation_m[i];
                let sl = cell_tan_slope(t, x, y, cell_m);
                if (6..=18).contains(&accum) && e > 420.0 && sl > 0.08 {
                    let score = e * 0.4 + sl * 1200.0 - (accum as f32 - 10.0).abs() * 15.0;
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, x, y));
                    }
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new(
                (x as f64 + 0.5) * scale.cell_m,
                t.surface_m(y * w + x) as f64,
                (y as f64 + 0.5) * scale.cell_m,
            );
        }
    } else if focus_tag == "stony" || focus_tag == "waterfall" {
        let (segs, _, _) = extract_river_network(world, scale, MAX_RIVER_SEGMENTS);
        let margin = 1200.0_f32;
        let mut best: Option<(f32, [f32; 3])> = None;
        for seg in &segs {
            let mx = 0.5 * (seg.p0[0] + seg.p1[0]);
            let mz = 0.5 * (seg.p0[1] + seg.p1[1]);
            if mx < margin || mz < margin || mx > ww_m as f32 - margin || mz > wh_m as f32 - margin {
                continue;
            }
            let hw = 0.5 * (seg.half_width_m[0] + seg.half_width_m[1]);
            let my = 0.5 * (seg.water_y_m[0] + seg.water_y_m[1]);
            let dx = seg.p1[0] - seg.p0[0];
            let dz = seg.p1[1] - seg.p0[1];
            let len = (dx * dx + dz * dz).sqrt().max(1.0);
            let seg_slope = ((seg.water_y_m[0] - seg.water_y_m[1]) / len).max(0.0);
            let hard = seg.meta[0];
            if my < 35.0 || hard < 0.55 {
                continue;
            }
            let cx = ((mx as f64 / scale.cell_m) as usize).min(w.saturating_sub(1));
            let cz = ((mz as f64 / scale.cell_m) as usize).min(h.saturating_sub(1));
            let terr_sl = cell_tan_slope(t, cx, cz, cell_m);
            let score = if focus_tag == "waterfall" {
                if hw < 1.3 || seg_slope < 0.16 || terr_sl > 0.95 {
                    continue;
                }
                seg_slope * 120.0 + hw * 7.0 + hard * 20.0
            } else {
                // Stony upland river rapids: substantial rocky channel with brisk riffles & boulders.
                if hw < 2.0 || !(0.045..=0.17).contains(&seg_slope) || terr_sl > 0.55 {
                    continue;
                }
                hw * 9.0 + seg_slope * 140.0 + hard * 25.0 + seg.curv[0].abs() * 12.0
            };
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, [mx, my, mz]));
            }
        }
        if let Some((_, [mx, my, mz])) = best {
            return DVec3::new(mx as f64, my as f64, mz as f64);
        }
    } else if focus_tag == "mouth" {
        let mut best: Option<(f32, usize, usize)> = None;
        for y in 8..h.saturating_sub(8) {
            for x in 8..w.saturating_sub(8) {
                let i = y * w + x;
                if (t.flags[i] & flags::IS_RIVER) == 0 {
                    continue;
                }
                let e = t.elevation_m[i];
                let accum = t.flow_accum[i] as f32;
                let near_sea = (t.flags[i] & flags::IS_COAST) != 0 || e < 18.0;
                if near_sea && accum > 120.0 {
                    let score = accum - e * 4.0;
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, x, y));
                    }
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new(
                (x as f64 + 0.5) * scale.cell_m,
                t.surface_m(y * w + x) as f64,
                (y as f64 + 0.5) * scale.cell_m,
            );
        }
    }

    if let Some(s) = world.manifest.starts.first() {
        let rivers = extract_river_network(world, scale, MAX_RIVER_SEGMENTS).0;
        snap_dry_hearth_site(world, scale, &rivers, s.x as i64, s.y as i64)
    } else {
        DVec3::new(ww_m * 0.5, 0.0, wh_m * 0.5)
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// Headless snapshot CLI:
/// `worldgen-viewer --cdlod out.ppm [preset] [seed] [w] [h] [half_width_m] [yaw] [start|wood|ford|plateau|peak|source|mouth]`
pub fn run_snapshot(args: &[String]) -> Result<(), String> {
    let out = args.first().cloned().unwrap_or_else(|| "cdlod.ppm".into());
    let preset = args.get(1).cloned().unwrap_or_else(|| "continents".into());
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(42);
    let w: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1280);
    let h: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(720);
    let half_w: f32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(4500.0);
    let yaw: f32 = args.get(6).and_then(|s| s.parse().ok()).unwrap_or(45.0);
    let focus_tag = args.get(7).map(String::as_str).unwrap_or("start");

    let t0 = std::time::Instant::now();
    let world = world::generate(&preset, seed, 6, 1, &world::Shape::default())
        .map_err(|e| e.to_string())?;
    let scale = ScaleConfig::default();
    let (ww_m, wh_m) = scale.world_size_m(world.terrain.width, world.terrain.height);
    println!(
        "world {} ms ({:.1}x{:.1} km)",
        t0.elapsed().as_millis(),
        ww_m / 1000.0,
        wh_m / 1000.0
    );

    let mut target = pick_focus_site(&world, &scale, focus_tag);
    // As the client's camera settles: on the ground under the view.
    target.y = crate::view::ground_goal(target, half_w, |x, z| {
        crate::view::ground_m(&world, scale.cell_m, x, z) * scale.relief_scale as f64
    });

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
    let want_times = std::env::var_os("CDLOD_GPU_TIMES").is_some();
    let ts = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("cdlod snapshot"),
        required_features: if want_times { ts } else { wgpu::Features::empty() },
        required_limits: big_buffers(&adapter),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;
    println!("adapter: {}", adapter.get_info().name);

    let t1 = std::time::Instant::now();
    let mut renderer = CdlodRenderer::new(&device, scale);
    if want_times && !renderer.enable_gpu_times(&device, &queue) {
        println!("gpu times: adapter has no timestamp queries");
    }
    renderer.load_world(&device, &queue, &world);
    renderer.set_recipe(recipe(&preset, seed));
    if std::env::var_os("CDLOD_REGIONS").is_some() {
        let (game, sel) = crate::regions::dummy_game(&world);
        renderer.set_borders(&queue, Some(&game), sel, None, std::env::var_os("SHOW_PARCELS").is_some());
    }
    if let Some(p) = renderer.railway_site(focus_tag).or_else(|| renderer.canal_site(focus_tag)) {
        target = p;
    }
    let pitch = 36.0_f32;
    let rgba = renderer.render_snapshot(&device, &queue, target, half_w, yaw, pitch, w, h)?;
    // Everything needed to draw this frame again (`--view-replay`), before the timing frames.
    let out_name = std::path::Path::new(&out)
        .file_name()
        .map_or_else(|| out.clone(), |f| f.to_string_lossy().into_owned());
    let game = std::env::var_os("CDLOD_REGIONS").map(|_| crate::regions::dummy_game(&world).0);
    let dump = renderer
        .view_dump("cdlod", game.as_ref(), None, Some((&rgba, [w, h], Some(out_name))))
        .ok_or("no frame to dump")?;
    let dump_path = format!("{out}.view.json");
    view_dump::write_dump(std::path::Path::new(&dump_path), &dump)?;
    println!("wrote {dump_path}");
    println!(
        "cdlod ({focus_tag}) render {} ms (rivers: {})",
        t1.elapsed().as_millis(),
        renderer.river_count
    );
    // Steady-state frame time: the median of 8 frames panned 3 m apart, so the views that
    // depend on the camera (tree parts, shadows) redraw as they do while panning.
    {
        let mut ms = Vec::new();
        let mut gpu: Vec<Vec<(&str, f64)>> = Vec::new();
        for k in 1..=8 {
            let t = DVec3::new(target.x + 3.0 * k as f64, target.y, target.z);
            let tf = std::time::Instant::now();
            renderer.render_snapshot(&device, &queue, t, half_w, yaw, pitch, w, h)?;
            ms.push(tf.elapsed().as_secs_f64() * 1000.0);
            if let Some(g) = renderer.gpu_times(&device) {
                gpu.push(g);
            }
        }
        ms.sort_by(f64::total_cmp);
        println!("frame {:.0} ms (median of 8 panned frames)", ms[4]);
        if !gpu.is_empty() {
            // Median per pass over the panned frames.
            let mut line = String::from("gpu ms:");
            let mut total = 0.0;
            for (i, (name, _)) in gpu[0].iter().enumerate() {
                let mut v: Vec<f64> = gpu.iter().map(|g| g[i].1).collect();
                v.sort_by(f64::total_cmp);
                total += v[v.len() / 2];
                line += &format!(" {name} {:.2}", v[v.len() / 2]);
            }
            println!("{line} | sum {total:.2}");
        }
    }

    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in rgba.chunks_exact(4) {
        ppm.extend_from_slice(&px[..3]);
    }
    std::fs::write(&out, ppm).map_err(|e| e.to_string())?;
    println!("wrote {out} ({w}x{h})");
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
/// Headless animated sequence renderer on the hardware GPU (Vulkan HighPerformance):
/// `worldgen-viewer --cdlod-anim out_dir [preset] [seed] [w] [h] [half_width_m] [yaw] [start|ford|plateau|peak|at:x,z|rail..|canal..] [frames] [fps] [from_s] [pitch]`
pub fn run_anim(args: &[String]) -> Result<(), String> {
    let out_dir = args.first().cloned().unwrap_or_else(|| "anim_frames".into());
    let preset = args.get(1).cloned().unwrap_or_else(|| "continents".into());
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(42);
    let w: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(960);
    let h: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(540);
    let half_w: f32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(450.0);
    let yaw: f32 = args.get(6).and_then(|s| s.parse().ok()).unwrap_or(45.0);
    let focus_tag = args.get(7).map(String::as_str).unwrap_or("ford");
    let frames: u32 = args.get(8).and_then(|s| s.parse().ok()).unwrap_or(36);
    let fps: f32 = args.get(9).and_then(|s| s.parse().ok()).unwrap_or(15.0);

    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let world = world::generate(&preset, seed, 6, 1, &world::Shape::default())
        .map_err(|e| e.to_string())?;
    let scale = ScaleConfig::default();
    let mut target = pick_focus_site(&world, &scale, focus_tag);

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
    println!("adapter: {} ({:?}, {:?})", info.name, info.backend, info.device_type);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("cdlod anim"),
        required_limits: big_buffers(&adapter),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;

    let mut renderer = CdlodRenderer::new(&device, scale);
    renderer.load_world(&device, &queue, &world);
    renderer.set_recipe(recipe(&preset, seed));
    let from_s: f32 = args.get(10).and_then(|s| s.parse().ok()).unwrap_or(0.0);
    // The train where it will be half way through.
    renderer.time_override_s = Some(from_s + frames as f32 * 0.5 / fps.max(1.0));
    if let Some(p) = renderer.railway_site(focus_tag).or_else(|| renderer.canal_site(focus_tag)) {
        target = p;
    }
    println!("focus at:{:.0},{:.0} y {:.1}", target.x, target.z, target.y);
    let pitch: f32 = args.get(11).and_then(|s| s.parse().ok()).unwrap_or(36.0);
    let t0 = std::time::Instant::now();
    for f in 0..frames {
        renderer.time_override_s = Some(from_s + f as f32 / fps.max(1.0));
        let rgba = renderer.render_snapshot(&device, &queue, target, half_w, yaw, pitch, w, h)?;
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in rgba.chunks_exact(4) {
            ppm.extend_from_slice(&px[..3]);
        }
        let path = format!("{out_dir}/f_{f:04}.ppm");
        std::fs::write(&path, ppm).map_err(|e| e.to_string())?;
    }
    println!(
        "rendered {frames} frames ({w}x{h} @ {fps} fps) in {} ms to {out_dir}",
        t0.elapsed().as_millis()
    );
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
/// A canal being drawn, as a player would see it: the pointer goes from pin to pin and the
/// canal is dug behind it, then it runs for a while.
/// `worldgen-viewer --draw-anim out_dir preset seed w h half_width_m yaw pitch narrow|broad|ship "x,z x,z ..." frames_per_pin fps after [focus x,z] [from_s]`
/// `WATERS=1` marks where boats can go, a colour for each body of water.
pub fn run_draw_anim(args: &[String]) -> Result<(), String> {
    use super::canal::Class;
    let word = |k: usize| args.get(k).map(String::as_str).ok_or(format!("argument {k} is missing"));
    let num = |k: usize| word(k)?.parse::<f32>().map_err(|e| format!("argument {k}: {e}"));
    let place = |s: &str| {
        let (x, z) = s.split_once(',')?;
        Some(glam::DVec2::new(x.parse().ok()?, z.parse().ok()?))
    };
    let (out_dir, preset) = (word(0)?, word(1)?);
    let seed: u64 = word(2)?.parse().map_err(|_| "no seed")?;
    let (w, h, half_w, yaw, pitch) = (num(3)? as u32, num(4)? as u32, num(5)?, num(6)?, num(7)?);
    let class = match word(8)? {
        "ship" => Class::Ship,
        "broad" => Class::Broad,
        _ => Class::Narrow,
    };
    let pins: Vec<glam::DVec2> = word(9)?.split_whitespace().filter_map(place).collect();
    let from_s = args.get(14).and_then(|s| s.parse().ok()).unwrap_or(0.0_f32);
    let (each, fps, after) = (num(10)? as usize, num(11)?.max(1.0), num(12)? as usize);
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let world = world::generate(preset, seed, 6, 1, &world::Shape::default()).map_err(|e| e.to_string())?;
    let scale = ScaleConfig::default();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(|e| format!("no adapter: {e}"))?;
    println!("adapter: {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("cdlod draw"),
        required_limits: big_buffers(&adapter),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;
    let mut renderer = CdlodRenderer::new(&device, scale.clone());
    renderer.load_world(&device, &queue, &world);

    let middle = args.get(13).and_then(|s| place(s)).unwrap_or_else(|| pins.iter().sum::<glam::DVec2>() / pins.len().max(1) as f64);
    let ground = |x: f64, z: f64| crate::view::ground_m(&world, scale.cell_m, x, z);
    let target = DVec3::new(middle.x, crate::view::ground_goal(DVec3::new(middle.x, 0.0, middle.y), half_w, ground), middle.y);
    // Where a place on the ground shows in the picture.
    let origin = super::config::FloatingOrigin::snapped(target, 16.0);
    let (vp, ..) = origin.ortho_view_proj(target, yaw, pitch, half_w, w as f32 / h as f32);
    let shows = |p: glam::DVec2| {
        let c = vp * origin.to_local(DVec3::new(p.x, ground(p.x, p.y), p.y)).extend(1.0);
        ((c.x + 1.0) * 0.5 * w as f32, (1.0 - c.y) * 0.5 * h as f32)
    };

    let mut build = crate::draw::Build::new(class);
    let first = pins.first().copied().ok_or("no pins")?;
    build.hand.put(first);
    let steps = each * (pins.len() - 1);
    // The whole route is looked at for a moment before the word is given.
    let done = steps + (1.2 * fps) as usize;
    let mut time_s = from_s;
    let mut finished = false;
    for f in 0..=done + after {
        // Then it runs for a while, faster than life.
        time_s += if finished { 0.4 } else { 1.0 / fps };
        renderer.time_override_s = Some(time_s);
        // The hand comes to rest for a moment at each pin.
        let (leg, t) = (f / each.max(1), (f % each.max(1)) as f64 / each.max(1) as f64);
        let t = ((t - 0.12) / 0.8).clamp(0.0, 1.0);
        let at = if f < steps { pins[leg].lerp(pins[leg + 1], t * t * (3.0 - 2.0 * t)) } else { pins[pins.len() - 1] };
        if f > 0 && f <= steps && f % each == 0 {
            build.hand.put(at);
        }
        build.hand.point((f < steps).then_some(at));
        let t0 = std::time::Instant::now();
        let mut on = crate::draw::Ground {
            cdlod: &mut renderer,
            device: &device,
            queue: &queue,
            world: &world,
        };
        if f == done {
            build.dig();
        }
        if !finished {
            build.step(&mut on, &[], f64::from(1.0 / fps));
            finished = build.done().is_some();
        }
        if let Some(e) = build.stop() {
            println!("frame {f}: {} at {:.0},{:.0}", e.why.say(), e.at.x, e.at.y);
        }
        if f == done {
            println!("{}", build.draft().map_or("nothing laid".into(), super::canal::Draft::say));
        }
        log::info!("frame {f}: drawn in {} ms", t0.elapsed().as_millis());
        let rgba = renderer.render_snapshot(&device, &queue, target, half_w, yaw, pitch, w, h)?;
        let mut rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        if std::env::var_os("WATERS").is_some() {
            let far = f64::from(half_w) * 2.0;
            renderer.waters().marks(middle, far).for_each(|(p, c)| {
                let (x, y) = shows(p);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (x, y) = (x as i32 + dx, y as i32 + dy);
                    if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 {
                        let k = (y as usize * w as usize + x as usize) * 3;
                        rgb[k..k + 3].copy_from_slice(&c);
                    }
                }
            });
        }
        let mut mark = |p: glam::DVec2, r: f32, fill: [u8; 3]| {
            let rim = if r < 3.5 { 0.0 } else { 2.0 };
            let (cx, cy) = shows(p);
            for y in (cy - r - 2.0).max(0.0) as u32..((cy + r + 3.0).max(0.0) as u32).min(h) {
                for x in (cx - r - 2.0).max(0.0) as u32..((cx + r + 3.0).max(0.0) as u32).min(w) {
                    let d = (x as f32 - cx).hypot(y as f32 - cy);
                    if d < r + rim {
                        let k = ((y * w + x) * 3) as usize;
                        rgb[k..k + 3].copy_from_slice(if d < r { &fill } else { &[30, 26, 34] });
                    }
                }
            }
        };
        for m in build.marks() {
            let r = if m.meets == Some(super::canal::Meets::Lock) { 3.2 } else { 1.6 };
            let n = ((m.line[0].distance(m.line[1]) * f64::from(w) / f64::from(half_w) / 2.0).ceil() as usize).clamp(1, 200);
            (0..=n).for_each(|k| mark(m.line[0].lerp(m.line[1], k as f64 / n as f64), r, crate::draw::Mark::colour(m.meets)));
        }
        if f < done {
            build.hand.pins().iter().for_each(|p| mark(*p, 4.0, [246, 238, 214]));
            if let Some(stop) = build.stop() {
                mark(stop.at, 6.0, crate::draw::Mark::colour(None));
            }
            if f < steps {
                mark(at, 5.0, [240, 150, 60]);
            }
        }
        // From the side, along the foot of the picture.
        let tall = h / 5;
        for (x, c) in build.side(w as usize).iter().enumerate() {
            for y in 0..tall {
                let v = y as f32 / tall as f32;
                let between = v > c.land.min(c.water) && v < c.land.max(c.water);
                let moved = !matches!(c.meets, super::canal::Meets::Level | super::canal::Meets::Open);
                let fill = if (v - c.water).abs() < 1.6 / tall as f32 {
                    [52, 134, 190]
                } else if between && moved {
                    crate::draw::Mark::colour(Some(c.meets))
                } else if v < c.land {
                    [98, 84, 62]
                } else {
                    [30, 26, 34]
                };
                let k = (((h - 1 - y) * w) as usize + x) * 3;
                rgb[k..k + 3].copy_from_slice(&fill);
            }
        }
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        ppm.extend(rgb);
        std::fs::write(format!("{out_dir}/f_{f:04}.ppm"), ppm).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
/// Headless camera sweep for the look audit (`scripts/look_audit.py`), one world, many frames:
/// `worldgen-viewer --cdlod-sweep shots.txt out_dir [preset] [seed] [w] [h] [start|ford|plateau]`.
/// Each non-empty line of `shots.txt` is `name half_width_m yaw pitch dx dz [village density] [parcel:purpose:level ...]
/// [rail site] [seconds] [glide]`: a frame centred `dx, dz` metres from the focus site, or from a railway's site
/// (railway.rs `site`), at that second. Villages are shown as asked, or with `glide` on their way
/// there from the shot before, by the seconds between. Frames are written as `out_dir/name.ppm`, in order, so
/// a sweep exercises the same renderer state changes a player's camera does.
pub fn run_sweep(args: &[String]) -> Result<(), String> {
    let shots_path = args.first().ok_or("missing shots file")?;
    let out_dir = args.get(1).ok_or("missing out dir")?;
    let preset = args.get(2).cloned().unwrap_or_else(|| "continents".into());
    let seed: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(42);
    let w: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1280);
    let h: u32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(720);
    let focus_tag = args.get(6).map(String::as_str).unwrap_or("start");
    let shots = std::fs::read_to_string(shots_path).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;

    let world = world::generate(&preset, seed, 6, 1, &world::Shape::default())
        .map_err(|e| e.to_string())?;
    let scale = ScaleConfig::default();
    let focus = pick_focus_site(&world, &scale, focus_tag);
    println!("focus {:.0} {:.0}", focus.x, focus.z);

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
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("cdlod sweep"),
        required_limits: big_buffers(&adapter),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;
    let mut renderer = CdlodRenderer::new(&device, scale);
    renderer.load_world(&device, &queue, &world);
    renderer.set_recipe(recipe(&preset, seed));

    for line in shots
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let f: Vec<&str> = line.split_whitespace().collect();
        let num = |i: usize| f.get(i).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
        let name = f.first().ok_or("empty shot")?;
        if f.len() > 6 {
            renderer.grow_villages(num(6) as f32);
        }
        let mut site = None;
        let mut glide = false;
        for word in f.iter().skip(7) {
            if let Ok(seconds) = word.parse::<f32>() {
                renderer.time_override_s = Some(seconds);
            } else if word.starts_with("rail") || word.starts_with("canal") {
                site = Some(*word);
            } else if *word == "glide" {
                glide = true;
            } else {
                let (parcel, state) = parcel_change(word).ok_or_else(|| format!("bad parcel: {word}"))?;
                renderer.set_parcel(0, parcel, state);
            }
        }
        if !glide {
            renderer.settle_villages();
        }
        // Looked up last: a train is where the shot's second has it.
        let at = site.and_then(|tag| renderer.railway_site(tag).or_else(|| renderer.canal_site(tag))).unwrap_or(DVec3::new(focus.x, 0.0, focus.z));
        let target = at + DVec3::new(num(4), 0.0, num(5));
        println!("{name} at {:.0} {:.0}", target.x, target.z);
        let rgba = renderer.render_snapshot(
            &device,
            &queue,
            target,
            num(1) as f32,
            num(2) as f32,
            num(3) as f32,
            w,
            h,
        )?;
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in rgba.chunks_exact(4) {
            ppm.extend_from_slice(&px[..3]);
        }
        std::fs::write(format!("{out_dir}/{name}.ppm"), ppm).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
/// Coastline evaluation on fresh worlds:
/// `worldgen-viewer --coast-eval out_dir [preset] [first_seed] [seed_count] [w] [h]`
/// For each seed, picks coastal sites by kind (beach, cliff, river mouth, random shore) spread
/// over the map, and renders each at close, middle and far zoom plus a steep near-plan view.
/// Writes `<seed>-<kind><n>-<zoom>.ppm` and `sites.tsv` (seed, kind, x, z, elevation, slope).
pub fn run_coast_eval(args: &[String]) -> Result<(), String> {
    let out_dir = args.first().ok_or("missing out dir")?;
    let preset = args.get(1).cloned().unwrap_or_else(|| "continents".into());
    let first_seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1000);
    let count: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3);
    let w: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(960);
    let h: u32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(540);
    let per_kind: usize = std::env::var("COAST_PER_KIND").ok().and_then(|s| s.parse().ok()).unwrap_or(2);
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;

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
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("coast eval"),
        required_limits: big_buffers(&adapter),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;

    let mut tsv = String::from("seed\tsite\tx_m\tz_m\telev_m\tslope\n");
    let mut stats_tsv = String::new();
    // (label, half width m, pitch deg)
    let zooms: [(&str, f32, f32); 4] =
        [("close", 350.0, 36.0), ("mid", 1400.0, 36.0), ("far", 5000.0, 36.0), ("plan", 2500.0, 80.0)];
    // COAST_ZOOMS=mid,plan renders only those zooms (quicker iterations).
    let only: Option<Vec<String>> =
        std::env::var("COAST_ZOOMS").ok().map(|s| s.split(',').map(|z| z.trim().to_string()).collect());
    for seed in first_seed..first_seed + count {
        let t0 = std::time::Instant::now();
        let world = world::generate(&preset, seed, 6, 1, &world::Shape::default())
            .map_err(|e| e.to_string())?;
        let scale = ScaleConfig::default();
        // COAST_SITES=<sites.tsv> re-renders the sites of an earlier run (before/after).
        let sites = match std::env::var("COAST_SITES") {
            Ok(path) => std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())?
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
                .collect(),
            Err(_) => pick_coast_sites(&world, &scale, seed, per_kind),
        };
        if std::env::var_os("COAST_DUMP").is_some() {
            // Raw world layers per cell: hillshade (elevation) and rock id, for spotting
            // artefacts that come from generation rather than drawing.
            let t = &world.terrain;
            let (w, h) = (t.width, t.height);
            let mut shade = format!("P5\n{w} {h}\n255\n").into_bytes();
            let mut rock = format!("P6\n{w} {h}\n255\n").into_bytes();
            let pal: [[u8; 3]; 8] = [
                [200, 80, 80], [80, 200, 80], [80, 80, 200], [200, 200, 80],
                [200, 80, 200], [80, 200, 200], [240, 240, 240], [60, 60, 60],
            ];
            for y in 0..h {
                for x in 0..w {
                    let e = |dx: i64, dy: i64| t.index(x as i64 + dx, y as i64 + dy).map_or(t.elevation_m[y * w + x], |j| t.elevation_m[j]);
                    let gx = e(1, 0) - e(-1, 0);
                    let gy = e(0, 1) - e(0, -1);
                    let v = if t.elevation_m[y * w + x] < 0.0 { 40.0 } else { 150.0 + (gx * 0.7 + gy * 0.7) * 1.5 };
                    shade.push(v.clamp(0.0, 255.0) as u8);
                    rock.extend_from_slice(&pal[(t.rock[y * w + x] as usize) % 8]);
                }
            }
            std::fs::write(format!("{out_dir}/{seed}-shade.pgm"), shade).map_err(|e| e.to_string())?;
            std::fs::write(format!("{out_dir}/{seed}-rock.ppm"), rock).map_err(|e| e.to_string())?;
        }
        let stats = coast_stats(&world);
        println!("seed {seed}: {stats}");
        stats_tsv += &format!("{seed}\t{stats}\n");
        println!("seed {seed}: world {} ms, {} sites", t0.elapsed().as_millis(), sites.len());
        let mut renderer = CdlodRenderer::new(&device, scale);
        renderer.load_world(&device, &queue, &world);
        renderer.set_recipe(recipe(&preset, seed));
        for (name, x, y) in sites {
            let t = &world.terrain;
            let i = y * t.width + x;
            let target = DVec3::new((x as f64 + 0.5) * scale.cell_m, 0.0, (y as f64 + 0.5) * scale.cell_m);
            tsv += &format!(
                "{seed}\t{name}\t{:.0}\t{:.0}\t{:.1}\t{:.3}\n",
                target.x,
                target.z,
                t.elevation_m[i],
                cell_tan_slope(t, x, y, scale.cell_m as f32)
            );
            for (zl, half_w, pitch) in zooms {
                if only.as_ref().is_some_and(|o| !o.iter().any(|z| z == zl)) {
                    continue;
                }
                let rgba = renderer.render_snapshot(&device, &queue, target, half_w, 45.0, pitch, w, h)?;
                let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                for px in rgba.chunks_exact(4) {
                    ppm.extend_from_slice(&px[..3]);
                }
                std::fs::write(format!("{out_dir}/{seed}-{name}-{zl}.ppm"), ppm)
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    std::fs::write(format!("{out_dir}/sites.tsv"), tsv).map_err(|e| e.to_string())?;
    std::fs::write(format!("{out_dir}/stats.tsv"), stats_tsv).map_err(|e| e.to_string())?;
    Ok(())
}

/// Coastal sites of each kind, spread apart: `beach` (low gentle shore), `cliff` (high steep
/// shore), `mouth` (big river meeting the sea), `shore` (any shore cell). Deterministic per seed.
pub(super) fn pick_coast_sites(world: &World, scale: &ScaleConfig, seed: u64, per_kind: usize) -> Vec<(String, usize, usize)> {
    let t = &world.terrain;
    let (w, h) = (t.width, t.height);
    let cell_m = scale.cell_m as f32;
    let hash = |i: usize| {
        let mut z = (i as u64 ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z ^= z >> 31;
        (z >> 40) as f32 / (1u64 << 24) as f32
    };
    let shore = |x: usize, y: usize| {
        let i = y * w + x;
        t.is_land(i)
            && [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)].iter().any(|&(dx, dy)| {
                t.index(x as i64 + dx, y as i64 + dy)
                    .is_some_and(|j| !t.is_land(j) && t.elevation_m[j] < -0.1 && t.water_level_m[j].abs() < 0.5 && (t.flags[j] & flags::IS_RIVER) == 0)
            })
    };
    // Max elevation within r cells: how high the land rises behind the shore.
    let rise = |x: usize, y: usize, r: i64| {
        let mut m = f32::MIN;
        for dy in -r..=r {
            for dx in -r..=r {
                if let Some(j) = t.index(x as i64 + dx, y as i64 + dy) {
                    m = m.max(t.elevation_m[j]);
                }
            }
        }
        m
    };
    let mut cands: [Vec<(f32, usize, usize)>; 4] = Default::default();
    // Keep the far view (5 km half width) off the map edge.
    let m = ((5000.0 / cell_m) as usize).min(w / 4).min(h / 4);
    for y in m..h.saturating_sub(m) {
        for x in m..w.saturating_sub(m) {
            if !shore(x, y) {
                continue;
            }
            let i = y * w + x;
            let e = t.elevation_m[i];
            let r = rise(x, y, 3);
            let jitter = hash(i);
            if (t.flags[i] & flags::IS_RIVER) != 0 && t.flow_accum[i] > 60 {
                cands[2].push(((t.flow_accum[i] as f32).ln() + jitter, x, y));
            }
            if e < 6.0 && r < 20.0 {
                cands[0].push((jitter, x, y));
            }
            if r > 60.0 {
                cands[1].push((r / 100.0 + jitter, x, y));
            }
            cands[3].push((jitter, x, y));
        }
    }
    let names = ["beach", "cliff", "mouth", "shore"];
    let spacing = (6000.0 / cell_m).max(8.0);
    let mut out: Vec<(String, usize, usize)> = Vec::new();
    for (k, list) in cands.iter_mut().enumerate() {
        list.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut n = 0;
        for &(_, x, y) in list.iter() {
            if n >= per_kind {
                break;
            }
            let far = out.iter().all(|(_, ox, oy)| {
                let dx = *ox as f32 - x as f32;
                let dy = *oy as f32 - y as f32;
                dx * dx + dy * dy > spacing * spacing
            });
            if far {
                n += 1;
                out.push((format!("{}{}", names[k], n), x, y));
            }
        }
    }
    let _ = cell_m;
    out
}

/// Shore profile numbers for one world: how high the land stands at the sea and just behind
/// it, and how often the shore is steep. Sea = below 0 m (lakes are excluded).
pub(super) fn coast_stats(world: &World) -> String {
    let t = &world.terrain;
    let (w, h) = (t.width, t.height);
    let sea = |j: usize| t.elevation_m[j] < 0.0;
    let mut e0 = Vec::new();
    let mut e3 = Vec::new();
    for y in 3..h - 3 {
        for x in 3..w - 3 {
            let i = y * w + x;
            if sea(i) {
                continue;
            }
            let mut seadir = None;
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let j = ((y as i64 + dy) as usize) * w + (x as i64 + dx) as usize;
                if sea(j) {
                    seadir = Some((dx, dy));
                }
            }
            let Some((dx, dy)) = seadir else { continue };
            e0.push(t.elevation_m[i]);
            let j = ((y as i64 - 3 * dy) as usize) * w + (x as i64 - 3 * dx) as usize;
            e3.push(t.elevation_m[j]);
        }
    }
    let pct = |v: &mut Vec<f32>, p: f32| {
        v.sort_by(f32::total_cmp);
        if v.is_empty() { 0.0 } else { v[((v.len() - 1) as f32 * p) as usize] }
    };
    let n = e0.len().max(1) as f32;
    let high = e0.iter().filter(|&&e| e > 10.0).count() as f32 / n;
    let low = e0.iter().filter(|&&e| e < 3.0).count() as f32 / n;
    format!(
        "shore_cells={} shore_elev_p10/50/90={:.1}/{:.1}/{:.1} inland300m_p50/90={:.0}/{:.0} shore>10m={:.0}% shore<3m={:.0}%",
        e0.len(),
        pct(&mut e0, 0.1),
        pct(&mut e0, 0.5),
        pct(&mut e0, 0.9),
        pct(&mut e3, 0.5),
        pct(&mut e3, 0.9),
        high * 100.0,
        low * 100.0
    )
}

/// The recipe of a world the headless tools generate (`world::generate(preset, seed, 6, 1,
/// default shape)`), for view dumps.
pub(super) fn recipe(preset: &str, seed: u64) -> view_dump::WorldRecipe {
    view_dump::WorldRecipe {
        preset: preset.to_string(),
        seed,
        players: 6,
        room: 1,
        shape: crate::world::Shape::default(),
    }
}

/// The adapter's own buffer limits (as the app asks for, main.rs): the ground's lattice store
/// outgrows the defaults at 1080p and above.
pub(super) fn big_buffers(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let a = adapter.limits();
    wgpu::Limits {
        max_storage_buffer_binding_size: a.max_storage_buffer_binding_size,
        max_buffer_size: a.max_buffer_size,
        ..wgpu::Limits::default()
    }
}

/// `12:market:80`: parcel 12 of the first settlement (0 is its square, then its plots, then
/// its fields) becomes a market, 80 percent built up.
#[cfg(not(target_arch = "wasm32"))]
fn parcel_change(text: &str) -> Option<(usize, settlement::ParcelState)> {
    use settlement::Purpose;
    let mut f = text.split(':');
    let parcel = f.next()?.parse().ok()?;
    let purpose = match f.next()? {
        "residential" => Purpose::Residential,
        "market" => Purpose::Market,
        "square" => Purpose::Square,
        "farmland" => Purpose::Farmland,
        _ => return None,
    };
    let level = f.next()?.parse().ok()?;
    let condition = f.next().map_or(Some(100), |c| c.parse().ok())?;
    Some((parcel, settlement::ParcelState { purpose, level, condition }))
}
