//! The game: generated worlds in a 2.5D isometric view (ADR 0024), and the village played in them.
//! Runs in the browser (WebGPU) and natively, from the same code.

#[cfg(feature = "ui")]
mod app;
#[cfg(feature = "ui")]
mod band;
mod cdlod;
#[cfg(feature = "ui")]
mod climate;
#[cfg(feature = "ui")]
mod journey;
#[cfg(feature = "ui")]
mod lead;
#[cfg(feature = "ui")]
mod map;
#[cfg(feature = "ui")]
mod menu;
#[cfg(feature = "ui")]
mod net;
#[cfg(all(feature = "ui", target_arch = "wasm32"))]
mod page;
#[cfg(feature = "ui")]
mod pacing;
#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
mod profile;
mod regions;
#[cfg(feature = "ui")]
mod resources;
#[cfg(feature = "ui")]
mod saves;
#[cfg(feature = "ui")]
mod style;
#[cfg(feature = "ui")]
mod starts;
#[cfg(feature = "ui")]
mod rail;
#[cfg(feature = "ui")]
mod town;
#[cfg(feature = "ui")]
mod waters;
mod waterways;
mod view;
#[cfg(feature = "ui")]
mod walk;
#[allow(dead_code)] // Mirrors the format; not every field is shown yet.
mod world;

#[cfg(feature = "ui")]
use std::sync::Arc;

#[cfg(feature = "ui")]
use eframe::egui_wgpu::{self, wgpu};

#[cfg(feature = "ui")]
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
            #[cfg(not(target_arch = "wasm32"))]
            required_features: if profile::wanted() {
                adapter.features() & wgpu::Features::TIMESTAMP_QUERY
            } else {
                wgpu::Features::empty()
            },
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

/// The headless tools (`--cdlod`, `--cdlod-anim`, `--coast-eval`, `--cdlod-sweep`,
/// `--world-eval`, `--visual-eval`, `--view-replay`, `--perf`). Returns
/// false when `args` names none of them.
#[cfg(not(target_arch = "wasm32"))]
fn run_tool(args: &[String]) -> bool {
    if args.get(1).map(String::as_str) == Some("--cdlod") {
        if let Err(e) = cdlod::run_snapshot(&args[2..]) {
            eprintln!("cdlod snapshot failed: {e}");
            std::process::exit(1);
        }
        return true;
    }
    if args.get(1).map(String::as_str) == Some("--cdlod-anim") {
        if let Err(e) = cdlod::run_anim(&args[2..]) {
            eprintln!("cdlod anim failed: {e}");
            std::process::exit(1);
        }
        return true;
    }
    if args.get(1).map(String::as_str) == Some("--anim-ab") {
        if let Err(e) = cdlod::run_anim_ab(&args[2..]) {
            eprintln!("anim a/b failed: {e}");
            std::process::exit(1);
        }
        return true;
    }
    if args.get(1).map(String::as_str) == Some("--coast-eval") {
        if let Err(e) = cdlod::run_coast_eval(&args[2..]) {
            eprintln!("coast eval failed: {e}");
            std::process::exit(1);
        }
        return true;
    }
    if args.get(1).map(String::as_str) == Some("--cdlod-sweep") {
        if let Err(e) = cdlod::run_sweep(&args[2..]) {
            eprintln!("cdlod sweep failed: {e}");
            std::process::exit(1);
        }
        return true;
    }
    if args.get(1).map(String::as_str) == Some("--world-eval") {
        if let Err(e) = cdlod::run_world_eval(&args[2..]) {
            eprintln!("world eval failed: {e}");
            std::process::exit(1);
        }
        return true;
    }
    if args.get(1).map(String::as_str) == Some("--perf") {
        if let Err(e) = cdlod::run_perf(&args[2..]) {
            eprintln!("perf failed: {e}");
            std::process::exit(1);
        }
        return true;
    }
    if args.get(1).map(String::as_str) == Some("--view-replay") {
        if let Err(e) = cdlod::view_dump::run_replay(&args[2..]) {
            eprintln!("view replay failed: {e}");
            std::process::exit(1);
        }
        return true;
    }
    if args.get(1).map(String::as_str) == Some("--visual-eval") {
        if let Err(e) = cdlod::run_visual_eval(&args[2..]) {
            eprintln!("visual eval failed: {e}");
            std::process::exit(1);
        }
        return true;
    }
    false
}

/// Built without the window (`--no-default-features`): the headless tools only.
#[cfg(all(not(feature = "ui"), not(target_arch = "wasm32")))]
fn main() {
    env_logger::init();
    let args: Vec<String> = std::env::args().collect();
    if !run_tool(&args) {
        eprintln!("headless build: use --cdlod, --cdlod-anim, --anim-ab, --coast-eval, --cdlod-sweep, --world-eval, --visual-eval or --view-replay");
        std::process::exit(2);
    }
}

#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
fn main() -> eframe::Result {
    env_logger::init();
    let args: Vec<String> = std::env::args().collect();
    if run_tool(&args) {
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
            .with_title("Strategy Game"),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        // Names the folder that holds saves and settings: with another name, games would be lost.
        "World viewer",
        options,
        Box::new(move |cc| Ok(Box::new(app::ViewerApp::new(cc, initial)))),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;
    std::panic::set_hook(Box::new(|info| {
        console_error_panic_hook::hook(info);
        page::failed(&info.to_string());
    }));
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
        if let Err(e) = result {
            log::error!("failed to start: {e:?}");
            page::failed(&e.as_string().unwrap_or_else(|| format!("{e:?}")));
        }
    });
}

#[cfg(test)]
mod tests {
    use wgpu::naga;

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
    fn cdlod_shaders_validate() {
        for src in crate::cdlod::shaders::ALL {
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
