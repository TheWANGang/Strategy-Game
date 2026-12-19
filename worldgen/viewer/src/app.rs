//! The viewer application: egui tooling around the rendering engine.

use eframe::egui;
use eframe::egui_wgpu::wgpu;
use glam::Vec3;

use crate::camera::{Camera, auto_pitch, pick};
use crate::close::render::CloseRenderer;
use crate::close::{CloseCamera, CloseScene, Weather};
use crate::lab;
use crate::net::client::{Client, Ctx, Role, Sync, WorldSpec};
use crate::net::driver::{self, NetEvent, NetHandle};
use crate::regions;
use crate::renderer::{FrameParams, Look, OverlayOptions, Ribbon, surface_smooth, surface_units};
use crate::stylized::Stylized;
use crate::world::{self, World};

const MODES: [&str; 8] = [
    "Composite",
    "Elevation & bathymetry",
    "Tectonic plates",
    "Temperature",
    "Moisture & rain shadows",
    "Basins & drainage",
    "Resources",
    "Biomes",
];

#[derive(Debug, Clone, PartialEq)]
struct GenRequest {
    preset: usize,
    seed: u64,
    size: usize,
    players: u32,
    shape: world::Shape,
}

pub struct ViewerApp {
    stylized: Stylized,
    auto_tilt: bool,
    auto_pixel: bool,
    texture: Option<egui::TextureId>,
    world: Option<World>,
    camera: Camera,
    yaw_target: f32,
    look: Look,
    mode: usize,
    overlay: OverlayOptions,
    pixel_scale: u32,
    animate: bool,
    request: GenRequest,
    pending: Option<(GenRequest, u8)>,
    status: String,
    hover: Option<(i64, i64)>,
    max_surface: f32,
    show_overlay: bool,
    show_panel: bool,
    /// Game state, and the region the player is editing.
    game: Option<sim::GameState>,
    selected: Option<sim::RegionId>,
    parcels: Option<regions::ParcelMap>,
    /// Region borders, rebuilt when the game state or selection changes (`None` = stale).
    region_ribbons: Option<Vec<Ribbon>>,
    /// Every parcel border, for judging worldgen's parcels.
    show_parcels: bool,
    parcel_ribbons: Option<Vec<Ribbon>>,
    /// What the current world was generated from (shared with other players).
    spec: Option<WorldSpec>,
    /// The shared table, and the mesh under it while connected.
    client: Client,
    net: Option<NetHandle>,
    signal_url: String,
    room: String,
    notes: Vec<String>,
    /// Connect once the first world is ready (the page link named a room).
    auto_connect: bool,
    /// G was pressed: grow the selected region into some neighbouring parcel (for testing).
    grow_key: bool,
    /// Smoothed seconds per frame, for the FPS counter.
    frame_time: f32,
    /// Scale lab: how people, buildings and relief are drawn.
    scales: lab::Scales,
    /// The close view (ADR 0028), while it is open.
    close: Option<CloseScene>,
    close_cam: Option<CloseCamera>,
    /// Show the old stylized map instead of the world view.
    classic: bool,
    weather: Weather,
    close_renderer: CloseRenderer,
    close_texture: Option<egui::TextureId>,
}

/// Signaling server used unless the page URL gives `?signal=`.
const DEFAULT_SIGNAL: &str = "wss://strategy-game-signaling.benwillis03.workers.dev";

/// A value from the page's query string (`?signal=…&room=…`); none natively.
fn query_param(name: &str) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        let q = web_sys::window()?.location().search().ok()?;
        q.trim_start_matches('?').split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            (k == name).then(|| {
                js_sys::decode_uri_component(v)
                    .ok()
                    .and_then(|s| s.as_string())
                    .unwrap_or_else(|| v.to_string())
            })
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::var(format!("VIEWER_{}", name.to_uppercase())).ok()
    }
}

/// A short random room name, easy to read out to a friend.
fn random_room() -> String {
    const WORDS: [&str; 16] = [
        "amber", "birch", "cedar", "delta", "ember", "fjord", "grove", "heath", "inlet", "juniper",
        "kestrel", "lagoon", "meadow", "nettle", "orchid", "pine",
    ];
    let id = driver::random_peer_id();
    let b = id.as_bytes();
    format!(
        "{}-{}-{}",
        WORDS[usize::from(b[0] % 16)],
        WORDS[usize::from(b[1] % 16)],
        u16::from_le_bytes([b[2], b[3]]) % 1000
    )
}

