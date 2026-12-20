//! The viewer application: egui tooling around the world view.

use eframe::egui;
use eframe::egui_wgpu::wgpu;

use crate::cdlod::CdlodRenderer;
use crate::cdlod::config::ScaleConfig;
use crate::close::render::{self, CloseRenderer};
use crate::close::{CloseCamera, CloseScene, PIXEL_PX, Weather};
use crate::net::client::{Client, Ctx, Role, Sync, WorldSpec};
use crate::net::driver::{self, NetEvent, NetHandle};
use crate::regions::{self, Ribbon};
use crate::world::{self, World};

#[derive(Debug, Clone, PartialEq)]
struct GenRequest {
    preset: usize,
    seed: u64,
    size: usize,
    players: u32,
    shape: world::Shape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RenderMode {
    Close,
    Hybrid,
    Cdlod,
}

pub struct ViewerApp {
    world: Option<World>,
    request: GenRequest,
    pending: Option<(GenRequest, u8)>,
    status: String,
    show_panel: bool,
    /// The world view: the scene, its camera, and how it is drawn.
    scene: Option<CloseScene>,
    cam: Option<CloseCamera>,
    weather: Weather,
    renderer: CloseRenderer,
    texture: Option<egui::TextureId>,
    cdlod: CdlodRenderer,
    cdlod_texture: Option<egui::TextureId>,
    cdlod_loaded: bool,
    render_mode: RenderMode,
    /// The generated cell under the pointer.
    hover: Option<(i64, i64)>,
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
        let mut request = GenRequest {
            preset: 1,
            seed: 42,
            size: 1,
            players: 4,
            shape: world::Shape::default(),
        };
        if let Some((preset, seed, size)) = initial {
            if let Some(i) = world::PRESETS.iter().position(|p| *p == preset) {
                request.preset = i;
            }
            request.seed = seed;
            request.size = size.min(world::ROOMS.len() - 1);
        }
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        Self {
            world: None,
            pending: Some((request.clone(), 2)),
            request,
            status: String::new(),
            show_panel: true,
            scene: None,
            cam: None,
            weather: Weather::default(),
            renderer: CloseRenderer::new(&rs.device),
            texture: None,
            cdlod: CdlodRenderer::new(&rs.device, ScaleConfig::default()),
            cdlod_texture: None,
            cdlod_loaded: false,
            render_mode: RenderMode::Cdlod,
            hover: None,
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
        }
    }

