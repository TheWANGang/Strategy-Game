//! Interactive 2.5D isometric viewer for generated worlds (ADR 0024).
//! Runs in the browser (WebGPU) and natively, from the same code.

mod app;
mod cdlod;
mod close;
mod net;
mod regions;
#[allow(dead_code)] // Mirrors the format; not every field is shown yet.
mod world;

use std::sync::Arc;

use eframe::egui_wgpu::{self, wgpu};

fn wgpu_options() -> egui_wgpu::WgpuConfiguration {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    // WebGPU only in the browser (ADR 0024); native backends otherwise.
    setup.instance_descriptor.backends = if cfg!(target_arch = "wasm32") {
        wgpu::Backends::BROWSER_WEBGPU
    } else {
        wgpu::Backends::PRIMARY
    };
    setup.device_descriptor = Arc::new(|adapter: &wgpu::Adapter| {
        let supported = adapter.limits();
        wgpu::DeviceDescriptor {
            label: Some("world viewer device"),
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: 8192.min(supported.max_texture_dimension_2d),
                // Large worlds need large per-cell storage buffers.
                max_storage_buffer_binding_size: supported.max_storage_buffer_binding_size,
                max_buffer_size: supported.max_buffer_size,
                ..wgpu::Limits::default()
            },
            ..Default::default()
        }
    });
    egui_wgpu::WgpuConfiguration {
        wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    env_logger::init();
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--close") {
        if let Err(e) = close::snapshot::run(&args[2..]) {
            eprintln!("close snapshot failed: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if args.get(1).map(String::as_str) == Some("--cdlod") {
        if let Err(e) = cdlod::run_snapshot(&args[2..]) {
            eprintln!("cdlod snapshot failed: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if args.get(1).map(String::as_str) == Some("--cdlod-sweep") {
        if let Err(e) = cdlod::run_sweep(&args[2..]) {
            eprintln!("cdlod sweep failed: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if args.get(1).map(String::as_str) == Some("--voxel") {
        if let Err(e) = cdlod::run_voxel_snapshot(&args[2..]) {
            eprintln!("voxel snapshot failed: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let initial = args.get(1).map(|preset| {
        let seed = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(42);
        (preset.clone(), seed, 0)
    });
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: wgpu_options(),
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 860.0])
            .with_title("World viewer"),
        ..Default::default()
    };
    eframe::run_native(
        "World viewer",
        options,
        Box::new(move |cc| Ok(Box::new(app::ViewerApp::new(cc, initial)))),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;
    console_error_panic_hook::set_once();
    eframe::WebLogger::init(log::LevelFilter::Info).ok();

    // Optional `?preset=continents&seed=42&size=0` in the page URL (size indexes world::ROOMS).
    let initial = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .map(|q| {
            let mut preset = "continents".to_string();
            let mut seed = 42u64;
            let mut size = 1usize;
            for kv in q.trim_start_matches('?').split('&') {
                let mut it = kv.splitn(2, '=');
                match (it.next(), it.next()) {
                    (Some("preset"), Some(v)) => preset = v.to_string(),
                    (Some("seed"), Some(v)) => seed = v.parse().unwrap_or(seed),
                    (Some("size"), Some(v)) => size = v.parse().unwrap_or(size),
                    _ => {}
                }
            }
            (preset, seed, size)
        });

    let options = eframe::WebOptions {
        wgpu_options: wgpu_options(),
        ..Default::default()
    };
    wasm_bindgen_futures::spawn_local(async move {
        let document = web_sys::window()
            .and_then(|w| w.document())
            .expect("no document");
        let canvas = document
            .get_element_by_id("viewer")
            .expect("no #viewer canvas")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("#viewer is not a canvas");
        let result = eframe::WebRunner::new()
            .start(
                canvas,
                options,
                Box::new(move |cc| Ok(Box::new(app::ViewerApp::new(cc, initial)))),
            )
            .await;
        if let Some(el) = document.get_element_by_id("loading") {
            match result {
                Ok(()) => el.remove(),
                Err(e) => {
                    log::error!("failed to start: {e:?}");
                    el.set_inner_html(
                        "<p>Couldn't start the viewer. It needs a browser with <b>WebGPU</b> \
                         (recent Chrome or Edge; Firefox 141+ on Windows; Safari 26).</p>",
                    );
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use eframe::egui_wgpu::wgpu::naga;

    fn validate(src: &str) {
        let module = naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{e:?}"));
    }

    #[test]
    fn shaders_validate() {
        use crate::close::render as r;
        validate(r::SCENE_WGSL);
        validate(r::LIGHT_WGSL);
        validate(r::POST_WGSL);
        validate(r::PRESENT_WGSL);
    }

    #[test]
    fn cdlod_shaders_validate() {
        for src in [
            // cover.wgsl is prepended to the terrain and tree shaders (see cdlod/mod.rs).
            concat!(
                include_str!("cdlod/cover.wgsl"),
                include_str!("cdlod/canopy.wgsl"),
                include_str!("cdlod/cdlod.wgsl")
            ),
            include_str!("cdlod/cdlod_light.wgsl"),
            include_str!("cdlod/cdlod_post.wgsl"),
            include_str!("cdlod/cdlod_vote.wgsl"),
            include_str!("cdlod/cdlod_present.wgsl"),
            include_str!("cdlod/tile_synth.wgsl"),
            concat!(
                include_str!("cdlod/cover.wgsl"),
                include_str!("cdlod/canopy.wgsl"),
                include_str!("cdlod/forest_common.wgsl"),
                include_str!("cdlod/forest_map.wgsl")
            ),
            concat!(
                include_str!("cdlod/cover.wgsl"),
                include_str!("cdlod/canopy.wgsl"),
                include_str!("cdlod/forest_common.wgsl"),
                include_str!("cdlod/tree_parts.wgsl")
            ),
            concat!(
                include_str!("cdlod/cover.wgsl"),
                include_str!("cdlod/canopy.wgsl"),
                include_str!("cdlod/forest_common.wgsl"),
                include_str!("cdlod/house_fields.wgsl"),
                include_str!("cdlod/forest.wgsl")
            ),
            include_str!("cdlod/props.wgsl"),
            include_str!("cdlod/voxel.wgsl"),
            include_str!("cdlod/houses.wgsl"),
        ] {
            validate(src);
        }
    }

    #[test]
    fn generated_world_parses_through_the_format() {
        let w = crate::world::generate("continents", 7, 4, 1, &crate::world::Shape::default())
            .expect("generate");
        assert_eq!(w.terrain.width, w.terrain.height);
        assert!(!w.terrain.wrap_x);
        assert!(!w.manifest.routes.is_empty());
    }
}

#[cfg(test)]
mod presets {
    #[test]
    #[ignore = "slow; run with --ignored to check every preset"]
    fn every_preset_validates_at_the_default_size() {
        for p in crate::world::PRESETS {
            let w = crate::world::generate(p, 42, 6, 1, &crate::world::Shape::default()).unwrap();
            let v = &w.manifest.validation;
            println!(
                "{p}: passed={} attempt={} warnings={:?}",
                v.passed, v.attempt, v.warnings
            );
        }
    }
}