impl ViewerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<(String, u64, usize)>) -> Self {
        let rs = cc
            .wgpu_render_state
            .as_ref()
            .expect("the viewer needs the wgpu renderer (WebGPU in the browser)");
        let stylized = Stylized::new(&rs.device);
        let close_renderer = CloseRenderer::new(&rs.device);
        let mut request = GenRequest {
            preset: 1,
            seed: 42,
            size: 0,
            players: 6,
            shape: world::Shape::default(),
        };
        if let Some((preset, seed, size)) = initial {
            if let Some(i) = world::PRESETS.iter().position(|p| *p == preset) {
                request.preset = i;
            }
            request.seed = seed;
            request.size = size.min(world::SIZES.len() - 1);
        }
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        Self {
            stylized,
            auto_tilt: true,
            auto_pixel: true,
            texture: None,
            world: None,
            camera: Camera::fit(512, 512),
            yaw_target: 0.0,
            look: Look::default(),
            mode: 0,
            overlay: OverlayOptions::default(),
            pixel_scale: 2,
            animate: true,
            pending: Some((request.clone(), 2)),
            request,
            status: String::new(),
            hover: None,
            max_surface: 20.0,
            show_overlay: false,
            show_panel: true,
            game: None,
            selected: None,
            parcels: None,
            region_ribbons: None,
            show_parcels: false,
            parcel_ribbons: None,
            spec: None,
            client: Client::new(driver::random_peer_id()),
            net: None,
            signal_url: query_param("signal").unwrap_or_else(|| DEFAULT_SIGNAL.to_string()),
            room: query_param("room").unwrap_or_else(random_room),
            notes: Vec::new(),
            auto_connect: query_param("room").is_some(),
            grow_key: false,
            frame_time: 0.0,
            scales: lab::Scales::default(),
            close: None,
            close_cam: None,
            classic: false,
            weather: Weather::default(),
            close_renderer,
            close_texture: None,
        }
    }

    /// After the world was replaced: frame it, and reset what depends on it.
    fn world_replaced(&mut self, keep_camera: bool) {
        let Some(w) = &self.world else { return };
        if !keep_camera {
            self.camera = home_camera(w);
            self.yaw_target = self.camera.yaw_deg;
        }
        self.stylized.set_world();
        self.close_renderer.reset();
        if self.classic {
            self.close = None;
            self.close_cam = None;
        } else {
            let scene = CloseScene::new(w);
            // A new world opens on its own home, unless the old view is wanted.
            if !keep_camera || self.close_cam.is_none() {
                self.close_cam = Some(scene.home_camera());
            }
            self.close = Some(scene);
        }
        self.parcels = Some(regions::ParcelMap::new(w));
        self.region_ribbons = None;
        self.parcel_ribbons = None;
        if let Some(spec) = &self.spec {
            if let Some(i) = world::PRESETS.iter().position(|p| *p == spec.preset) {
                self.request.preset = i;
            }
            self.request.seed = spec.seed;
            self.request.size = spec.size;
            self.request.players = spec.players;
            self.request.shape = spec.shape.clone();
        }
        lab::apply(&self.scales, w, &mut self.look);
        self.update_max_surface();
    }

    fn connect(&mut self) {
        let handle = driver::start(
            self.signal_url.trim().to_string(),
            self.room.trim().to_string(),
        );
        self.client = Client::new(handle.me);
        self.net = Some(handle);
        self.notes
            .push(format!("Connecting to room {}…", self.room.trim()));
    }

    fn disconnect(&mut self) {
        if let Some(net) = self.net.take() {
            net.leave();
        }
        self.client.go_offline();
        self.notes
            .push("Left the room; the game carries on locally".into());
    }

    /// Feed network events to the client and send what it wants to send.
    fn pump_network(&mut self) {
        if self.auto_connect && self.world.is_some() && self.pending.is_none() {
            self.auto_connect = false;
            self.connect();
        }
        let Some(net) = self.net.as_mut() else { return };
        let events = net.drain();
        let width_before = self.world.as_ref().map(|w| w.terrain.width);
        let mut ctx = Ctx {
            world: &mut self.world,
            spec: &mut self.spec,
            game: &mut self.game,
            world_changed: false,
            game_changed: false,
        };
        let mut closed = false;
        for e in events {
            match &e {
                NetEvent::Payload(from, bytes) => {
                    log::debug!("net: {} bytes from {from:?}", bytes.len())
                }
                other => log::info!("net event: {other:?}"),
            }
            match e {
                NetEvent::Joined(peers) => self.client.joined(&peers, &mut ctx),
                NetEvent::Up(p) => self.client.peer_up(p, &mut ctx),
                NetEvent::Down(p) => self.client.peer_down(p),
                NetEvent::Payload(from, bytes) => self.client.receive(from, &bytes, &mut ctx),
                NetEvent::Failed(why) => self.client.notes.push(why),
                NetEvent::Closed => closed = true,
            }
        }
        let (world_changed, game_changed) = (ctx.world_changed, ctx.game_changed);
        for (to, bytes) in self.client.outbox.drain(..) {
            net.send(to, bytes);
        }
        for n in &self.client.notes {
            log::info!("net: {n}");
        }
        self.notes.append(&mut self.client.notes);
        if closed {
            self.net = None;
            self.client.go_offline();
        }
        if world_changed {
            let keep = width_before == self.world.as_ref().map(|w| w.terrain.width);
            self.world_replaced(keep);
        }
        if game_changed {
            self.region_ribbons = None;
        }
        if self.client.role != Role::Offline {
            let mine = self.game.as_ref().and_then(|g| self.client.my_region(g));
            if mine != self.selected {
                self.selected = mine;
                self.region_ribbons = None;
            }
        }
    }

    fn multiplayer(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Multiplayer")
            .default_open(true)
            .show(ui, |ui| {
                let connected = self.net.is_some();
                ui.add_enabled_ui(!connected, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Server");
                        ui.text_edit_singleline(&mut self.signal_url);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Room");
                        ui.text_edit_singleline(&mut self.room);
                    });
                });
                ui.horizontal(|ui| {
                    if connected {
                        if ui.button("Leave").clicked() {
                            self.disconnect();
                        }
                    } else if ui
                        .button("Connect")
                        .on_hover_text(
                            "The first player in a room hosts; others get the host's world",
                        )
                        .clicked()
                    {
                        self.connect();
                    }
                    let role = match self.client.role {
                        Role::Offline => "offline".to_string(),
                        Role::Waiting => "waiting for host…".to_string(),
                        Role::Host => format!("hosting · {} guest(s)", self.client.guests()),
                        Role::Guest { .. } => "guest".to_string(),
                    };
                    ui.label(role);
                });
                #[cfg(target_arch = "wasm32")]
                if connected {
                    let link = web_sys::window()
                        .and_then(|w| w.location().href().ok())
                        .map(|h| h.split('?').next().unwrap_or("").to_string())
                        .map(|base| {
                            let enc = |v: &str| {
                                js_sys::encode_uri_component(v)
                                    .as_string()
                                    .unwrap_or_default()
                            };
                            format!(
                                "{base}?signal={}&room={}",
                                enc(self.signal_url.trim()),
                                enc(self.room.trim())
                            )
                        });
                    if let Some(link) = link {
                        if ui.button("Copy invite link").on_hover_text(&link).clicked() {
                            ui.ctx().copy_text(link);
                        }
                    }
                }
                match self.client.sync {
                    Sync::InSync { seq } => ui.colored_label(
                        egui::Color32::from_rgb(120, 220, 120),
                        format!("In sync · {seq} commits"),
                    ),
                    Sync::Diverged { seq } => ui.colored_label(
                        egui::Color32::from_rgb(255, 110, 90),
                        format!("Out of sync at commit {seq}"),
                    ),
                    Sync::Unknown => ui.label(""),
                };
                for n in self.notes.iter().rev().take(4) {
                    ui.label(egui::RichText::new(n).weak().small());
                }
            });
    }

    fn run_pending(&mut self) {
        let Some((req, frames)) = self.pending.take() else {
            return;
        };
        if frames > 0 {
            // Let a frame with the "generating" notice reach the screen first.
            self.pending = Some((req, frames - 1));
            return;
        }
        let start = web_time::Instant::now();
        let preset = world::PRESETS[req.preset];
        match world::generate(
            preset,
            req.seed,
            req.players,
            world::SIZES[req.size],
            &req.shape,
        ) {
            Ok(w) => {
                let ms = start.elapsed().as_millis();
                let keep_camera = self
                    .world
                    .as_ref()
                    .is_some_and(|old| old.terrain.width == w.terrain.width);
                self.status = format!(
                    "{preset} · seed {} · {}×{} · generated in {ms} ms",
                    req.seed, w.terrain.width, w.terrain.height
                );
                let (game, region) = regions::dummy_game(&w);
                self.game = Some(game);
                self.selected = region;
                self.spec = Some(WorldSpec {
                    preset: preset.to_string(),
                    seed: req.seed,
                    size: req.size,
                    players: req.players,
                    shape: req.shape.clone(),
                });
                self.world = Some(w);
                self.world_replaced(keep_camera);
            }
            Err(e) => self.status = format!("Error: {e}"),
        }
    }

    fn update_max_surface(&mut self) {
        if let Some(w) = &self.world {
            let n = w.terrain.width * w.terrain.height;
            self.max_surface = (0..n)
                .map(|i| surface_units(w, &self.look, i))
                .fold(0.0_f32, f32::max)
                + 0.5;
        }
    }

    fn scale_panel(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Scale")
            .default_open(true)
            .show(ui, |ui| {
                ui.label(egui::RichText::new("World (regenerates)").strong());
                let shape = &mut self.request.shape;
                let before = shape.clone();
                ui.add(
                    egui::Slider::new(&mut shape.metres_per_cell, 25.0..=1000.0)
                        .logarithmic(true)
                        .text("m per cell"),
                );
                ui.add(
                    egui::Slider::new(&mut shape.landform, 0.5..=12.0)
                        .logarithmic(true)
                        .text("Landforms"),
                )
                .on_hover_text("How many hills and valleys fit across the map");
                ui.add(
                    egui::Slider::new(&mut shape.relief, 0.02..=1.0)
                        .logarithmic(true)
                        .text("Relief"),
                )
                .on_hover_text("Multiplies all heights: 1.0 is land up to about 5 km");
                let mut rugged = shape.ruggedness.unwrap_or(0.5);
                let mut own = shape.ruggedness.is_some();
                ui.horizontal(|ui| {
                    ui.checkbox(&mut own, "");
                    ui.add_enabled(
                        own,
                        egui::Slider::new(&mut rugged, 0.0..=1.0).text("Ruggedness"),
                    );
                });
                shape.ruggedness = own.then_some(rugged);
                ui.add(egui::Slider::new(&mut shape.latitude, 0.0..=1.0).text("Latitude"));
                ui.add(
                    egui::Slider::new(&mut shape.climate_span, 0.02..=1.0)
                        .logarithmic(true)
                        .text("Climate span"),
                );
                let (w, h) = world::SIZES[self.request.size];
                ui.label(
                    egui::RichText::new(format!(
                        "Map {:.0} × {:.0} km · hills about {:.1} km apart",
                        w as f32 * shape.metres_per_cell / 1000.0,
                        h as f32 * shape.metres_per_cell / 1000.0,
                        w as f32 * shape.metres_per_cell / 1000.0 / (4.4 * shape.landform),
                    ))
                    .weak(),
                );
                let changed = *shape != before;
                ui.horizontal(|ui| {
                    let busy = self.pending.is_some() || self.net.is_some();
                    if ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(if changed { "Regenerate*" } else { "Regenerate" }),
                        )
                        .clicked()
                    {
                        self.pending = Some((self.request.clone(), 2));
                    }
                    if ui
                        .button("Band defaults")
                        .on_hover_text("The scale for the first stage of play")
                        .clicked()
                    {
                        self.request.shape = world::Shape::default();
                        self.scales = lab::Scales::default();
                    }
                });

                ui.separator();
                ui.label(egui::RichText::new("Picture").strong());
                let sc = &mut self.scales;
                ui.add(
                    egui::Slider::new(&mut sc.vertical, 0.25..=6.0)
                        .logarithmic(true)
                        .text("Height ×"),
                )
                .on_hover_text("Vertical exaggeration: 1 is true steepness");
                ui.add(
                    egui::Slider::new(&mut sc.figure, 1.0..=20.0)
                        .logarithmic(true)
                        .text("People ×"),
                );
                ui.add(
                    egui::Slider::new(&mut sc.building, 1.0..=20.0)
                        .logarithmic(true)
                        .text("Buildings ×"),
                );
                ui.add(
                    egui::Slider::new(&mut sc.tree, 0.1..=2.0)
                        .logarithmic(true)
                        .text("Trees"),
                );
                ui.add(egui::Slider::new(&mut sc.headcount, 1..=60).text("Band size"));
                ui.add(egui::Slider::new(&mut sc.huts, 1..=20).text("Huts"));
                ui.horizontal(|ui| {
                    ui.checkbox(&mut sc.show, "Show");
                    ui.checkbox(&mut sc.rings, "1 / 4 km rings");
                    ui.checkbox(&mut sc.true_size, "True-size person");
                });
                if let Some(w) = &self.world {
                    lab::apply(&self.scales, w, &mut self.look);
                    for line in lab::report(&self.scales, w) {
                        ui.label(egui::RichText::new(line).weak());
                    }
                    ui.horizontal(|ui| {
                        let mpc = lab::metres_per_cell(w);
                        let views: [(&str, [f32; 2], f32); 3] = [
                            ("Band", lab::band_site(w), 60.0),
                            ("Settlement", lab::site(w), 120.0),
                            ("Valley", lab::site(w), 5000.0),
                        ];
                        for (name, at, half_height_m) in views {
                            if ui.button(name).clicked() {
                                self.camera.target = Vec3::new(
                                    at[0],
                                    surface_smooth(w, &self.look, at[0], at[1]),
                                    at[1],
                                );
                                self.camera.zoom = half_height_m / mpc;
                                if self.auto_tilt {
                                    self.camera.pitch_deg = auto_pitch(self.camera.zoom);
                                }
                            }
                        }
                        if ui.button("World").clicked() {
                            self.camera = Camera::fit(w.terrain.width, w.terrain.height);
                            self.yaw_target = 0.0;
                        }
                    });
                    if ui
                        .button("🌍 World view")
                        .on_hover_text("The new renderer: the whole world, zoomable from a hamlet to the continent (ADR 0028)")
                        .clicked()
                    {
                        let scene = CloseScene::new(w);
                        self.close_cam = Some(scene.home_camera());
                        self.close = Some(scene);
                        self.classic = false;
                    }
                }
            });
    }

    /// The close view's panel: back, flood, weather.
    fn close_controls(&mut self, ctx: &egui::Context) {
        egui::Window::new("World view")
            .default_pos([12.0, 12.0])
            .default_width(240.0)
            .resizable(false)
            .collapsible(true)
            .frame(egui::Frame::window(&ctx.global_style()).fill(egui::Color32::from_black_alpha(205)))
            .show(ctx, |ui| {
                if ui
                    .button("Classic map")
                    .on_hover_text("The old stylized renderer, with parcels and regions, until they move here")
                    .clicked()
                {
                    self.close = None;
                    self.close_cam = None;
                    self.classic = true;
                    return;
                }
                let Some(scene) = &mut self.close else { return };
                ui.label(
                    egui::RichText::new(format!(
                        "{} houses · {} people · drag to pan, right-drag or Q/E to turn, scroll to zoom",
                        scene.hamlet.houses.len(),
                        scene.people.len()
                    ))
                    .weak(),
                );
                ui.separator();
                ui.label(egui::RichText::new("Water").strong());
                ui.horizontal(|ui| {
                    if scene.flood.source.is_some() {
                        if ui.button("Stop the flood").clicked() {
                            scene.stop_flood();
                        }
                    } else if ui.button("🌊 Flash flood").clicked() {
                        scene.start_flood(250.0);
                    }
                    if ui.button("Drain").clicked() {
                        scene.flood.clear();
                    }
                });
                let mut rain = scene.flood.rain_mm_h;
                ui.add(egui::Slider::new(&mut rain, 0.0..=60.0).text("rain mm/h"));
                if rain != scene.flood.rain_mm_h {
                    scene.flood.rain_mm_h = rain;
                    scene.flood.active = true;
                }
                ui.separator();
                ui.label(egui::RichText::new("Sky").strong());
                let w = &mut self.weather;
                ui.add(egui::Slider::new(&mut w.sun_height, -5.0..=80.0).text("sun height °"));
                ui.add(egui::Slider::new(&mut w.sun_bearing, 0.0..=360.0).text("sun bearing °"));
                ui.add(egui::Slider::new(&mut w.clouds, 0.0..=1.0).text("clouds"));
                ui.add(egui::Slider::new(&mut w.wind_speed, 0.0..=12.0).text("wind m/s"));
                ui.add(egui::Slider::new(&mut w.wind_bearing, 0.0..=360.0).text("wind from °"));
                ui.add(egui::Slider::new(&mut w.pixel_px, 2..=5).text("pixel size (screen px)"));
                ui.horizontal(|ui| {
                    ui.checkbox(&mut w.shadows, "Shadows");
                    ui.checkbox(&mut w.outlines, "Outlines");
                    ui.add(egui::Slider::new(&mut w.mist, 0.0..=1.0).text("mist"));
                    ui.add(egui::Slider::new(&mut w.palette, 0.0..=1.0).text("palette"));
                });
            });
    }

    /// Draw the close view and handle its camera.
    fn close_view(&mut self, ui: &mut egui::Ui, rs: &eframe::egui_wgpu::RenderState) {
        let (Some(scene), Some(cam)) = (&mut self.close, &mut self.close_cam) else {
            return;
        };
        let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.1);
        scene.step(dt, &self.weather);
        let ppp = ui.ctx().pixels_per_point();
        let avail = ui.available_rect_before_wrap();
        let response = ui.interact(
            avail,
            ui.scope_id().with("close"),
            egui::Sense::click_and_drag(),
        );
        let h_px = avail.height() * ppp;
        let px = self.weather.pixel_px as f32;
        // Metres per screen pixel, as the picture is shown now.
        let m_px = |cam: &CloseCamera| {
            if cam.shown_art > 0.0 {
                cam.shown_art / px
            } else {
                2.0 * cam.half_m / h_px
            }
        };
        if response.dragged_by(egui::PointerButton::Primary) {
            let d = response.drag_delta() * ppp;
            let m = m_px(cam);
            cam.pan_pixels(d.x, d.y, m);
        }
        // Turning: free while dragging, then it settles on the nearest step.
        if response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle)
        {
            cam.yaw_deg -= response.drag_delta().x * 0.4;
            cam.yaw_goal = cam.yaw_deg;
        } else if response.drag_stopped() {
            cam.snap_turn();
        }
        let (scroll, pinch, touching) = ui.input(|i| {
            (
                i.smooth_scroll_delta.y,
                i.zoom_delta(),
                i.multi_touch().is_some(),
            )
        });
        if response.hovered() && scroll != 0.0 {
            cam.half_m *= (-scroll * 0.0015).exp();
        }
        if pinch != 1.0 && (touching || response.hovered()) {
            cam.half_m /= pinch;
        }
        if !ui.ctx().egui_wants_keyboard_input() {
            ui.input(|i| {
                if i.key_pressed(egui::Key::Q) {
                    cam.snap_turn();
                    cam.yaw_goal -= CloseCamera::TURN_STEP;
                }
                if i.key_pressed(egui::Key::E) {
                    cam.snap_turn();
                    cam.yaw_goal += CloseCamera::TURN_STEP;
                }
                let mut d = egui::Vec2::ZERO;
                if i.key_down(egui::Key::A) || i.key_down(egui::Key::ArrowLeft) {
                    d.x += 1.0;
                }
                if i.key_down(egui::Key::D) || i.key_down(egui::Key::ArrowRight) {
                    d.x -= 1.0;
                }
                if i.key_down(egui::Key::W) || i.key_down(egui::Key::ArrowUp) {
                    d.y += 1.0;
                }
                if i.key_down(egui::Key::S) || i.key_down(egui::Key::ArrowDown) {
                    d.y -= 1.0;
                }
                if d != egui::Vec2::ZERO {
                    // Half the view's height a second.
                    let speed = h_px * 0.6 * dt;
                    let m = m_px(cam);
                    cam.pan_pixels(d.x * speed, d.y * speed, m);
                }
            });
        }
        cam.settle(dt, h_px, px);
        // Keep the camera over the world, standing on the ground.
        let [ww, wh] = scene.field.size_m();
        let [ox, oz] = scene.origin_m;
        cam.target.x = cam.target.x.clamp(-ox, ww - ox);
        cam.target.z = cam.target.z.clamp(-oz, wh - oz);
        let ground = scene.ground(cam.target.x, cam.target.z);
        cam.target.y += (ground - cam.target.y) * (dt * 6.0).min(1.0);

        let screen = [(avail.width() * ppp).max(1.0) as u32, h_px.max(1.0) as u32];
        let shown = self.close_renderer.render(
            &rs.device,
            &rs.queue,
            scene,
            cam,
            &self.weather,
            screen,
            dt,
        );
        if let Some(view) = self.close_renderer.view() {
            let sampler = wgpu::SamplerDescriptor {
                label: Some("nearest"),
                mag_filter: wgpu::FilterMode::Nearest,
                min_filter: wgpu::FilterMode::Nearest,
                ..Default::default()
            };
            let mut egui_renderer = rs.renderer.write();
            match self.close_texture {
                Some(id) if shown.recreated => egui_renderer
                    .update_egui_texture_from_wgpu_texture_with_sampler_options(
                        &rs.device, view, sampler, id,
                    ),
                Some(_) => {}
                None => {
                    self.close_texture =
                        Some(egui_renderer.register_native_texture_with_sampler_options(
                            &rs.device, view, sampler,
                        ));
                }
            }
        }
        if let Some(id) = self.close_texture {
            let s = shown.scale;
            let min = avail.min + egui::vec2(shown.offset_px[0], shown.offset_px[1]) / ppp;
            let rect = egui::Rect::from_min_size(
                min,
                egui::vec2(shown.size[0] as f32 * s, shown.size[1] as f32 * s) / ppp,
            );
            ui.painter_at(avail).image(
                id,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        egui::Area::new(ui.scope_id().with("close status"))
            .anchor(egui::Align2::LEFT_BOTTOM, [12.0, -10.0])
            .interactable(false)
            .show(ui.ctx(), |ui| {
                let fps = if self.frame_time > 0.0 {
                    1.0 / self.frame_time
                } else {
                    0.0
                };
                ui.label(
                    egui::RichText::new(format!(
                        "art pixel {:.2} m ×{:.0} · {:.0} fps",
                        shown.art_m, shown.art_scale, fps
                    ))
                    .color(egui::Color32::from_gray(220)),
                );
            });
        ui.ctx().request_repaint();
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        ui.heading("World viewer");
        ui.label(egui::RichText::new("worldgen · ADR 0024").weak());
        ui.separator();

        egui::CollapsingHeader::new("Generate").default_open(true).show(ui, |ui| {
            egui::ComboBox::from_label("Preset")
                .selected_text(world::PRESETS[self.request.preset])
                .show_ui(ui, |ui| {
                    for (i, p) in world::PRESETS.iter().enumerate() {
                        ui.selectable_value(&mut self.request.preset, i, *p);
                    }
                });
            let (w, h) = world::SIZES[self.request.size];
            egui::ComboBox::from_label("Size")
                .selected_text(format!("{w} × {h}"))
                .show_ui(ui, |ui| {
                    for (i, (w, h)) in world::SIZES.iter().enumerate() {
                        ui.selectable_value(&mut self.request.size, i, format!("{w} × {h}"));
                    }
                });
            ui.horizontal(|ui| {
                ui.label("Seed");
                ui.add(egui::DragValue::new(&mut self.request.seed).speed(1));
                if ui.button("🎲").on_hover_text("Random seed").clicked() {
                    self.request.seed = web_time::SystemTime::now()
                        .duration_since(web_time::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as u64)
                        .unwrap_or(1)
                        % 1_000_000;
                }
            });
            ui.add(egui::Slider::new(&mut self.request.players, 2..=12).text("Players"));
            ui.horizontal(|ui| {
                // A shared world can't change under the other players.
                let busy = self.pending.is_some() || self.net.is_some();
                if ui.add_enabled(!busy, egui::Button::new("Generate")).clicked() {
                    self.pending = Some((self.request.clone(), 2));
                }
                if ui.add_enabled(!busy, egui::Button::new("Next seed")).clicked() {
                    self.request.seed += 1;
                    self.pending = Some((self.request.clone(), 2));
                }
            });
            if self.request.size >= 1 {
                ui.label(egui::RichText::new("Larger worlds take longer, and the generator isn't tuned for them yet.").weak());
            }
        });

        self.scale_panel(ui);

        egui::CollapsingHeader::new("View")
            .default_open(false)
            .show(ui, |ui| {
                egui::ComboBox::from_label("Layer")
                    .selected_text(MODES[self.mode])
                    .show_ui(ui, |ui| {
                        for (i, m) in MODES.iter().enumerate() {
                            ui.selectable_value(&mut self.mode, i, *m);
                        }
                    });
                ui.horizontal(|ui| {
                    if ui.button("⟲ 45°").clicked() {
                        self.yaw_target = ((self.yaw_target / 45.0).round() - 1.0) * 45.0;
                    }
                    if ui.button("⟳ 45°").clicked() {
                        self.yaw_target = ((self.yaw_target / 45.0).round() + 1.0) * 45.0;
                    }
                    if ui
                        .button("Home")
                        .on_hover_text("Close view of a start site (R)")
                        .clicked()
                    {
                        if let Some(w) = &self.world {
                            self.camera = home_camera(w);
                            self.yaw_target = self.camera.yaw_deg;
                        }
                    }
                    if ui.button("Whole world").clicked() {
                        if let Some(w) = &self.world {
                            self.camera = Camera::fit(w.terrain.width, w.terrain.height);
                            self.yaw_target = 0.0;
                        }
                    }
                });
                ui.add(egui::Slider::new(&mut self.look.forest, 0.0..=1.5).text("Forest"));
                ui.add(egui::Slider::new(&mut self.look.roughness, 0.0..=2.0).text("Roughness"));
                ui.add(egui::Slider::new(&mut self.look.grain, 0.0..=3.0).text("Texture"));
                ui.checkbox(&mut self.look.shadows, "Shadows");
                ui.add(egui::Slider::new(&mut self.look.outline, 0.0..=1.0).text("Outlines"));
                ui.add(egui::Slider::new(&mut self.look.haze, 0.0..=1.0).text("Haze"));
                ui.collapsing("Debug", |ui| {
                    ui.checkbox(&mut self.auto_tilt, "Tilt follows zoom")
                        .on_hover_text(
                            "Low and scenic close up, steeper and more map-like far out",
                        );
                    ui.add_enabled(
                        !self.auto_tilt,
                        egui::Slider::new(&mut self.camera.pitch_deg, 15.0..=89.0)
                            .text("Camera tilt°"),
                    );
                    ui.checkbox(&mut self.auto_pixel, "Automatic pixel size");
                    ui.add_enabled(
                        !self.auto_pixel,
                        egui::Slider::new(&mut self.pixel_scale, 1..=8).text("Pixel size"),
                    );
                });
                ui.add(
                    egui::Slider::new(&mut self.look.sun_azimuth_deg, 0.0..=360.0)
                        .text("Sun azimuth"),
                );
                ui.add(
                    egui::Slider::new(&mut self.look.sun_elevation_deg, 5.0..=90.0)
                        .text("Sun height"),
                );
                ui.checkbox(&mut self.animate, "Animate water");
            });

        egui::CollapsingHeader::new("Strategic overlay")
            .default_open(false)
            .show(ui, |ui| {
                ui.checkbox(&mut self.show_overlay, "Show overlay (O)");
                ui.checkbox(&mut self.overlay.xray, "Show through terrain")
                    .on_hover_text("Draw routes and places faintly where terrain hides them");
                ui.label("Routes");
                for (i, k) in world::RouteKind::ALL.iter().enumerate() {
                    colour_checkbox(ui, &mut self.overlay.routes[i], k.label(), k.color());
                }
                colour_checkbox(
                    ui,
                    &mut self.overlay.canals,
                    "Candidate canals (detail)",
                    [255, 80, 255],
                );
                ui.label("Places");
                for (i, k) in world::PlaceKind::ALL.iter().enumerate() {
                    colour_checkbox(ui, &mut self.overlay.places[i], k.label(), k.color());
                }
                colour_checkbox(ui, &mut self.overlay.starts, "Start sites", [255, 255, 255]);
            });

        self.multiplayer(ui);

        if let Some(game) = &self.game {
            egui::CollapsingHeader::new("Regions").default_open(true).show(ui, |ui| {
                for (id, r) in game.regions() {
                    let [cr, cg, cb] = r.colour.0;
                    ui.horizontal(|ui| {
                        ui.colored_label(egui::Color32::from_rgb(cr, cg, cb), "■");
                        let on = self.selected == Some(id);
                        let n = game.parcels_of(id).count();
                        let mine = self.client.role == Role::Offline || r.player == self.client.me_player();
                        let label = egui::Button::selectable(on, format!("{} ({n} parcels)", r.label));
                        if ui.add_enabled(mine, label).clicked() {
                            self.selected = if on { None } else { Some(id) };
                            self.region_ribbons = None;
                        }
                    });
                }
                ui.label(
                    egui::RichText::new("Select a region, then click a parcel next to it to add it, or right-click one of its parcels to remove it.")
                        .weak()
                        .small(),
                );
                ui.checkbox(&mut self.show_parcels, "Show all parcels")
                    .on_hover_text("Parcel borders: blue along rivers, brown along ridges, white at coasts");
            });
        }

        if let Some(w) = &self.world {
            let m = &w.manifest;
            egui::CollapsingHeader::new("World report")
                .default_open(false)
                .show(ui, |ui| {
                    let v = &m.validation;
                    ui.label(format!(
                        "Validation: {} (attempt {})",
                        if v.passed { "passed" } else { "FAILED" },
                        v.attempt
                    ));
                    ui.label(format!(
                        "Land fraction: {:.1}%",
                        v.land_fraction_actual * 100.0
                    ));
                    ui.label(format!("Fairness spread: {:.3}", v.fairness_spread));
                    for warn in &v.warnings {
                        ui.colored_label(egui::Color32::YELLOW, warn);
                    }
                    let s = &m.stats;
                    ui.label(format!(
                        "Elevation {:.0} m to {:.0} m",
                        s.elevation_min_m, s.elevation_max_m
                    ));
                    ui.label(format!(
                        "{} lakes · {} harbours · {} straits · {} passes",
                        s.lake_count, s.harbour_count, s.strait_count, s.pass_count
                    ));
                    ui.label(format!(
                        "{} routes · {} candidate canals",
                        s.route_count, s.canal_candidate_count
                    ));
                    ui.label(format!(
                        "Rivers reaching the sea: {:.0}%",
                        s.river_drains_to_ocean_pct
                    ));
                    ui.separator();
                    ui.label("Starts (early / industrial / modern):");
                    for st in &m.starts {
                        ui.label(format!(
                            "  #{}  {:.2} / {:.2} / {:.2}",
                            st.player_slot, st.early_score, st.industrial_score, st.modern_score
                        ));
                    }
                });
        }

        ui.separator();
        ui.label(egui::RichText::new(
            "Drag: pan · Right-drag: rotate · Scroll: zoom\nClick: add parcel · Right-click: remove · G: grow\nQ/E: rotate 45° · WASD: pan · R: home\nO: overlay · Tab: hide this panel",
        ).weak().small());
    }

    fn hover_info(&self, ui: &mut egui::Ui) {
        let (Some(w), Some((x, y))) = (&self.world, self.hover) else {
            return;
        };
        let t = &w.terrain;
        let Some(i) = t.index(x, y) else { return };
        let land = t.is_land(i);
        if let Some(game) = &self.game {
            let p = sim::ParcelId(t.parcel_id[i]);
            let owner = game
                .owner(p)
                .and_then(|id| game.region(id))
                .map_or("unowned", |r| r.label.as_str());
            let cells = w.manifest.parcels.get(p.0 as usize).map_or(0, |q| q.cells);
            ui.label(format!("Parcel {} · {cells} cells · {owner}", p.0));
        }
        let mat = world::MATERIAL_NAMES
            .get(t.material_id[i] as usize)
            .copied()
            .unwrap_or("?");
        let biome = world::BIOME_NAMES
            .get(t.biome_id[i] as usize)
            .copied()
            .unwrap_or("?");
        ui.label(egui::RichText::new(format!("({}, {})  {mat}", i % t.width, y)).strong());
        if land {
            ui.label(format!(
                "Elevation {:.0} m · slope {:.0}",
                t.elevation_m[i], t.slope[i]
            ));
        } else {
            ui.label(format!("Depth {:.0} m", t.bathymetry_m[i]));
        }
        ui.label(format!(
            "{biome} · {:.1} °C · moisture {:.2}",
            t.temperature_c[i], t.moisture[i]
        ));
        let names = [
            "land",
            "coast",
            "river",
            "estuary",
            "harbour site",
            "strait",
            "pass",
            "seasonal ice",
        ];
        let f: Vec<&str> = (0..8)
            .filter(|b| t.flags[i] & (1 << b) != 0)
            .map(|b| names[b])
            .collect();
        if !f.is_empty() {
            ui.label(f.join(" · "));
        }
        let r: Vec<&str> = (0..6)
            .filter(|b| t.resource_mask[i] & (1 << b) != 0)
            .map(|b| world::RESOURCE_NAMES[b])
            .collect();
        if !r.is_empty() {
            ui.label(format!("Resources: {}", r.join(", ")));
        }
        ui.label(
            egui::RichText::new(format!(
                "plate {} · basin {} · flow {}",
                t.plate_id[i], t.basin_id[i], t.flow_accum[i]
            ))
            .weak(),
        );
    }

    fn handle_input(&mut self, ui: &egui::Ui, response: &egui::Response, view_h_px: f32, ppp: f32) {
        let (width, height) = self
            .world
            .as_ref()
            .map(|w| (w.terrain.width, w.terrain.height))
            .unwrap_or((512, 512));
        if response.dragged_by(egui::PointerButton::Primary) {
            let d = response.drag_delta() * ppp;
            self.camera.pan_pixels(d.x, d.y, view_h_px);
        }
        if response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle)
        {
            let d = response.drag_delta();
            self.yaw_target -= d.x * 0.4;
            self.camera.yaw_deg = self.yaw_target;
        }
        let max_zoom = width.max(height) as f32 * 1.2;
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.camera.zoom =
                    (self.camera.zoom * (-scroll * 0.0015).exp()).clamp(0.15, max_zoom);
            }
        }
        // Pinch on touch screens (and trackpads): egui reports it as a zoom factor.
        let (pinch, touching) = ui.input(|i| (i.zoom_delta(), i.multi_touch().is_some()));
        if pinch != 1.0 && (touching || response.hovered()) {
            self.camera.zoom = (self.camera.zoom / pinch).clamp(0.15, max_zoom);
        }
        let wants_kb = ui.ctx().egui_wants_keyboard_input();
        if !wants_kb {
            let dt = ui.input(|i| i.stable_dt).min(0.1);
            let speed = 900.0 * dt;
            ui.input(|i| {
                if i.key_pressed(egui::Key::Q) {
                    self.yaw_target = ((self.yaw_target / 45.0).round() - 1.0) * 45.0;
                }
                if i.key_pressed(egui::Key::E) {
                    self.yaw_target = ((self.yaw_target / 45.0).round() + 1.0) * 45.0;
                }
                let mut d = egui::Vec2::ZERO;
                if i.key_down(egui::Key::A) || i.key_down(egui::Key::ArrowLeft) {
                    d.x += speed;
                }
                if i.key_down(egui::Key::D) || i.key_down(egui::Key::ArrowRight) {
                    d.x -= speed;
                }
                if i.key_down(egui::Key::W) || i.key_down(egui::Key::ArrowUp) {
                    d.y += speed;
                }
                if i.key_down(egui::Key::S) || i.key_down(egui::Key::ArrowDown) {
                    d.y -= speed;
                }
                if d != egui::Vec2::ZERO {
                    self.camera.pan_pixels(d.x, d.y, view_h_px);
                }
                if i.key_pressed(egui::Key::R) {
                    if let Some(w) = &self.world {
                        self.camera = home_camera(w);
                        self.yaw_target = self.camera.yaw_deg;
                    }
                }
                if i.key_pressed(egui::Key::G) {
                    self.grow_key = true;
                }
                if i.key_pressed(egui::Key::O) {
                    self.show_overlay = !self.show_overlay;
                }
                if i.key_pressed(egui::Key::Tab) {
                    self.show_panel = !self.show_panel;
                }
            });
        }
        // Ease rotation towards its target.
        let diff = self.yaw_target - self.camera.yaw_deg;
        if diff.abs() > 0.05 {
            self.camera.yaw_deg += diff * 0.25;
            ui.ctx().request_repaint();
        } else {
            self.camera.yaw_deg = self.yaw_target;
        }
        if self.auto_tilt {
            self.camera.pitch_deg = auto_pitch(self.camera.zoom);
        }
        // Keep the view on the world.
        let wf = width as f32;
        if self.world.as_ref().is_some_and(|w| w.terrain.wrap_x) {
            self.camera.target.x = self.camera.target.x.rem_euclid(wf);
        } else {
            self.camera.target.x = self.camera.target.x.clamp(0.0, wf);
        }
        self.camera.target.z = self.camera.target.z.clamp(0.0, height as f32);
    }

    fn update_hover(&mut self, response: &egui::Response, rect: egui::Rect, camera: &Camera) {
        self.hover = None;
        let (Some(w), Some(pos)) = (&self.world, response.hover_pos()) else {
            return;
        };
        let aspect = rect.width() / rect.height();
        let ndc = [
            (pos.x - rect.min.x) / rect.width() * 2.0 - 1.0,
            1.0 - (pos.y - rect.min.y) / rect.height() * 2.0,
        ];
        let (origin, dir) = camera.ray(aspect, ndc);
        let t = &w.terrain;
        let look = self.look;
        self.hover = pick(origin, dir, self.max_surface, -0.5, |x, z| {
            t.index(x, z)
                .map(|_| surface_smooth(w, &look, x as f32 + 0.5, z as f32 + 0.5))
        });
        let _ = Vec3::ZERO;
    }
}

