//! A/B animations: the same river reaches at the same moments, drawn with two sets of shaders
//! side by side, and how fast the water's pattern is seen to move against how fast it flows.

use super::world_eval::river_closeups;
use super::weather::Weather;
use super::{CdlodRenderer, ScaleConfig, shaders};
use crate::world;
use std::path::Path;

const PITCH_DEG: f32 = 36.0;
const GAP_PX: usize = 4;

/// `worldgen-viewer --anim-ab out_dir [--a viewer_dir] [--b viewer_dir] [--seed 42]
/// [--sites cascade,bend] [--zooms 20,60] [--seconds 4] [--fps 12] [--size 640x360]`
///
/// `--weather-a clear --weather-b storm` sets each side's weather (weather.rs `PRESETS`).
///
/// A is drawn left, B right; each reads its shaders from the given viewer crate dir (say a
/// worktree of another commit), or the built-in ones. Writes an animated png per reach and
/// zoom and an `index.html` that plays them all.
pub fn run_anim_ab(args: &[String]) -> Result<(), String> {
    let out_dir = args.first().filter(|a| !a.starts_with("--")).ok_or("missing out dir")?;
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let num = |k: &str, d: f32| opt(k).and_then(|s| s.parse().ok()).unwrap_or(d);
    let seed = num("--seed", 42.0) as u64;
    let fps = num("--fps", 12.0).max(1.0);
    let frames = (num("--seconds", 4.0) * fps).round().max(4.0) as usize;
    let size = opt("--size").unwrap_or_else(|| "640x360".into());
    let (w, h) = size
        .split_once('x')
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
        .ok_or("--size is WIDTHxHEIGHT")?;
    let only: Option<Vec<String>> = opt("--sites").map(|s| s.split(',').map(str::to_owned).collect());
    let zooms: Vec<f32> = opt("--zooms")
        .unwrap_or_else(|| "20,60".into())
        .split(',')
        .filter_map(|z| z.parse().ok())
        .collect();
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;

    let world = world::generate("continents", seed, 4, 1, &world::Shape::default()).map_err(|e| e.to_string())?;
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
    println!("anim a/b on {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("anim a/b"),
        required_limits: super::world_eval::big_buffers(&adapter),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;

    let mut sides = Vec::new();
    for (dir, sky) in [(opt("--a"), opt("--weather-a")), (opt("--b"), opt("--weather-b"))] {
        if let Some(d) = &dir {
            if !Path::new(d).join("src/cdlod/synth.wgsl").exists() {
                return Err(format!("{d}: no viewer shaders there"));
            }
        }
        *shaders::OVERRIDE_DIR.lock().unwrap() = dir;
        let mut r = CdlodRenderer::new(&device, ScaleConfig::default());
        if let Some(s) = sky {
            r.weather = Weather::preset(&s).ok_or(format!("no weather {s}"))?;
        }
        r.load_world(&device, &queue, &world);
        sides.push(r);
    }
    *shaders::OVERRIDE_DIR.lock().unwrap() = None;

    let mut html = String::from(
        "<!doctype html><meta charset=utf-8><title>River A/B</title>\
         <style>body{background:#222;color:#eee;font:14px sans-serif}img{image-rendering:pixelated;max-width:100%}</style>\
         <h1>Rivers: A left, B right</h1>\n",
    );
    let sites = river_closeups(sides[1].drawn_rivers(), None);
    for site in sites.iter().filter(|s| only.as_ref().is_none_or(|o| o.iter().any(|n| n == s.name))) {
        for &half_w in &zooms {
            let mut clips: Vec<Vec<Vec<u8>>> = Vec::new();
            let mut notes = Vec::new();
            for r in &mut sides {
                let mut clip = Vec::with_capacity(frames);
                for f in 0..frames {
                    r.time_override_s = Some(100.0 + f as f32 / fps);
                    clip.push(r.render_snapshot(&device, &queue, site.target, half_w, site.yaw_deg, PITCH_DEG, w, h)?);
                }
                // The water's own velocity round the middle of the picture.
                let mut flow = [0.0_f32; 2];
                let mut wet = 0.0_f32;
                if let Some((_, pts)) = r.read_ground_lattice(&device, &queue)? {
                    for p in pts.iter().filter(|p| p.key[3] != 0 && p.f0[1] > p.f0[0]) {
                        let sp = f32::from_bits(p.key[2] as u32);
                        let d = [p.key[0] as f32 * sp - site.target.x as f32, p.key[1] as f32 * sp - site.target.z as f32];
                        if d[0].hypot(d[1]) < half_w * 0.3 {
                            flow = [flow[0] + p.f1[0], flow[1] + p.f1[1]];
                            wet += 1.0;
                        }
                    }
                }
                let flow = flow.map(|v| v / wet.max(1.0));
                let m = seen_speed(&clip, w as usize, h as usize, half_w, site.yaw_deg, flow, fps);
                notes.push(format!(
                    "seen {:.1} m/s (match {:.2}), flows {:.1} m/s, {:.1}% of the middle changes a frame",
                    m.speed, m.fit, flow[0].hypot(flow[1]), m.changing * 100.0
                ));
                clips.push(clip);
            }
            let file = format!("{}-{half_w:.0}m.png", site.name);
            write_pair(&Path::new(out_dir).join(&file), &clips, w as usize, h as usize, fps)?;
            println!("  {:<11} {half_w:>3.0} m  A: {}\n  {:<17}  B: {}", site.name, notes[0], "", notes[1]);
            html += &format!(
                "<h2>{} at {half_w:.0} m</h2><p>A: {}<br>B: {}</p><img src=\"{file}\">\n",
                site.name, notes[0], notes[1]
            );
        }
    }
    std::fs::write(Path::new(out_dir).join("index.html"), html).map_err(|e| e.to_string())?;
    println!("wrote {out_dir}/index.html ({frames} frames at {fps} fps)");
    Ok(())
}

struct Motion {
    speed: f32,
    fit: f32,
    changing: f32,
}

/// The speed along `flow` at which the moving part of the picture best matches itself a
/// half second later (long enough to cross several dabs; its mean over the clip, everything that holds still, taken off).
fn seen_speed(clip: &[Vec<u8>], w: usize, h: usize, half_w: f32, yaw_deg: f32, flow: [f32; 2], fps: f32) -> Motion {
    let lum: Vec<Vec<f32>> = clip
        .iter()
        .map(|f| f.chunks_exact(4).map(|p| 0.21 * p[0] as f32 + 0.72 * p[1] as f32 + 0.07 * p[2] as f32).collect())
        .collect();
    let n = lum.len() as f32;
    let mean: Vec<f32> = (0..w * h).map(|i| lum.iter().map(|f| f[i]).sum::<f32>() / n).collect();
    let (x0, x1, y0, y1) = (w * 3 / 10, w * 7 / 10, h * 3 / 10, h * 7 / 10);
    let (mut changed, mut seen) = (0usize, 0usize);
    for pair in lum.windows(2) {
        for y in y0..y1 {
            for x in x0..x1 {
                seen += 1;
                changed += usize::from((pair[1][y * w + x] - pair[0][y * w + x]).abs() > 2.0);
            }
        }
    }
    // Ground metres to picture pixels: right is square to the eye's bearing, and away from the
    // eye is up the picture, foreshortened by the pitch.
    let (s, c) = yaw_deg.to_radians().sin_cos();
    let px_per_m = w as f32 / (2.0 * half_w);
    let l = flow[0].hypot(flow[1]).max(1e-3);
    let d = [flow[0] / l, flow[1] / l];
    let px = [(d[0] * c - d[1] * s) * px_per_m, (d[0] * s + d[1] * c) * px_per_m * PITCH_DEG.to_radians().sin()];
    let lag = ((fps * 0.5).round() as usize).clamp(1, lum.len() - 1);
    let dt = lag as f32 / fps;
    let mut best = (0.0_f32, f32::MIN);
    for k in -10..=60 {
        let v = k as f32 * 0.1;
        let (dx, dy) = ((px[0] * v * dt).round() as i64, (px[1] * v * dt).round() as i64);
        let (mut ab, mut aa, mut bb) = (0.0_f64, 1e-6_f64, 1e-6_f64);
        for f in (0..lum.len() - lag).step_by(3) {
            for y in y0..y1 {
                for x in x0..x1 {
                    let (xx, yy) = (x as i64 + dx, y as i64 + dy);
                    if xx < 0 || yy < 0 || xx >= w as i64 || yy >= h as i64 {
                        continue;
                    }
                    let (i, j) = (y * w + x, yy as usize * w + xx as usize);
                    let (a, b) = ((lum[f][i] - mean[i]) as f64, (lum[f + lag][j] - mean[j]) as f64);
                    ab += a * b;
                    aa += a * a;
                    bb += b * b;
                }
            }
        }
        let r = (ab / (aa * bb).sqrt()) as f32;
        if r > best.1 {
            best = (v, r);
        }
    }
    Motion { speed: best.0, fit: best.1, changing: changed as f32 / seen.max(1) as f32 }
}

fn write_pair(path: &Path, clips: &[Vec<Vec<u8>>], w: usize, h: usize, fps: f32) -> Result<(), String> {
    let full = w * 2 + GAP_PX;
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), full as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_animated(clips[0].len() as u32, 0).map_err(|e| e.to_string())?;
    enc.set_frame_delay(100, (fps * 100.0) as u16).map_err(|e| e.to_string())?;
    let mut out = enc.write_header().map_err(|e| e.to_string())?;
    for (a, b) in clips[0].iter().zip(&clips[1]) {
        let mut px = Vec::with_capacity(full * h * 3);
        for y in 0..h {
            let row = |f: &[u8], px: &mut Vec<u8>| {
                for p in f[y * w * 4..(y + 1) * w * 4].chunks_exact(4) {
                    px.extend_from_slice(&p[..3]);
                }
            };
            row(a, &mut px);
            px.extend(std::iter::repeat_n(255, GAP_PX * 3));
            row(b, &mut px);
        }
        out.write_image_data(&px).map_err(|e| e.to_string())?;
    }
    out.finish().map_err(|e| e.to_string())
}
