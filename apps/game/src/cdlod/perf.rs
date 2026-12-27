//! Frame cost and exactness bench: `strategy-game --perf out.json [options]`.
//!
//! Plays short camera moves (still, pan, zoom, turn) at each zoom over a few places, at a fixed
//! clock, and writes each frame's GPU time per pass, its CPU time and a hash of its pixels.
//! Two builds, or one build with two shader folders (`VIEWER_SHADER_DIR`), draw the same
//! pictures exactly when their hashes agree: `tools/perf.py` runs and compares them.
//!
//! Options: `--sites start,wood,peak,mouth` (or `ship`, `flock0`, `pack0`, `rail-train`, `bird-kite`...,
//! with what they need switched on), `--zooms 70,300,...` (half widths, m),
//! `--moves still,pan,zoom,turn` (or another of `camera`'s, or `build`: a still view of a house going up), `--frames 12`, `--size 1920x1080`, `--seed 42`,
//! `--preset continents`, `--repeat 1`, `--no-hash`, `--dump dir` (raw RGBA frames),
//! `--fps 60` (the clock's and the moves' step), `--fresh` (forget all that is kept between
//! frames before each one: what a frame shows must not depend on the frames before it), `--spread 1,1,1` (ground.rs `GroundSpread`),
//! `--regions` (a player's region with its borders, as the app draws it).

use std::fmt::Write as _;

use glam::DVec3;

use super::*;
use crate::view::{MAX_HALF_W_M, MIN_HALF_W_M, PITCH_DEG};

