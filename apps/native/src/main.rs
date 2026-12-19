//! Native demo: the region mechanic composed with standalone `bevy_ecs` and
//! drawn with `eframe`/`egui`.
//!
//! The rules live in `sim`, the session in `client`, and this app only maps
//! input to drafts and views to pixels and sound (ADR 0029).

mod app;
mod art;
mod audio;
mod demo;
mod input;
mod proxy;

use app::DemoApp;
use demo::Demo;

fn main() -> eframe::Result {
    if let Err(error) = env_logger::try_init() {
        eprintln!("could not start the logger: {error}");
    }
    let Some(demo) = Demo::new() else {
        log::error!("the demo world could not be built");
        return Ok(());
    };
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 720.0])
            .with_title("Strategy Game - regions demo"),
        ..Default::default()
    };
    eframe::run_native(
        "Strategy Game - regions demo",
        options,
        Box::new(move |_cc| Ok(Box::new(DemoApp::new(demo)))),
    )
}