    /// After the world was replaced: build its scene, and reset what depends on it.
    fn world_replaced(&mut self, keep_camera: bool) {
        let Some(w) = &self.world else { return };
        self.renderer.reset();
        self.cdlod.reset();
        self.cdlod_loaded = false;
        let scene = CloseScene::new(w);
        // A new world opens on its own home, unless the old view is wanted.
        if !keep_camera || self.cam.is_none() {
            self.cam = Some(scene.home_camera());
        }
        self.scene = Some(scene);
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
        match world::generate(preset, req.seed, req.players, req.size, &req.shape) {
            Ok(w) => {
                let ms = start.elapsed().as_millis();
                let keep_camera = self
                    .world
                    .as_ref()
                    .is_some_and(|old| old.terrain.width == w.terrain.width);
                self.status = format!(
                    "{preset} · seed {} · {:.0} km across · generated in {ms} ms",
                    req.seed,
                    w.terrain.width as f32 * w.manifest.params.metres_per_cell / 1000.0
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

    fn controls(&mut self, ui: &mut egui::Ui) {
        ui.heading("World");
        ui.separator();

        egui::CollapsingHeader::new("Generate")
            .default_open(true)
            .show(ui, |ui| {
                egui::ComboBox::from_label("Preset")
                    .selected_text(world::PRESETS[self.request.preset])
                    .show_ui(ui, |ui| {
                        for (i, p) in world::PRESETS.iter().enumerate() {
                            ui.selectable_value(&mut self.request.preset, i, *p);
                        }
                    });
                egui::ComboBox::from_label("Room")
                    .selected_text(world::ROOMS[self.request.size])
                    .show_ui(ui, |ui| {
                        for (i, r) in world::ROOMS.iter().enumerate() {
                            ui.selectable_value(&mut self.request.size, i, *r);
                        }
                    })
                    .response
                    .on_hover_text(
                        "How much land each player has: the world grows with the players",
                    );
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
                    if ui
                        .add_enabled(!busy, egui::Button::new("Generate"))
                        .clicked()
                    {
                        self.pending = Some((self.request.clone(), 2));
                    }
                    if ui
                        .add_enabled(!busy, egui::Button::new("Next seed"))
                        .clicked()
                    {
                        self.request.seed += 1;
                        self.pending = Some((self.request.clone(), 2));
                    }
                });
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

        egui::CollapsingHeader::new("View")
            .default_open(false)
            .show(ui, |ui| {
                let w = &mut self.weather;
                ui.add(egui::Slider::new(&mut w.sun_bearing, 0.0..=360.0).text("Sun bearing °"));
                ui.add(egui::Slider::new(&mut w.sun_height, 5.0..=80.0).text("Sun height °"));
                ui.horizontal(|ui| {
                    ui.checkbox(&mut w.shadows, "Shadows");
                    ui.checkbox(&mut w.outlines, "Outlines");
                });
                ui.checkbox(&mut self.cdlod.art_pixel_light, "Light per art pixel")
                    .on_hover_text(
                        "On: shading texture (grass bumps, tone, sky shade) is decided once per art \
                         pixel, so it survives the 3x3 vote. Off: every sample lights itself and the \
                         vote keeps the majority (calmer, loses fine texture).",
                    );
                ui.checkbox(&mut self.cdlod.contrast_budget, "Contrast budget")
                    .on_hover_text(
                        "Texture moves the light at most one palette shade from the surface's \
                         broad light; only shadows and outlines step further.",
                    );
                ui.checkbox(&mut self.cdlod.dabs, "Dabs")
                    .on_hover_text(
                        "Ground as world-fixed dabs: art-pixel squares that face you but belong to \
                         the world, placed at screen precision, so they glide instead of flipping.",
                    );
                ui.checkbox(&mut self.cdlod.clean_angles, "Clean angles")
                    .on_hover_text(
                        "Pitch 30 and houses squared to 45 degrees, so at each resting turn their \
                         walls and roofs fall on clean 2:1 pixel lines.",
                    );
                ui.checkbox(&mut self.cdlod.soft_edges, "Soft edges")
                    .on_hover_text(
                        "Art pixels split between two colours take an in-between palette shade \
                         (hand anti-aliasing), so stair corners soften and flip less hard.",
                    );
                if ui
                    .button("Home")
                    .on_hover_text("Back to the start (R)")
                    .clicked()
                {
                    self.go_home();
                }
            });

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
                        "{} lakes · {} harbours · {} passes · {} parcels",
                        s.lake_count,
                        s.harbour_count,
                        s.pass_count,
                        m.parcels.len()
                    ));
                });
        }