fn colour_checkbox(ui: &mut egui::Ui, value: &mut bool, label: &str, c: [u8; 3]) {
    ui.horizontal(|ui| {
        ui.checkbox(value, "");
        ui.colored_label(egui::Color32::from_rgb(c[0], c[1], c[2]), "■");
        ui.label(label);
    });
}

impl eframe::App for ViewerApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let Some(rs) = frame.wgpu_render_state().cloned() else {
            return;
        };
        // Time between frames, smoothed; only meaningful while frames run back to back.
        let dt = ui.input(|i| i.unstable_dt);
        if dt > 0.0 && dt < 1.0 {
            self.frame_time = if self.frame_time == 0.0 {
                dt
            } else {
                self.frame_time * 0.95 + dt * 0.05
            };
        }
        self.run_pending();
        self.pump_network();
        if self.net.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        if self.pending.is_some() {
            ui.ctx().request_repaint();
        }

        let look_before = self.look;
        let ctx = ui.ctx().clone();
        if self.show_panel {
            egui::Window::new("World")
                .default_pos([12.0, 12.0])
                .default_width(260.0)
                .resizable(false)
                .collapsible(true)
                .frame(
                    egui::Frame::window(&ctx.global_style())
                        .fill(egui::Color32::from_black_alpha(205)),
                )
                .show(&ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(ctx.content_rect().height() - 80.0)
                        .show(ui, |ui| {
                            self.controls(ui);
                        });
                });
        } else {
            egui::Area::new(ui.scope_id().with("menu button"))
                .fixed_pos([12.0, 12.0])
                .show(&ctx, |ui| {
                    if ui.button("☰ World").clicked() {
                        self.show_panel = true;
                    }
                });
        }
        if self.look != look_before {
            self.update_max_surface();
        }
        egui::Area::new(ui.scope_id().with("status"))
            .anchor(egui::Align2::LEFT_BOTTOM, [12.0, -10.0])
            .interactable(false)
            .show(&ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.pending.is_some() {
                        ui.spinner();
                        ui.label(egui::RichText::new("Generating…").strong());
                    }
                    ui.label(
                        egui::RichText::new(&self.status).color(egui::Color32::from_gray(220)),
                    );
                    if self.frame_time > 0.0 {
                        ui.label(
                            egui::RichText::new(format!("{:.0} fps", 1.0 / self.frame_time))
                                .color(egui::Color32::from_gray(170)),
                        );
                    }
                });
            });

        if self.close.is_some() {
            self.close_controls(&ctx);
            egui::CentralPanel::no_frame().show(ui, |ui| self.close_view(ui, &rs));
            return;
        }
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let ppp = ui.ctx().pixels_per_point();
            let avail = ui.available_rect_before_wrap();
            if self.auto_pixel {
                // About 330 rendered pixels top to bottom, whatever the screen.
                self.pixel_scale = ((avail.height() * ppp) / 330.0).round().max(1.0) as u32;
            }
            let scale = self.pixel_scale.max(1) as f32;
            let tw = ((avail.width() * ppp) / scale).floor().max(1.0);
            let th = ((avail.height() * ppp) / scale).floor().max(1.0);
            // Integer upscale: the image covers exactly target × pixel size physical pixels.
            let rect = egui::Rect::from_min_size(
                avail.min,
                egui::vec2(tw * scale / ppp, th * scale / ppp),
            );
            let response = ui.interact(
                rect,
                ui.scope_id().with("world"),
                egui::Sense::click_and_drag(),
            );
            self.handle_input(ui, &response, th * scale, ppp);
            let frame_camera = self.camera.snapped(th);
            self.update_hover(&response, rect, &frame_camera);
            let hover_parcel = match (&self.world, self.hover) {
                (Some(w), Some(h)) => regions::parcel_at(w, h),
                _ => None,
            };
            // Clicks become sim actions; the sim decides whether they are allowed.
            let grow = std::mem::take(&mut self.grow_key);
            let action = match (&self.game, hover_parcel) {
                (Some(game), _) if grow => self.selected.and_then(|r| {
                    game.parcels_of(r)
                        .flat_map(|p| game.parcels().neighbours(p).to_vec())
                        .find_map(|n| game.grow_into(r, n))
                }),
                (Some(game), Some(p)) => {
                    let intent = regions::intent(game, self.selected, p);
                    if response.clicked() {
                        intent.add
                    } else if response.secondary_clicked() {
                        intent.remove
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(a) = action {
                let mut ctx = Ctx {
                    world: &mut self.world,
                    spec: &mut self.spec,
                    game: &mut self.game,
                    world_changed: false,
                    game_changed: false,
                };
                log::info!("net: local action {a:?}");
                match self.client.act(a, &mut ctx) {
                    Ok(()) => self.region_ribbons = None,
                    Err(e) => self.status = format!("Refused: {e}"),
                }
            }
            let mut ribbons = Vec::new();
            if let (Some(w), Some(game), Some(map)) = (&self.world, &self.game, &self.parcels) {
                if self.show_parcels {
                    ribbons.extend_from_slice(
                        self.parcel_ribbons
                            .get_or_insert_with(|| regions::parcel_ribbons(w, map)),
                    );
                }
                let selected = self.selected;
                ribbons.extend_from_slice(
                    self.region_ribbons
                        .get_or_insert_with(|| regions::region_ribbons(w, map, game, selected)),
                );
                if let Some(p) = hover_parcel {
                    ribbons.extend(regions::hover_ribbons(w, map, game, selected, p));
                }
            }

            let Some(w) = &self.world else {
                ui.painter().text(
                    avail.center(),
                    egui::Align2::CENTER_CENTER,
                    "Generating world…",
                    egui::FontId::proportional(20.0),
                    egui::Color32::GRAY,
                );
                return;
            };
            ribbons.extend(lab::rings(&self.scales, w));
            let props = lab::props(&self.scales, w);
            let time = ui.input(|i| i.time) as f32;
            let params = FrameParams {
                camera: &frame_camera,
                look: &self.look,
                mode: self.mode as u32,
                time,
                overlay: &self.overlay,
                show_overlay: self.show_overlay,
                ribbons: &ribbons,
                props: &props,
            };
            let recreated =
                self.stylized
                    .render(&rs.device, &rs.queue, w, [tw as u32, th as u32], &params);
            if let Some(view) = self.stylized.color_view() {
                let sampler = wgpu::SamplerDescriptor {
                    label: Some("nearest"),
                    mag_filter: wgpu::FilterMode::Nearest,
                    min_filter: wgpu::FilterMode::Nearest,
                    ..Default::default()
                };
                let mut egui_renderer = rs.renderer.write();
                match self.texture {
                    Some(id) if recreated => egui_renderer
                        .update_egui_texture_from_wgpu_texture_with_sampler_options(
                            &rs.device, view, sampler, id,
                        ),
                    Some(_) => {}
                    None => {
                        self.texture =
                            Some(egui_renderer.register_native_texture_with_sampler_options(
                                &rs.device, view, sampler,
                            ));
                    }
                }
            }
            if let Some(id) = self.texture {
                ui.painter().image(
                    id,
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
            scale_bar(ui, rect, frame_camera.zoom, lab::metres_per_cell(w));
            if self.hover.is_some() {
                egui::Area::new(ui.scope_id().with("hover"))
                    .fixed_pos(rect.right_top() + egui::vec2(-12.0, 12.0))
                    .pivot(egui::Align2::RIGHT_TOP)
                    .interactable(false)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_max_width(280.0);
                            self.hover_info(ui);
                        });
                    });
            }
        });

        if self.animate && self.mode == 0 {
            ui.ctx().request_repaint();
        }
    }
}

