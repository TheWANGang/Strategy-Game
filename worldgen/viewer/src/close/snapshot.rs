//! Windowless close-view pictures, for checking the look:
//! `worldgen-viewer --close out.ppm [preset] [seed] [width] [height] [half_m] [yaw] [seconds]`.
//! `CLOSE_AT=x,z` looks at a point in chunk metres instead of the fire; `CLOSE_ZONES=1`
//! draws the starting region's borders.

use eframe::egui_wgpu::wgpu;

use super::render::CloseRenderer;
use super::{CloseScene, Weather};
use crate::world;

pub fn run(args: &[String]) -> Result<(), String> {
    let arg = |k: usize| args.get(k).cloned();
    let out = arg(0).unwrap_or_else(|| "close.ppm".into());
    let preset = arg(1).unwrap_or_else(|| "continents".into());
    let seed: u64 = arg(2).and_then(|s| s.parse().ok()).unwrap_or(42);
    let w: u32 = arg(3).and_then(|s| s.parse().ok()).unwrap_or(1280);
    let h: u32 = arg(4).and_then(|s| s.parse().ok()).unwrap_or(800);
    let half: f32 = arg(5).and_then(|s| s.parse().ok()).unwrap_or(22.0);
    let yaw: f32 = arg(6).and_then(|s| s.parse().ok()).unwrap_or(45.0);
    let seconds: f32 = arg(7).and_then(|s| s.parse().ok()).unwrap_or(12.0);

    let t0 = std::time::Instant::now();
    let world = world::generate(&preset, seed, 6, world::SIZES[0], &world::Shape::default())
        .map_err(|e| e.to_string())?;
    let t1 = std::time::Instant::now();
    let mut scene = CloseScene::new(&world);
    println!(
        "world {} ms, close scene {} ms: {} houses, {} paths, {} plants, {} people",
        (t1 - t0).as_millis(),
        t1.elapsed().as_millis(),
        scene.hamlet.houses.len(),
        scene.hamlet.paths.len(),
        scene.chunk.plants.len(),
        scene.people.len()
    );
    let mut hist = [0usize; 16];
    for m in &scene.chunk.mat_a {
        hist[usize::from(*m).min(15)] += 1;
    }
    println!(
        "materials (share of texels): {:?}",
        hist.map(|c| c * 1000 / scene.chunk.mat_a.len())
    );
    let wet: Vec<usize> = (0..scene.chunk.water_m.len())
        .filter(|&k| scene.chunk.water_m[k] > scene.chunk.ground_m[k])
        .collect();
    if let (Some(a), Some(b)) = (wet.first(), wet.last()) {
        let n = scene.chunk.size;
        println!(
            "water texels {} from ({}, {}) to ({}, {}), middle ({}, {}); fire at {:?}",
            wet.len(),
            a % n,
            a / n,
            b % n,
            b / n,
            wet[wet.len() / 2] % n,
            wet[wet.len() / 2] / n,
            scene.hamlet.fire
        );
    }
    let mut weather = Weather::default();
    let num = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok());
    if let Some(v) = num("CLOSE_SUN") {
        weather.sun_height = v;
    }
    if let Some(v) = num("CLOSE_BEARING") {
        weather.sun_bearing = v;
    }
    let steps = (seconds * 30.0) as usize;
    let t2 = std::time::Instant::now();
    for _ in 0..steps {
        scene.step(1.0 / 30.0, &weather);
    }
    println!(
        "{seconds} s of life in {} ms; {} particles",
        t2.elapsed().as_millis(),
        scene.particles.len()
    );
    let mut cam = scene.home_camera();
    cam.half_m = half;
    cam.yaw_deg = yaw;
    cam.yaw_goal = yaw;
    if let Some((x, z)) = std::env::var("CLOSE_AT").ok().and_then(|v| {
        let (a, b) = v.split_once(',')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    }) {
        cam.target = glam::Vec3::new(x, scene.ground(x, z), z);
    }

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
        label: Some("close snapshot"),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;
    let mut r = CloseRenderer::new(&device);
    if std::env::var_os("CLOSE_ZONES").is_some() {
        let (game, selected) = crate::regions::dummy_game(&world);
        let map = crate::regions::ParcelMap::new(&world);
        let ribbons = crate::regions::region_ribbons(&world, &map, &game, selected);
        r.set_borders(
            &device,
            &queue,
            &ribbons,
            world.manifest.params.metres_per_cell,
        );
    }
    let shown = r.render(&device, &queue, &scene, &cam, &weather, [w, h]);
    // `CLOSE_FRAMES=n`: time n more frames, panning a little each frame.
    if let Some(n) = std::env::var("CLOSE_FRAMES").ok().and_then(|v| v.parse::<u32>().ok()) {
        let mut c = cam;
        let t = std::time::Instant::now();
        for k in 0..n {
            c.target.x += if k % 20 < 10 { 1.0 } else { -1.0 } * shown.art_m;
            r.render(&device, &queue, &scene, &c, &weather, [w, h]);
            device.poll(wgpu::PollType::wait_indefinitely()).ok();
        }
        let still = std::time::Instant::now();
        for _ in 0..n {
            r.render(&device, &queue, &scene, &c, &weather, [w, h]);
            device.poll(wgpu::PollType::wait_indefinitely()).ok();
        }
        println!(
            "panning {:.1} ms/frame, still {:.1} ms/frame",
            (still - t).as_secs_f32() * 1000.0 / n as f32,
            still.elapsed().as_secs_f32() * 1000.0 / n as f32
        );
    }
    let (tw, th, rgba) = r.read(&device, &queue).ok_or("readback failed")?;
    // Scale up and shift the way the viewer does, so the file shows what a screen would.
    let s = shown.scale.round().max(1.0) as i64;
    let (ox, oy) = (shown.offset_px[0] as i64, shown.offset_px[1] as i64);
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for y in 0..i64::from(h) {
        for x in 0..i64::from(w) {
            let (sx, sy) = ((x - ox).div_euclid(s), (y - oy).div_euclid(s));
            if sx < 0 || sy < 0 || sx >= i64::from(tw) || sy >= i64::from(th) {
                ppm.extend_from_slice(&[0, 0, 0]);
                continue;
            }
            let k = ((sy * i64::from(tw) + sx) * 4) as usize;
            ppm.extend_from_slice(&rgba[k..k + 3]);
        }
    }
    std::fs::write(&out, ppm).map_err(|e| e.to_string())?;
    println!(
        "wrote {out} ({w}x{h}; {tw}x{th} art pixels of {:.2} m, x{})",
        shown.art_m, shown.art_scale
    );
    Ok(())
}