        ui.horizontal(|ui| {
            ui.label("Renderer");
            ui.selectable_value(&mut self.render_mode, RenderMode::Cdlod, "View-Ray");
            ui.selectable_value(&mut self.render_mode, RenderMode::Hybrid, "Substrate");
            ui.selectable_value(&mut self.render_mode, RenderMode::Close, "Close");
        });
        ui.separator();
        ui.label(egui::RichText::new(
            "Drag: pan · Right-drag or Q/E: turn · Scroll: zoom\nClick: add parcel · Right-click: remove · G: grow\nWASD: pan · R: home · Tab: hide this panel",
        ).weak().small());
    }

    fn go_home(&mut self) {
        if let Some(scene) = &self.scene {
            self.cam = Some(scene.home_camera());
        }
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

    /// The world view: camera input, picking, clicks on parcels, and the picture.
    fn view(&mut self, ui: &mut egui::Ui, rs: &eframe::egui_wgpu::RenderState) {
        let avail = ui.available_rect_before_wrap();
        // The far views (View-Ray, Substrate) draw with the CDLOD renderer, whose camera is
        // an orthographic view `half_w` metres across each side of the target, at
        // CDLOD_PITCH_DEG. Input must move and zoom that camera, not the close view's.
        let far_view = self.render_mode != RenderMode::Close;
        let cdlod_w_m = self.cdlod.world_size_m().0 as f32;
        let (Some(scene), Some(cam)) = (&mut self.scene, &mut self.cam) else {
            ui.painter().text(
                avail.center(),
                egui::Align2::CENTER_CENTER,
                "Generating world…",
                egui::FontId::proportional(20.0),
                egui::Color32::GRAY,
            );
            return;
        };
        let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.1);
        scene.step(dt, &self.weather);
        let ppp = ui.ctx().pixels_per_point();
        let response = ui.interact(
            avail,
            ui.scope_id().with("view"),
            egui::Sense::click_and_drag(),
        );
        let h_px = avail.height() * ppp;
        let px = PIXEL_PX as f32;
        let screen_w = (avail.width() * ppp).max(1.0);
        // Metres per screen pixel, as the picture is shown now. In the far views `half_m` is
        // the half-width of the picture (scene metres), so a drag keeps the ground under the
        // pointer.
        let m_px = |cam: &CloseCamera| {
            if far_view {
                2.0 * cam.half_m / screen_w
            } else if cam.shown_art > 0.0 {
                cam.shown_art / px
            } else {
                2.0 * cam.half_m / h_px
            }
        };
        if response.dragged_by(egui::PointerButton::Primary) {
            let d = response.drag_delta() * ppp;
            let m = m_px(cam);
            pan(cam, far_view, d.x, d.y, m);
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
        let mut home = false;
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
                    pan(cam, far_view, d.x * speed, d.y * speed, m);
                }
                home |= i.key_pressed(egui::Key::R);
                self.grow_key |= i.key_pressed(egui::Key::G);
                if i.key_pressed(egui::Key::Tab) {
                    self.show_panel = !self.show_panel;
                }
            });
        }
        if home {
            *cam = scene.home_camera();
        }
        cam.settle(dt, h_px, px);
        let [ww, wh] = scene.field.size_m();
        if far_view && cdlod_w_m > 0.0 {
            // Zoom stays inside what the far renderer draws, so every scroll step shows (the
            // close view's 22 m home used to sit far below the 200 m floor, and scrolling out
            // did nothing visible until it climbed past it).
            let to_scene = ww / cdlod_w_m;
            cam.half_m = cam
                .half_m
                .clamp(CDLOD_MIN_HALF_W_M * to_scene, CDLOD_MAX_HALF_W_M * to_scene);
        }
        // Keep the camera over the world, standing on the ground.
        let [ox, oz] = scene.origin_m;
        cam.target.x = cam.target.x.clamp(-ox, ww - ox);
        cam.target.z = cam.target.z.clamp(-oz, wh - oz);
        let ground = scene.ground(cam.target.x, cam.target.z);
        cam.target.y += (ground - cam.target.y) * (dt * 6.0).min(1.0);

        let screen = [(avail.width() * ppp).max(1.0) as u32, h_px.max(1.0) as u32];
        // The cell under the pointer.
        let mpc = scene.field.mpc;
        self.hover = response.hover_pos().and_then(|p| {
            let at = (p - avail.min) * ppp;
            let hit = if far_view {
                // The far picture's own camera, so hover and parcel clicks land where the
                // pointer is (the close camera's pick answered for a different view).
                far_pick(cam, screen, [at.x, at.y], |x, z| scene.ground(x, z))
            } else {
                render::pick(scene, cam, screen, [at.x, at.y])?
            };
            let (x, z) = (hit.x + ox, hit.z + oz);
            Some(((x / mpc).floor() as i64, (z / mpc).floor() as i64))
        });
        self.act_on_parcels(&response);
        self.update_borders(rs, mpc);
        let (Some(scene), Some(cam)) = (&self.scene, &self.cam) else {
            return;
        };

        if self.render_mode != RenderMode::Close {
            if !self.cdlod_loaded {
                if let Some(w) = &self.world {
                    self.cdlod.load_world(&rs.device, &rs.queue, w);
                    self.cdlod_loaded = true;
                }
            }
            if self.cdlod.is_loaded() {
                let (cww, cwh) = self.cdlod.world_size_m();
                let nx = ((cam.target.x + ox) / ww.max(1.0)).clamp(0.0, 1.0) as f64;
                let nz = ((cam.target.z + oz) / wh.max(1.0)).clamp(0.0, 1.0) as f64;
                let target_world = glam::DVec3::new(nx * cww, 0.0, nz * cwh);
                let half_w = (cam.half_m * (cww as f32 / ww.max(1.0)))
                    .clamp(CDLOD_MIN_HALF_W_M, CDLOD_MAX_HALF_W_M);
                let use_voxel = self.render_mode == RenderMode::Hybrid && half_w <= 1_400.0;
                let (view, _art_size, recreated) = self.cdlod.render_live(
                    &rs.device,
                    &rs.queue,
                    target_world,
                    half_w,
                    cam.yaw_deg,
                    CDLOD_PITCH_DEG,
                    screen[0],
                    screen[1],
                    use_voxel,
                );
                let sampler = wgpu::SamplerDescriptor {
                    label: Some("cdlod nearest"),
                    mag_filter: wgpu::FilterMode::Nearest,
                    min_filter: wgpu::FilterMode::Nearest,
                    ..Default::default()
                };
                let mut egui_renderer = rs.renderer.write();
                match self.cdlod_texture {
                    Some(id) if recreated => egui_renderer
                        .update_egui_texture_from_wgpu_texture_with_sampler_options(
                            &rs.device, view, sampler, id,
                        ),
                    Some(_) => {}
                    None => {
                        self.cdlod_texture =
                            Some(egui_renderer.register_native_texture_with_sampler_options(
                                &rs.device, view, sampler,
                            ));
                    }
                }
                drop(egui_renderer);
                if let Some(id) = self.cdlod_texture {
                    ui.painter_at(avail).image(
                        id,
                        avail,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                ui.ctx().request_repaint();
                return;
            }
        }

        let shown = self
            .renderer
            .render(&rs.device, &rs.queue, scene, cam, &self.weather, screen);
        if let Some(view) = self.renderer.view() {
            let sampler = wgpu::SamplerDescriptor {
                label: Some("nearest"),
                mag_filter: wgpu::FilterMode::Nearest,
                min_filter: wgpu::FilterMode::Nearest,
                ..Default::default()
            };
            let mut egui_renderer = rs.renderer.write();
            match self.texture {
                Some(id) if shown.recreated => egui_renderer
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
            let rect = egui::Rect::from_min_size(
                avail.min,
                egui::vec2(shown.size[0] as f32, shown.size[1] as f32) / ppp,
            );
            ui.painter_at(avail).image(
                id,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        if self.hover.is_some() {
            egui::Area::new(ui.scope_id().with("hover"))
                .fixed_pos(avail.right_top() + egui::vec2(-12.0, 12.0))
                .pivot(egui::Align2::RIGHT_TOP)
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(280.0);
                        self.hover_info(ui);
                    });
                });
        }
        ui.ctx().request_repaint();
    }

    /// Clicks on the hovered parcel (and G) become sim actions; the sim decides whether
    /// they are allowed.
    fn act_on_parcels(&mut self, response: &egui::Response) {
        let hover_parcel = match (&self.world, self.hover) {
            (Some(w), Some(h)) => regions::parcel_at(w, h),
            _ => None,
        };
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
    }

    /// Region borders, every parcel's border if asked for, and the hovered parcel's outline.
    fn update_borders(&mut self, rs: &eframe::egui_wgpu::RenderState, mpc: f32) {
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
            if let Some(p) = self.hover.and_then(|h| regions::parcel_at(w, h)) {
                ribbons.extend(regions::hover_ribbons(w, map, game, selected, p));
            }
        }
        self.renderer
            .set_borders(&rs.device, &rs.queue, &ribbons, mpc);
    }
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
        if self.pending.is_some() {
            ui.ctx().request_repaint();
        }

        let ctx = ui.ctx().clone();
        if self.show_panel {
            egui::Window::new("World")
                .default_pos([12.0, 12.0])
                .default_width(260.0)
                .resizable(false)
                .collapsible(true)
                .title_bar(false)
                .frame(
                    egui::Frame::window(&ctx.global_style())
                        .fill(egui::Color32::from_black_alpha(205)),
                )
                .show(&ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(ctx.content_rect().height() - 80.0)
                        .show(ui, |ui| self.controls(ui));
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
        egui::CentralPanel::no_frame().show(ui, |ui| self.view(ui, &rs));
    }
}