/// A close, game-like view: looking at the first start site at an angle.
fn home_camera(w: &World) -> Camera {
    let t = &w.terrain;
    let mut cam = Camera::fit(t.width, t.height);
    if let Some(s) = w.manifest.starts.first() {
        cam.target = Vec3::new(s.x as f32 + 0.5, 0.0, s.y as f32 + 0.5);
    }
    cam.zoom = 9.0;
    cam.yaw_deg = 45.0;
    cam.pitch_deg = auto_pitch(cam.zoom);
    cam
}

/// A ground scale bar in the bottom right of the view.
fn scale_bar(ui: &egui::Ui, rect: egui::Rect, zoom: f32, metres_per_cell: f32) {
    let px_per_m = rect.height() / (2.0 * zoom * metres_per_cell);
    let target = 140.0 / px_per_m;
    let nice = [1.0, 2.0, 5.0];
    let mut len = 1.0_f32;
    'outer: for p in 0..7 {
        for n in nice {
            let v = n * 10f32.powi(p);
            if v > target {
                break 'outer;
            }
            len = v;
        }
    }
    let px = len * px_per_m;
    let right = rect.right_bottom() + egui::vec2(-20.0, -34.0);
    let left = right - egui::vec2(px, 0.0);
    let painter = ui.painter();
    let stroke = egui::Stroke::new(2.0, egui::Color32::WHITE);
    painter.line_segment([left, right], stroke);
    painter.line_segment([left, left - egui::vec2(0.0, 6.0)], stroke);
    painter.line_segment([right, right - egui::vec2(0.0, 6.0)], stroke);
    let label = if len >= 1000.0 {
        format!("{} km", len / 1000.0)
    } else {
        format!("{len} m")
    };
    painter.text(
        (left + right.to_vec2()) / 2.0 - egui::vec2(0.0, 8.0),
        egui::Align2::CENTER_BOTTOM,
        label,
        egui::FontId::proportional(13.0),
        egui::Color32::WHITE,
    );
}
