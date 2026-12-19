//! Native, windowless rendering of one frame to an image file, for checking the look
//! without a browser: `worldgen-viewer --snapshot out.ppm [preset] [seed] [yaw] [zoom]`.

use eframe::egui_wgpu::wgpu;

use crate::camera::{Camera, auto_pitch};
use crate::renderer::{FrameParams, Look, OverlayOptions};
use crate::stylized::Stylized;
use crate::world;

pub fn run(args: &[String]) -> Result<(), String> {
    let out = args
        .first()
        .cloned()
        .unwrap_or_else(|| "snapshot.ppm".into());
    let preset = args.get(1).cloned().unwrap_or_else(|| "continents".into());
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(42);
    let yaw: f32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(45.0);
    let zoom: f32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(22.0);
    let (w, h) = (
        args.get(5).and_then(|s| s.parse().ok()).unwrap_or(640u32),
        args.get(6).and_then(|s| s.parse().ok()).unwrap_or(380u32),
    );

    // SNAPSHOT_SHAPE=m_per_cell,landform,relief overrides the default scale.
    let mut shape = world::Shape::default();
    if let Ok(v) = std::env::var("SNAPSHOT_SHAPE") {
        let n: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
        if let [m, l, r] = n[..] {
            shape.metres_per_cell = m;
            shape.landform = l;
            shape.relief = r;
        }
    }
    let side: u32 = std::env::var("SNAPSHOT_SIZE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(512);
    let t0 = std::time::Instant::now();
    let world =
        world::generate(&preset, seed, 6, (side, side), &shape).map_err(|e| e.to_string())?;
    println!("generated {side}² in {} ms", t0.elapsed().as_millis());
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
    let supported = adapter.limits();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("snapshot"),
        required_limits: wgpu::Limits {
            max_storage_buffer_binding_size: supported.max_storage_buffer_binding_size,
            max_buffer_size: supported.max_buffer_size,
            ..wgpu::Limits::default()
        },
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;

    let mut look = Look::default();
    crate::lab::apply(&crate::lab::Scales::default(), &world, &mut look);
    if std::env::var_os("SNAPSHOT_NO_SHADOWS").is_some() {
        look.shadows = false;
    }
    if let Some(r) = std::env::var("SNAPSHOT_ROUGHNESS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        look.roughness = r;
    }
    let t = &world.terrain;
    let mut camera = Camera::fit(t.width, t.height);
    if let Some(s) = world.manifest.starts.first() {
        camera.target = glam::Vec3::new(s.x as f32 + 0.5, 0.0, s.y as f32 + 0.5);
    }
    if let (Some(x), Some(z)) = (
        args.get(7).and_then(|s| s.parse().ok()),
        args.get(8).and_then(|s| s.parse().ok()),
    ) {
        if x >= 0.0 {
            camera.target = glam::Vec3::new(x, 0.0, z);
        }
    }
    if args.get(9).map(String::as_str) == Some("peak") {
        // Look at the highest land.
        let i = (0..t.width * t.height)
            .max_by(|&a, &b| t.elevation_m[a].total_cmp(&t.elevation_m[b]))
            .unwrap_or(0);
        camera.target =
            glam::Vec3::new((i % t.width) as f32 + 0.5, 0.0, (i / t.width) as f32 + 0.5);
    }
    camera.yaw_deg = yaw;
    camera.zoom = zoom;
    camera.pitch_deg = auto_pitch(zoom);
    // SNAPSHOT_LAB=band|settlement|valley: the scale lab's people and settlement, viewed
    // the way the viewer's buttons do.
    let lab_view = std::env::var("SNAPSHOT_LAB").ok();
    let scales = crate::lab::Scales::default();
    let mut props = Vec::new();
    let mut lab_rings = Vec::new();
    if let Some(view) = &lab_view {
        crate::lab::apply(&scales, &world, &mut look);
        props = crate::lab::props(&scales, &world);
        lab_rings = crate::lab::rings(&scales, &world);
        let (at, half_m) = match view.as_str() {
            "band" => (crate::lab::band_site(&world), 60.0),
            "valley" => (crate::lab::site(&world), 5000.0),
            _ => (crate::lab::site(&world), 120.0),
        };
        let y = crate::renderer::surface_smooth(&world, &look, at[0], at[1]);
        camera.target = glam::Vec3::new(at[0], y, at[1]);
        camera.zoom = half_m / crate::lab::metres_per_cell(&world);
        camera.pitch_deg = auto_pitch(camera.zoom);
        for line in crate::lab::report(&scales, &world) {
            println!("{line}");
        }
    }
    let camera = camera.snapped(h as f32);
    let overlay = OverlayOptions::default();
    let mut ribbons = if std::env::var_os("SNAPSHOT_REGIONS").is_some() {
        let (game, selected) = crate::regions::dummy_game(&world);
        let map = crate::regions::ParcelMap::new(&world);
        let mut r = Vec::new();
        if std::env::var_os("SNAPSHOT_PARCELS").is_some() {
            r = crate::regions::parcel_ribbons(&world, &map);
        }
        r.extend(crate::regions::region_ribbons(
            &world, &map, &game, selected,
        ));
        r
    } else {
        Vec::new()
    };
    ribbons.extend(lab_rings);
    let params = FrameParams {
        camera: &camera,
        look: &look,
        mode: std::env::var("SNAPSHOT_LAYER")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        time: 0.0,
        overlay: &overlay,
        show_overlay: std::env::var_os("SNAPSHOT_OVERLAY").is_some(),
        ribbons: &ribbons,
        props: &props,
    };
    let mut stylized = Stylized::new(&device);
    let start = std::time::Instant::now();
    stylized.render(&device, &queue, &world, [w, h], &params);
    println!(
        "first frame (mesh build) in {} ms",
        start.elapsed().as_millis()
    );
    let (w, h, rgba) = stylized
        .read_color(&device, &queue)
        .ok_or("readback failed")?;
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in rgba.chunks_exact(4) {
        ppm.extend_from_slice(&px[..3]);
    }
    std::fs::write(&out, ppm).map_err(|e| e.to_string())?;
    println!("wrote {out} ({w}x{h})");
    Ok(())
}