/// Zoom range and pitch of the far (CDLOD) views.
const CDLOD_MIN_HALF_W_M: f32 = 200.0;
const CDLOD_MAX_HALF_W_M: f32 = 20_000.0;
const CDLOD_PITCH_DEG: f32 = 36.0;

/// Pan by a drag of `dx, dy` screen pixels of `m` metres each. The far views use the CDLOD
/// camera's axes (`FloatingOrigin::ortho_view_proj`: eye toward `(sin yaw, cos yaw)`), which
/// differ from the close camera's `(cos yaw, sin yaw)`: with the close axes a drag went the
/// wrong way after any turn away from 45°.
fn pan(cam: &mut CloseCamera, far_view: bool, dx: f32, dy: f32, m: f32) {
    if !far_view {
        cam.pan_pixels(dx, dy, m);
        return;
    }
    let (sy, cy) = cam.yaw_deg.to_radians().sin_cos();
    let right = glam::Vec3::new(cy, 0.0, -sy);
    let fwd = glam::Vec3::new(-sy, 0.0, -cy);
    let pitch = CDLOD_PITCH_DEG.to_radians().sin();
    cam.target += right * (-dx * m) + fwd * (dy * m / pitch);
}

/// The ground point under screen pixel `at` in the far view (scene metres): a ray from the
/// orthographic CDLOD camera (target at height 0, `half_m` half-width), stepped onto the
/// ground a few times.
fn far_pick(
    cam: &CloseCamera,
    screen: [u32; 2],
    at: [f32; 2],
    ground: impl Fn(f32, f32) -> f32,
) -> glam::Vec3 {
    let (w, h) = (screen[0].max(1) as f32, screen[1].max(1) as f32);
    let (sy, cy) = cam.yaw_deg.to_radians().sin_cos();
    let (sp, cp) = CDLOD_PITCH_DEG.to_radians().sin_cos();
    let d = glam::Vec3::new(cp * sy, sp, cp * cy);
    let right = glam::Vec3::new(cy, 0.0, -sy);
    let up = right.cross(-d);
    let (nx, ny) = (at[0] / w * 2.0 - 1.0, 1.0 - at[1] / h * 2.0);
    let half_h = cam.half_m * h / w;
    let p0 = glam::Vec3::new(cam.target.x, 0.0, cam.target.z)
        + right * (nx * cam.half_m)
        + up * (ny * half_h);
    let mut t = p0.y / d.y;
    for _ in 0..8 {
        let q = p0 - d * t;
        t = (p0.y - ground(q.x, q.z)) / d.y;
    }
    p0 - d * t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdlod::config::FloatingOrigin;

    /// A drag moves the ground under the pointer with it, at every turn of the far camera.
    #[test]
    fn far_pan_keeps_ground_under_pointer() {
        let (w, h) = (1280.0_f32, 720.0_f32);
        let half_w = 900.0_f32;
        for yaw in [0.0_f32, 45.0, 90.0, 135.0, 180.0, 270.0, 315.0] {
            let mut cam = CloseCamera {
                target: glam::Vec3::new(5_000.0, 0.0, 7_000.0),
                yaw_deg: yaw,
                pitch_deg: 40.0,
                half_m: half_w,
                yaw_goal: yaw,
                shown_art: 0.0,
            };
            let ground = glam::DVec3::new(5_130.0, 0.0, 6_940.0);
            let screen = |cam: &CloseCamera| {
                let t = cam.target.as_dvec3();
                let o = FloatingOrigin::snapped(t, 16.0);
                let (vp, ..) = o.ortho_view_proj(t, cam.yaw_deg, CDLOD_PITCH_DEG, half_w, w / h);
                let c = vp * o.to_local(ground).extend(1.0);
                glam::Vec2::new((c.x + 1.0) * 0.5 * w, (1.0 - c.y) * 0.5 * h)
            };
            let before = screen(&cam);
            pan(&mut cam, true, 37.0, -21.0, 2.0 * half_w / w);
            let moved = screen(&cam) - before;
            assert!(
                (moved - glam::Vec2::new(37.0, -21.0)).length() < 0.5,
                "yaw {yaw}: ground moved {moved:?} for a drag of (37, -21)"
            );
        }
    }

    /// Picking a pixel finds the ground point drawn there.
    #[test]
    fn far_pick_finds_the_drawn_point() {
        let (w, h) = (1280.0_f32, 720.0_f32);
        let half_w = 1_500.0_f32;
        let ground = |x: f32, z: f32| 120.0 + 0.05 * x - 0.03 * z;
        for yaw in [0.0_f32, 45.0, 135.0, 270.0] {
            let cam = CloseCamera {
                target: glam::Vec3::new(4_000.0, 0.0, 3_000.0),
                yaw_deg: yaw,
                pitch_deg: 40.0,
                half_m: half_w,
                yaw_goal: yaw,
                shown_art: 0.0,
            };
            let p = glam::DVec3::new(4_400.0, ground(4_400.0, 2_700.0) as f64, 2_700.0);
            let t = cam.target.as_dvec3();
            let o = FloatingOrigin::snapped(t, 16.0);
            let (vp, ..) = o.ortho_view_proj(t, yaw, CDLOD_PITCH_DEG, half_w, w / h);
            let c = vp * o.to_local(p).extend(1.0);
            let at = [(c.x + 1.0) * 0.5 * w, (1.0 - c.y) * 0.5 * h];
            let hit = far_pick(&cam, [w as u32, h as u32], at, ground);
            assert!(
                (hit - p.as_vec3()).length() < 1.0,
                "yaw {yaw}: picked {hit:?}, drawn at {p:?}"
            );
        }
    }
}