/// FNV-1a over 8-byte words: fast enough to run on every frame.
fn hash(px: &[u8]) -> u64 {
    px.chunks_exact(8).fold(0xcbf2_9ce4_8422_2325, |h, c| {
        (h ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(23)
    })
}

/// The side (px) of the squares whose pixels are hashed apart: which of them differ tells a
/// changed picture from a tie between two tree parts at one depth, which falls either way.
const TILE: usize = 32;

/// Each square's hash (16 bits, hex), row by row.
fn tile_hashes(px: &[u8], w: usize, h: usize) -> String {
    let mut out = String::new();
    for y0 in (0..h).step_by(TILE) {
        for x0 in (0..w).step_by(TILE) {
            let x1 = (x0 + TILE).min(w);
            let sum = (y0..(y0 + TILE).min(h)).fold(0, |s: u64, y| s.rotate_left(7) ^ hash(&px[(y * w + x0) * 4..(y * w + x1) * 4]));
            let _ = write!(out, "{:04x}", (sum ^ (sum >> 16) ^ (sum >> 32) ^ (sum >> 48)) & 0xffff);
        }
    }
    out
}

/// The camera at frame `f` of a move: where it looks (from `at`), half width and yaw.
fn camera(kind: &str, f: usize, step: f64, at: DVec3, half: f32) -> (DVec3, f32, f32) {
    let t = f as f64 * step;
    // Hard moves, for what is spread over frames: each lasts 0.6 s, then rests.
    let s = t.min(0.6);
    let zoomed = |octaves: f64| (half as f64 * octaves.exp2()).clamp(MIN_HALF_W_M as f64, MAX_HALF_W_M as f64) as f32;
    // Three screens a second.
    let flung = at + DVec3::new(5.0, 0.0, -3.3) * half as f64 * s;
    // The turn keys, eased as in view.rs `settle`, pressed again every 0.2 s.
    let keyed = 45.0 + 45.0 * ((s / 0.2).floor() + 1.0 - (-12.0 * (s % 0.2)).exp()) as f32;
    match kind {
        "fling" => (flung, half, 45.0),
        // Eight times closer, or farther, in half a second and a bit.
        "dive" => (at, zoomed(-5.0 * s), 45.0),
        "rise" => (at, zoomed(5.0 * s), 45.0),
        // In and out, twice over.
        "yoyo" => (at, zoomed(1.2 * (s / 0.3 * std::f64::consts::TAU).sin()), 45.0),
        "keys" => (at, half, keyed),
        "whip" => (flung, zoomed(3.0 * s), keyed),
        // Across the view and a little down it: a screen's width in about three seconds.
        "pan" => (at + DVec3::new(0.62, 0.0, 0.16) * half as f64 * t, half, 45.0),
        // Once round in two seconds, so that the view comes in from every side.
        "circle" => {
            let (sin, cos) = (t * std::f64::consts::PI).sin_cos();
            (at + DVec3::new(sin, 0.0, 1.0 - cos) * 0.5 * half as f64, half, 45.0)
        }
        // As "pan", up a slope: the height looked at follows the ground (view.rs `settle`).
        "climb" => (at + DVec3::new(0.62, 0.11, 0.16) * half as f64 * t, half, 45.0),
        // Twice as close, or as far, in a second.
        "zoom" => (at, (half * 2f32.powf(t as f32)).clamp(MIN_HALF_W_M, MAX_HALF_W_M), 45.0),
        "zoom-in" => (at, zoomed(-t), 45.0),
        // A zoom and a turn at once, over in a fifth of a second: what is late must catch up.
        "stop" => (at, (half * 2f32.powf(t.min(0.2) as f32)).clamp(MIN_HALF_W_M, MAX_HALF_W_M), 45.0 + 120.0 * t.min(0.2) as f32),
        "turn" => (at, half, 45.0 + 120.0 * t as f32),
        _ => (at, half, 45.0),
    }
}

/// The home nearest to a place, as its settlement and parcel.
fn home_near(r: &CdlodRenderer, at: DVec3) -> Option<(usize, usize)> {
    let homes = r.settlements.iter().enumerate().flat_map(|(k, s)| {
        let homes = s.parcels().iter().enumerate().filter(|(_, p)| p.is_shown() && p.drawn_as() == settlement::Purpose::Residential);
        homes.map(move |(i, p)| ((k, i), p.distance(glam::DVec2::new(at.x, at.z))))
    });
    homes.min_by(|a, b| a.1.total_cmp(&b.1)).map(|h| h.0)
}

pub fn run_perf(args: &[String]) -> Result<(), String> {
    let out = args.first().filter(|a| !a.starts_with("--")).ok_or("missing out.json")?;
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let list = |k: &str, d: &str| -> Vec<String> { opt(k).unwrap_or_else(|| d.into()).split(',').map(str::to_owned).collect() };
    let num = |k: &str, d: f64| opt(k).and_then(|s| s.parse().ok()).unwrap_or(d);
    let sites = list("--sites", "start,wood,peak,mouth");
    let zooms: Vec<f32> = list("--zooms", "70,150,300,700,1500,2700,4500,9000,20000").iter().filter_map(|z| z.parse().ok()).collect();
    let moves = list("--moves", "still,pan,zoom,turn");
    let frames = num("--frames", 12.0) as usize;
    let repeat = num("--repeat", 1.0) as usize;
    let step = 1.0 / num("--fps", 60.0).max(1.0);
    let want_hash = !args.iter().any(|a| a == "--no-hash");
    let fresh = args.iter().any(|a| a == "--fresh");
    let spread: Vec<i32> = list("--spread", "").iter().filter_map(|n| n.parse().ok()).collect();
    let dump = opt("--dump");
    let (w, h) = opt("--size")
        .unwrap_or_else(|| "1920x1080".into())
        .split_once('x')
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
        .ok_or("--size is WIDTHxHEIGHT")?;
    if let Some(d) = &dump {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }

    let t0 = std::time::Instant::now();
    let preset = opt("--preset").unwrap_or_else(|| "continents".into());
    let world = crate::world::generate(&preset, num("--seed", 42.0) as u64, 6, 1, &crate::world::Shape::default())
        .map_err(|e| e.to_string())?;
    let world_ms = t0.elapsed().as_millis();
    let scale = ScaleConfig::default();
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
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("cdlod perf"),
        required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
        required_limits: super::world_eval::big_buffers(&adapter),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;
    let t1 = std::time::Instant::now();
    let mut r = CdlodRenderer::new(&device, scale);
    if let [synth, look, water] = spread[..] {
        r.ground.spread = super::ground::GroundSpread { synth, look, water };
    }
    if !r.enable_gpu_times(&device, &queue) {
        return Err("the adapter has no timestamp queries".into());
    }
    r.load_world(&device, &queue, &world);
    println!("{}: world {world_ms} ms, renderer {} ms", adapter.get_info().name, t1.elapsed().as_millis());

    let ground = |p: DVec3, half: f32| {
        crate::view::ground_goal(p, half, |x, z| {
            crate::view::ground_m(&world, scale.cell_m, x, z) * scale.relief_scale as f64
        })
    };
    let mut json = String::from("{\"frames\":[\n");
    let mut first = true;
    if args.iter().any(|a| a == "--regions") {
        let (game, sel) = crate::regions::dummy_game(&world);
        r.set_borders(&queue, Some(&game), sel, None, false);
    }
    // Movers are looked up where the frames' clock has them.
    r.time_override_s = Some(100.0);
    if sites.iter().any(|s| s.starts_with("boat") || s.starts_with("dock")) {
        r.build_fisheries(&world);
    }
    for _ in 0..repeat {
        for site in &sites {
            let focus = r.railway_site(site).unwrap_or_else(|| pick_focus_site(&world, &scale, site));
            for &half in &zooms {
                for kind in &moves {
                    let home = if kind == "build" { home_near(&r, focus) } else { None };
                    let home = home.map(|(k, i)| (k, i, r.settlements[k].parcels()[i].state));
                    if let Some((k, i, state)) = home {
                        r.set_parcel(k, i, settlement::ParcelState { level: 0, ..state });
                        r.settle_villages();
                    }
                    // Two frames where the move starts, so it finds what a player's camera
                    // would: everything in view already made.
                    for f in 0..frames + 2 {
                        let k = f.saturating_sub(1);
                        let (mut at, hw, yaw) = camera(kind, k, step, focus, half);
                        at.y += ground(focus, half) - focus.y;
                        if fresh {
                            r.ground.forget();
                            r.forest.invalidate();
                            r.cached_tile_rect = [f32::NAN; 4];
                        }
                        r.time_override_s = Some(100.0 + (f as f64 * step) as f32);
                        if let Some((k, i, state)) = home.filter(|_| f == 1) {
                            r.set_parcel(k, i, state);
                        }
                        let tc = std::time::Instant::now();
                        r.render_live(&device, &queue, at, hw, yaw, PITCH_DEG, w, h);
                        let cpu = tc.elapsed().as_secs_f64() * 1000.0;
                        let times = r.gpu_times(&device, &queue).ok_or("no gpu times")?;
                        let wall = tc.elapsed().as_secs_f64() * 1000.0;
                        if f < 2 {
                            continue;
                        }
                        let mut sum = String::new();
                        if want_hash || dump.is_some() {
                            let (px, _) = r.read_present(&device, &queue)?;
                            sum = tile_hashes(&px, w as usize, h as usize);
                            if let Some(d) = &dump {
                                let p = format!("{d}/{site}_{half}_{kind}_{:03}.rgba", f - 2);
                                std::fs::write(&p, &px).map_err(|e| format!("{p}: {e}"))?;
                            }
                        }
                        let _ = write!(
                            json,
                            "{}{{\"site\":\"{site}\",\"half\":{half},\"move\":\"{kind}\",\"f\":{},\"cpu\":{cpu:.3},\"wall\":{wall:.3},\"hash\":\"{sum}\",\"gpu\":{{",
                            if first { "" } else { ",\n" },
                            f - 2
                        );
                        first = false;
                        let mut sep = "";
                        for (n, ms) in times {
                            let _ = write!(json, "{sep}\"{n}\":{ms:.4}");
                            sep = ",";
                        }
                        json.push_str("}}");
                    }
                }
            }
        }
    }
    json.push_str("\n]}\n");
    std::fs::write(out, json).map_err(|e| e.to_string())?;
    println!("wrote {out} in {:.1} s", t0.elapsed().as_secs_f64());
    Ok(())
}
