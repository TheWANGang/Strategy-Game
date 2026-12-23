//! The viewer application: egui tooling around the world view.

use eframe::egui;
use eframe::egui_wgpu::wgpu;

use crate::cdlod::borders::{self, HoverKind};
use crate::cdlod::config::ScaleConfig;
use crate::cdlod::{self, CdlodRenderer, canal};
use crate::cdlod::weather::Weather;
use crate::draw::{Build, Ground, Mark};
use crate::net::client::{Client, Ctx, Role, Sync, WorldSpec};
use crate::net::driver::{self, NetEvent, NetHandle};
use crate::regions;
use crate::view::{self, Camera};
use crate::world::{self, World};

/// Colours of the side view.
const SIDE_LAND: [u8; 3] = [98, 84, 62];
const SIDE_WATER: [u8; 3] = [52, 134, 190];

#[derive(Debug, Clone, PartialEq)]
struct GenRequest {
    preset: usize,
    seed: u64,
    size: usize,
    players: u32,
    shape: world::Shape,
}

pub struct ViewerApp {
    world: Option<World>,
    request: GenRequest,
    pending: Option<(GenRequest, u8)>,
    status: String,
    show_panel: bool,
    /// The world view: its camera and the renderer that draws it.
    cam: Option<Camera>,
    cdlod: CdlodRenderer,
    /// Lines and trains are shown (View > Railways).
    railways: bool,
    /// Canals, their locks and boats are shown (View > Canals).
    canals: bool,
    /// A canal is being drawn (Build > Canal), and those drawn before.
    build: Option<Build>,
    drawn: Vec<canal::Sketch>,
    finish_canal: bool,
    citizens: bool,
    cdlod_texture: Option<egui::TextureId>,
    cdlod_loaded: bool,
    /// The generated cell under the pointer.
    hover: Option<(i64, i64)>,
    /// The parcel drawn under the pointer (borders.rs `smooth_parcel`, the rule the
    /// renderer draws borders by, so clicks land in the parcel the player sees).
    hover_parcel: Option<sim::ParcelId>,
    /// Draw every parcel's border, for judging worldgen's parcels.
    show_parcels: bool,
    /// View > Weather: whether it is drawn, and which kind.
    weather_on: bool,
    weather: Weather,
    /// Game state, and the region the player is editing.
    game: Option<sim::GameState>,
    selected: Option<sim::RegionId>,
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
    /// F9 or View > Dump view: write the next frame's view dump (cdlod/view_dump.rs).
    dump_view: bool,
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
        let mut cdlod = CdlodRenderer::new(&rs.device, ScaleConfig::default());
        cdlod.spread_ground_work();
        Self {
            world: None,
            pending: Some((request.clone(), 2)),
            request,
            status: String::new(),
            show_panel: true,
            cam: None,
            cdlod,
            railways: std::env::var("RAILWAYS").is_ok_and(|v| v != "0"),
            build: None,
            drawn: Vec::new(),
            finish_canal: false,
            canals: std::env::var("CANALS").is_ok_and(|v| v != "0"),
            citizens: std::env::var("CITIZENS").is_ok_and(|v| v != "0"),
            cdlod_texture: None,
            cdlod_loaded: false,
            hover: None,
            hover_parcel: None,
            show_parcels: false,
            weather_on: Weather::from_env() != Weather::CLEAR,
            weather: Some(Weather::from_env())
                .filter(|w| *w != Weather::CLEAR)
                .or_else(|| Weather::preset("cloudy"))
                .unwrap_or_default(),
            game: None,
            selected: None,
            spec: None,
            client: Client::new(driver::random_peer_id()),
            net: None,
            signal_url: query_param("signal").unwrap_or_else(|| DEFAULT_SIGNAL.to_string()),
            room: query_param("room").unwrap_or_else(random_room),
            notes: Vec::new(),
            auto_connect: query_param("room").is_some(),
            grow_key: false,
            frame_time: 0.0,
            dump_view: false,
        }
    }

    /// After the world was replaced: reset what depends on it.
    fn world_replaced(&mut self, keep_camera: bool) {
        let Some(w) = &self.world else { return };
        self.cdlod.reset();
        self.build = None;
        self.drawn.clear();
        self.cdlod_loaded = false;
        // A new world opens on its own home, unless the old view is wanted.
        if !keep_camera || self.cam.is_none() {
            self.cam = Some(home_camera(w));
        }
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
        // Borders follow game state by themselves (CdlodRenderer::set_borders every frame
        // compares and rewrites only what changed), so a peer's action shows up as soon as
        // it is applied here.
        let _ = game_changed;
        if self.client.role != Role::Offline {
            let mine = self.game.as_ref().and_then(|g| self.client.my_region(g));
            if mine != self.selected {
                self.selected = mine;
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
                        }
                    });
                }
                ui.label(
                    egui::RichText::new("Select a region, then click a parcel next to it to add it, or right-click one of its parcels to remove it.")
                        .weak()
                        .small(),
                );
                ui.checkbox(&mut self.show_parcels, "Show all parcels")
                    .on_hover_text("Every parcel's border (coasts are left to the shoreline)");
            });
        }

        self.build_controls(ui);

        egui::CollapsingHeader::new("View")
            .default_open(false)
            .show(ui, |ui| {
                ui.checkbox(&mut self.railways, "Railways")
                    .on_hover_text("Lines between the villages, with trains: a stand-in for the industrial age");
                ui.checkbox(&mut self.canals, "Canals")
                    .on_hover_text("Cuts between waters, with locks and boats sized to the waters they join");
                ui.checkbox(&mut self.citizens, "People")
                    .on_hover_text("Roads between the villages, and people on them, in the villages and on the platforms");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.weather_on, "Weather")
                        .on_hover_text("Clouds, rain, storms and snow over the world");
                    let now = Weather::PRESETS.iter().find(|(_, w)| *w == self.weather).map_or("custom", |(n, _)| *n);
                    ui.add_enabled_ui(self.weather_on, |ui| {
                        egui::ComboBox::from_id_salt("weather kind").selected_text(now).show_ui(ui, |ui| {
                            for (name, w) in Weather::PRESETS.into_iter().filter(|(_, w)| *w != Weather::CLEAR) {
                                ui.selectable_value(&mut self.weather, w, name);
                            }
                        });
                    });
                });
                self.cdlod.weather = if self.weather_on { self.weather } else { Weather::CLEAR };
                if ui
                    .button("Home")
                    .on_hover_text("Back to the start (R)")
                    .clicked()
                {
                    self.go_home();
                }
                if ui
                    .button("Dump view")
                    .on_hover_text(
                        "Everything needed to draw this frame again: camera, derived matrices, \
                         world recipe, borders, time (F9). Replay with --view-replay",
                    )
                    .clicked()
                {
                    self.dump_view = true;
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

        ui.separator();
        ui.label(egui::RichText::new(
            "Drag: pan · Right-drag or Q/E: turn · Scroll: zoom\nClick: add parcel · Right-click: remove · G: grow\nWASD: pan · R: home · Tab: hide this panel · F9: dump view",
        ).weak().small());
    }

    /// Writes the frame just rendered as a view dump. Natively: `view-dumps/view-<time>.json`
    /// with the frame as a png beside it; in the browser the json goes to the clipboard and
    /// the console (no blocking readback there, so no picture hash).
    fn write_view_dump(
        &mut self,
        ctx: &egui::Context,
        rs: &eframe::egui_wgpu::RenderState,
        cam: Camera,
        ppp: f32,
    ) {
        use cdlod::view_dump;
        let app = view_dump::AppRecord {
            yaw_goal_deg: cam.yaw_goal,
            grounded: cam.grounded,
            pixels_per_point: ppp,
            hover_cell: self.hover,
            status: self.status.clone(),
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = ctx;
            let dir = std::path::Path::new("view-dumps");
            let stamp = web_time::SystemTime::now()
                .duration_since(web_time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis());
            let png = format!("view-{stamp}.png");
            let res = std::fs::create_dir_all(dir)
                .map_err(|e| e.to_string())
                .and_then(|_| self.cdlod.read_present(&rs.device, &rs.queue))
                .and_then(|(rgba, size)| {
                    view_dump::write_png(&dir.join(&png), size, &rgba)?;
                    let d = self
                        .cdlod
                        .view_dump("app", self.game.as_ref(), Some(app), Some((&rgba, size, Some(png.clone()))))
                        .ok_or("no frame drawn yet")?;
                    let path = dir.join(format!("view-{stamp}.view.json"));
                    view_dump::write_dump(&path, &d)?;
                    Ok(path)
                });
            match res {
                Ok(path) => {
                    log::info!("view dump: {}", path.display());
                    self.notes.push(format!("View dumped to {}", path.display()));
                }
                Err(e) => self.notes.push(format!("View dump failed: {e}")),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = rs;
            match self
                .cdlod
                .view_dump("app", self.game.as_ref(), Some(app), None)
                .and_then(|d| serde_json::to_string_pretty(&d).ok())
            {
                Some(json) => {
                    log::info!("view dump:\n{json}");
                    ctx.copy_text(json);
                    self.notes.push("View dump copied to the clipboard (and the console)".into());
                }
                None => self.notes.push("View dump: no frame drawn yet".into()),
            }
        }
    }

    fn go_home(&mut self) {
        if let Some(w) = &self.world {
            self.cam = Some(home_camera(w));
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
            let p = self.hover_parcel.unwrap_or(sim::ParcelId(t.parcel_id[i]));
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
        if !self.cdlod_loaded {
            if let Some(w) = &self.world {
                self.cdlod.load_world(&rs.device, &rs.queue, w);
                if let Some(spec) = &self.spec {
                    self.cdlod.set_recipe(cdlod::view_dump::WorldRecipe {
                        preset: spec.preset.clone(),
                        seed: spec.seed,
                        players: spec.players,
                        room: spec.size,
                        shape: spec.shape.clone(),
                    });
                }
                self.cdlod_loaded = true;
            }
        }
        let (Some(world), Some(cam)) = (&self.world, &mut self.cam) else {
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
        let ppp = ui.ctx().pixels_per_point();
        let response = ui.interact(
            avail,
            ui.scope_id().with("view"),
            egui::Sense::click_and_drag(),
        );
        let screen = [
            (avail.width() * ppp).max(1.0) as u32,
            (avail.height() * ppp).max(1.0) as u32,
        ];
        // Metres per screen pixel: `half_m` is half the picture's width, so a drag keeps the
        // ground under the pointer.
        let m_px = 2.0 * cam.half_m / screen[0] as f32;
        let holding = self.build.as_ref().is_some_and(|b| b.hand.is_holding());
        if response.dragged_by(egui::PointerButton::Primary) && !holding {
            let d = response.drag_delta() * ppp;
            cam.pan_pixels(d.x, d.y, m_px);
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
                    cam.yaw_goal -= Camera::TURN_STEP;
                }
                if i.key_pressed(egui::Key::E) {
                    cam.snap_turn();
                    cam.yaw_goal += Camera::TURN_STEP;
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
                    let speed = screen[1] as f32 * 0.6 * dt;
                    cam.pan_pixels(d.x * speed, d.y * speed, m_px);
                }
                self.finish_canal |= i.key_pressed(egui::Key::Enter);
                if i.key_pressed(egui::Key::Escape) {
                    self.build = None;
                }
                home |= i.key_pressed(egui::Key::R);
                self.grow_key |= i.key_pressed(egui::Key::G);
                self.dump_view |= i.key_pressed(egui::Key::F9);
                if i.key_pressed(egui::Key::Tab) {
                    self.show_panel = !self.show_panel;
                }
            });
        }
        if home {
            *cam = home_camera(world);
        }
        // The cell under the pointer.
        let cell_m = ScaleConfig::default().cell_m;
        cam.settle(dt, self.cdlod.world_size_m(), |x, z| view::ground_m(world, cell_m, x, z));
        let hit = response.hover_pos().map(|p| {
            let at = (p - avail.min) * ppp;
            cam.pick(screen, [at.x, at.y], |x, z| {
                view::ground_m(world, cell_m, x, z)
            })
        });
        self.hover = hit.map(|hit| {
            (
                (hit.x / cell_m).floor() as i64,
                (hit.z / cell_m).floor() as i64,
            )
        });
        self.hover_parcel = hit.and_then(|hit| {
            borders::smooth_parcel(world, cell_m as f32, hit.x as f32, hit.z as f32)
        });
        // The pointer's place on the ground, and how far a pin can be caught from.
        if self.build.is_some() {
            self.act_on_canal(
                &response,
                hit.map(|p| glam::DVec2::new(p.x, p.z)),
                f64::from(m_px * 12.0 * ppp),
            );
        } else {
            self.act_on_parcels(&response);
        }
        let hover = self.hover_parcel.map(|p| {
            let kind = match &self.game {
                Some(game) => {
                    let i = regions::intent(game, self.selected, p);
                    if i.add.is_some() {
                        HoverKind::Add
                    } else if i.remove.is_some() {
                        HoverKind::Remove
                    } else {
                        HoverKind::None
                    }
                }
                None => HoverKind::None,
            };
            (p, kind)
        });
        self.cdlod.set_borders(
            &rs.queue,
            self.game.as_ref(),
            self.selected,
            hover,
            self.show_parcels,
        );
        let Some(cam) = self.cam else { return };

        if self.cdlod.is_loaded() {
            self.cdlod.citizens_on = self.citizens;
            if let Some(w) = &self.world {
                self.cdlod.set_canals(&rs.device, &rs.queue, w, self.canals);
                self.cdlod
                    .set_railways(&rs.device, &rs.queue, w, self.railways);
                match &mut self.build {
                    Some(build) => {
                        let mut on = Ground {
                            cdlod: &mut self.cdlod,
                            device: &rs.device,
                            queue: &rs.queue,
                            world: w,
                        };
                        if self.finish_canal {
                            build.dig();
                        }
                        build.step(&mut on, &self.drawn, f64::from(dt));
                        self.drawn.extend(build.done());
                    }
                    None => {
                        self.cdlod
                            .set_drawn_canals(&rs.device, &rs.queue, w, self.drawn.clone())
                    }
                }
                self.finish_canal = false;
            }
            let (view, _size, recreated) = self.cdlod.render_live(
                &rs.device,
                &rs.queue,
                cam.target,
                cam.half_m,
                cam.yaw_deg,
                view::PITCH_DEG,
                screen[0],
                screen[1],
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
            if std::mem::take(&mut self.dump_view) {
                self.write_view_dump(ui.ctx(), rs, cam, ppp);
            }
            if let Some(id) = self.cdlod_texture {
                ui.painter_at(avail).image(
                    id,
                    avail,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
        }
        if let Some(build) = &self.build {
            let paint = ui.painter_at(avail);
            // Where boats can go already, each body of water in one colour.
            let ground = |p: glam::DVec2| view::ground_m(self.world.as_ref().expect("a world is shown"), ScaleConfig::default().cell_m, p.x, p.y);
            let middle = glam::DVec2::new(cam.target.x, cam.target.z);
            for (p, [r, g, b]) in self.cdlod.waters().marks(middle, (f64::from(cam.half_m) * 2.0).min(6_000.0)) {
                let at = cam.shows(screen, glam::DVec3::new(p.x, ground(p), p.y));
                let at = avail.min + egui::vec2(at[0], at[1]) / ppp;
                if avail.contains(at) {
                    paint.circle_filled(at, 1.5, egui::Color32::from_rgba_unmultiplied(r, g, b, 170));
                }
            }
            let shows = |p: glam::DVec2| {
                let at = cam.shows(screen, glam::DVec3::new(p.x, ground(p), p.y));
                avail.min + egui::vec2(at[0], at[1]) / ppp
            };
            for m in build.marks() {
                let [r, g, b] = Mark::colour(m.meets);
                let wide = if m.meets == Some(canal::Meets::Lock) { 7.0 } else { 3.5 };
                paint.line_segment(m.line.map(shows), egui::Stroke::new(wide, egui::Color32::from_rgb(r, g, b)));
            }
            if let Some(stop) = build.stop() {
                let [r, g, b] = Mark::colour(None);
                paint.circle_stroke(shows(stop.at), 11.0, egui::Stroke::new(3.0, egui::Color32::from_rgb(r, g, b)));
            }
            for p in build.hand.pins() {
                let y = view::ground_m(
                    self.world.as_ref().expect("a world is shown"),
                    ScaleConfig::default().cell_m,
                    p.x,
                    p.y,
                );
                let at = cam.shows(screen, glam::DVec3::new(p.x, y, p.y));
                let at = avail.min + egui::vec2(at[0], at[1]) / ppp;
                paint.circle(at, 6.0, egui::Color32::from_rgb(246, 238, 214), egui::Stroke::new(2.0, egui::Color32::from_rgb(30, 26, 34)));
            }
            // The canal from the side: what it does to the land, and why.
            let wide = (avail.width() * 0.6).min(760.0);
            let foot = egui::Rect::from_min_size(
                egui::pos2(avail.center().x - wide * 0.5, avail.bottom() - 132.0),
                egui::vec2(wide, 120.0),
            );
            let columns = build.side(wide as usize);
            if !columns.is_empty() {
                paint.rect_filled(foot, 4.0, egui::Color32::from_rgba_unmultiplied(30, 26, 34, 225));
            }
            for (i, c) in columns.iter().enumerate() {
                let x = foot.left() + i as f32 + 0.5;
                let y = |v: f32| foot.bottom() - v * foot.height();
                let bar = |a: f32, b: f32, [r, g, k]: [u8; 3]| {
                    paint.line_segment([egui::pos2(x, y(a)), egui::pos2(x, y(b))], egui::Stroke::new(1.0, egui::Color32::from_rgb(r, g, k)));
                };
                bar(0.0, c.land, SIDE_LAND);
                if c.meets != canal::Meets::Level && c.meets != canal::Meets::Open {
                    bar(c.land, c.water, Mark::colour(Some(c.meets)));
                }
                bar(c.water - 0.02, c.water + 0.02, SIDE_WATER);
            }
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

    /// What can be built by hand.
    fn build_controls(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Build").default_open(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Canal:");
                for (class, name) in [(canal::Class::Narrow, "Narrow"), (canal::Class::Broad, "Broad"), (canal::Class::Ship, "Ship")] {
                    let on = self.build.as_ref().is_some_and(|b| b.hand.class == class);
                    if ui.selectable_label(on, name).clicked() {
                        self.build = (!on).then(|| Build::new(class));
                    }
                }
            });
            if let Some(build) = &mut self.build {
                ui.label(egui::RichText::new("1. Lay the route: click from point to point. Drag a point to move it, right-click to take the last one back. The canal keeps to your line and moves the land for it; it bends aside only where that would take more than its size allows.").weak().small());
                ui.horizontal_wrapped(|ui| {
                    use canal::Meets::{Arches, Bank, Cut, Level, Lock};
                    for (meets, name) in [(Level, "as it lies"), (Cut, "dug down"), (Bank, "banked up"), (Arches, "arches"), (Lock, "lock")] {
                        let [r, g, b] = Mark::colour(Some(meets));
                        ui.label(egui::RichText::new(name).small().color(egui::Color32::from_rgb(r, g, b)));
                    }
                });
                if let Some(d) = build.draft() {
                    ui.label(d.say());
                }
                if let Some(stop) = build.stop() {
                    ui.colored_label(egui::Color32::from_rgb(200, 70, 60), stop.why.say());
                }
                let word = egui::Button::new(if build.is_digging() { "Digging…" } else { "2. Dig it (Enter)" });
                if ui.add_enabled(build.is_ready(), word).clicked() {
                    build.dig();
                }
            } else if !self.drawn.is_empty() && ui.button("Fill in the last canal").clicked() {
                self.drawn.pop();
            }
        });
    }

    /// Clicks and drags while a canal is being drawn. `at`: the ground under the pointer.
    fn act_on_canal(&mut self, response: &egui::Response, at: Option<glam::DVec2>, reach_m: f64) {
        let Some(build) = self.build.as_mut().filter(|b| !b.is_digging()) else {
            return;
        };
        let hand = &mut build.hand;
        if response.drag_started_by(egui::PointerButton::Primary) {
            hand.hold(at.and_then(|p| hand.pin_at(p, reach_m)));
        }
        hand.point(at);
        if response.drag_stopped() {
            hand.hold(None);
        }
        if let Some(p) = at.filter(|_| response.clicked()) {
            hand.put(p);
        }
        if response.secondary_clicked() && !hand.take_back() {
            self.build = None;
        }
    }

    /// Clicks on the hovered parcel (and G) become sim actions; the sim decides whether
    /// they are allowed.
    fn act_on_parcels(&mut self, response: &egui::Response) {
        let hover_parcel = self.hover_parcel;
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
                Ok(()) => {}
                Err(e) => self.status = format!("Refused: {e}"),
            }
        }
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

/// The camera a world opens on: its first settlement, close up.
fn home_camera(w: &World) -> Camera {
    Camera::looking_at(cdlod::pick_focus_site(w, &ScaleConfig::default(), "start"))
}
