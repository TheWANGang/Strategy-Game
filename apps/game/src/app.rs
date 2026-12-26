//! The viewer application: egui tooling around the world view.

use eframe::egui;
use eframe::egui_wgpu::wgpu;

use crate::band::{self, BandPlay};
use crate::cdlod::borders::{self, HoverKind};
use crate::cdlod::config::ScaleConfig;
use crate::cdlod::season::Season;
use crate::cdlod::weather::Weather;
use crate::climate::Climate;
use crate::cdlod::{self, CdlodRenderer, Looked};
use crate::net::client::{Client, Ctx, Role, Sync, WorldSpec};
use crate::net::driver::{self, NetEvent, NetHandle};
use crate::pacing::{self, Pacing};
#[cfg(not(target_arch = "wasm32"))]
use crate::profile;
use crate::rail::RailPlay;
use crate::regions;
use crate::resources;
use crate::saves::Saves;
use crate::style::{Dress, Look, Style};
use crate::town::save::Save;
use crate::town::scouts::Wilds;
use crate::town::shared::LaidOut;
use crate::town::{Chosen, FAR_M, Land, Map, Spot, Survey, TownPlay};
use crate::view::{self, Camera};
use crate::walk;
use crate::world::{self, World};
use sim::town::scouts::Known;

#[derive(Debug, Clone, PartialEq)]
struct GenRequest {
    preset: usize,
    seed: u64,
    size: usize,
    players: u32,
    shape: world::Shape,
}

impl GenRequest {
    /// None if this build does not know such worlds.
    fn of(spec: &WorldSpec) -> Option<Self> {
        let preset = world::PRESETS.iter().position(|p| *p == spec.preset)?;
        Some(Self { preset, seed: spec.seed, size: spec.size, players: spec.players, shape: spec.shape.clone() })
    }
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
    citizens: bool,
    birds: bool,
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
    /// How the interface looks, and what the player chose of it.
    style: Style,
    look: Look,
    /// The village demo, while it is being played (town.rs).
    town: Option<TownPlay>,
    /// Whether people were shown before the demo, which shows them.
    people_before: bool,
    /// Start the village demo once the world is drawn.
    start_town: bool,
    /// The band that has not settled yet, if the game starts with one (band.rs).
    band: Option<BandPlay>,
    /// Start as a band once the world is drawn.
    start_band: bool,
    /// A new game starts with its land unseen but for what is near.
    unknown: bool,
    /// Where games are kept from one visit to the next.
    saves: Saves,
    /// The player has asked to go on with the stored game.
    go_on: bool,
    /// The game to go on with once its world is drawn.
    resume: Option<Box<Save>>,
    /// Why the saved game could not be opened, till the player says what to do.
    unread: Option<String>,
    /// The game played, or the last one, began with a band.
    wild: bool,
    /// Villages are put up at once and not built up before the player's eyes.
    at_once: bool,
    /// The railway builder, while it is open (rail.rs).
    rail: Option<RailPlay>,
    /// Start the railway builder once the world is drawn.
    start_rail: bool,
    /// What the current world was generated from (shared with other players).
    spec: Option<WorldSpec>,
    /// The shared table, and the mesh under it while connected.
    client: Client,
    net: Option<NetHandle>,
    signal_url: String,
    room: String,
    notes: Vec<String>,
    /// The host's game, to be opened once its world is drawn.
    joins: Option<Box<Save>>,
    /// A guest has just been left with the game.
    go_on_alone: bool,
    /// Connect once the first world is ready (the page link named a room).
    auto_connect: bool,
    /// G was pressed: grow the selected region into some neighbouring parcel (for testing).
    grow_key: bool,
    /// Smoothed seconds per frame, for the FPS counter.
    frame_time: f32,
    /// Screen pixels per drawn pixel of the world, each way (`?pixels=`).
    pixel_size: u32,
    /// The frame rate cap (`?fps=`, or View > Frame cap), and what keeps to it.
    fps: f32,
    pacing: Pacing,
    /// `VIEWER_PROFILE=1`: prints where frames' time goes.
    #[cfg(not(target_arch = "wasm32"))]
    profile: Option<profile::Profile>,
    /// F9 or View > Dump view: write the next frame's view dump (cdlod/view_dump.rs).
    dump_view: bool,
    /// The page's loading notice is still up.
    #[cfg(target_arch = "wasm32")]
    page_waits: bool,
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

fn asked(name: &str) -> bool {
    query_param(name).is_some_and(|v| v != "0")
}

/// The folder this build is served from; none natively.
fn folder() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let path = web_sys::window().and_then(|w| w.location().pathname().ok()).unwrap_or_default();
        path.rsplit_once('/').map_or(String::new(), |(folder, _)| folder.to_string())
    }
    #[cfg(not(target_arch = "wasm32"))]
    String::new()
}

fn random_seed() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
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
        let named = initial.is_some();
        if let Some((preset, seed, size)) = initial {
            if let Some(i) = world::PRESETS.iter().position(|p| *p == preset) {
                request.preset = i;
            }
            request.seed = seed;
            request.size = size.min(world::ROOMS.len() - 1);
        }
        let (mut start_town, mut start_band) = (asked("town"), asked("band"));
        let saves = Saves::new(folder(), random_seed().to_string(), cc.storage);
        let mut resume = None;
        let mut unread = None;
        if (start_town || start_band) && query_param("room").is_none() {
            // A link to another world than the game's asks for a new one there.
            let any = ["preset", "seed", "size"].iter().all(|p| query_param(p).is_none()) && (cfg!(target_arch = "wasm32") || !named);
            match saves.stored(cc.storage) {
                Some(Ok(save)) => match GenRequest::of(&save.world) {
                    Some(world) if any || world == request => {
                        request = world;
                        resume = Some(Box::new(save));
                    }
                    _ => {}
                },
                Some(Err(why)) => unread = Some(why),
                None => {}
            }
        }
        if resume.is_some() || unread.is_some() {
            (start_town, start_band) = (false, false);
        }
        let look = Look::load(cc.storage);
        let style = Style::new(&cc.egui_ctx, look);
        let mut cdlod = CdlodRenderer::new(&rs.device, ScaleConfig::default());
        cdlod.spread_ground_work();
        #[cfg(target_arch = "wasm32")]
        rs.device.set_device_lost_callback(|reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                crate::page::failed(&format!("The graphics device was lost. {message}"));
            }
        });
        #[cfg(not(target_arch = "wasm32"))]
        let profile = profile::wanted().then(|| {
            if !cdlod.enable_gpu_times(&rs.device, &rs.queue) {
                log::warn!("VIEWER_PROFILE: this GPU has no timestamps");
            }
            profile::Profile::default()
        });
        let fps = query_param("fps")
            .and_then(|v| v.parse().ok())
            .unwrap_or(pacing::FPS);
        Self {
            world: None,
            pending: Some((request.clone(), 2)),
            request,
            status: String::new(),
            show_panel: true,
            cam: None,
            cdlod,
            railways: std::env::var("RAILWAYS").is_ok_and(|v| v != "0"),
            citizens: std::env::var("CITIZENS").is_ok_and(|v| v != "0"),
            birds: std::env::var("BIRDS").is_ok_and(|v| v != "0"),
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
            style,
            look,
            town: None,
            people_before: false,
            start_town,
            band: None,
            start_band,
            unknown: asked("unknown"),
            saves,
            go_on: false,
            resume,
            unread,
            wild: asked("band"),
            at_once: false,
            rail: None,
            start_rail: asked("rail"),
            spec: None,
            client: Client::new(driver::random_peer_id()),
            net: None,
            signal_url: query_param("signal").unwrap_or_else(|| DEFAULT_SIGNAL.to_string()),
            room: query_param("room").unwrap_or_else(random_room),
            notes: Vec::new(),
            joins: None,
            go_on_alone: false,
            auto_connect: query_param("room").is_some(),
            grow_key: false,
            frame_time: 0.0,
            pixel_size: query_param("pixels")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1u32)
                .clamp(1, 3),
            fps,
            pacing: Pacing::new(fps),
            dump_view: false,
            #[cfg(target_arch = "wasm32")]
            page_waits: true,
            #[cfg(not(target_arch = "wasm32"))]
            profile,
        }
    }

    /// After the world was replaced: reset what depends on it.
    fn world_replaced(&mut self, keep_camera: bool) {
        let Some(w) = &self.world else { return };
        self.cdlod.reset();
        self.cdlod_loaded = false;
        if self.band.take().is_some() {
            self.citizens = self.people_before;
        }
        self.town = None;
        self.rail = None;
        // A new world opens on its own home, unless the old view is wanted.
        if !keep_camera || self.cam.is_none() {
            self.cam = Some(home_camera(w));
        }
        if let Some(request) = self.spec.as_ref().and_then(GenRequest::of) {
            self.request = request;
        }
    }

    /// Starts the village demo on the first settlement, once the renderer has laid it out.
    fn found_town(&mut self, ctx: &egui::Context) {
        self.start_town = false;
        let Some(world) = &self.world else { return };
        let Some(first) = self
            .cdlod
            .first_village(world)
            .filter(|v| !v.sites.is_empty())
        else {
            self.status = "This world has no settlement to play".into();
            return;
        };
        let cell_m = ScaleConfig::default().cell_m;
        let trees = |at| crate::town::trees_round(&world.terrain, cell_m, at);
        let has = first
            .parcel
            .map_or_else(Default::default, |p| resources::of_parcel(world, p));
        let climate = first.parcel.map_or_else(Climate::default, |p| Climate::of_parcel(world, p));
        let mut town = TownPlay::new(self.request.seed, first, has, trees);
        town.set_climate(climate);
        self.people_before = std::mem::replace(&mut self.citizens, true);
        self.wild = false;
        self.saves.begin();
        self.play_town(ctx, town, self.unseen());
        self.go_home();
    }

    /// Land of which nothing has been seen, if a new game is to start with that.
    fn unseen(&self) -> Option<Known> {
        let t = &self.world.as_ref().filter(|_| self.unknown)?.terrain;
        let size = |n: usize| u32::try_from(n).unwrap_or(0);
        Some(Known::nothing(size(t.width), size(t.height), ScaleConfig::default().cell_m as u32))
    }

    /// Goes on with the demo from its first village, once there is a neighbour next door. `known`
    /// is what has been seen of the land, if not all of it is known.
    fn play_town(&mut self, ctx: &egui::Context, mut town: TownPlay, known: Option<Known>) {
        let Some(world) = &self.world else { return };
        town.begin();
        let cell_m = ScaleConfig::default().cell_m;
        let trees = |at| crate::town::trees_round(&world.terrain, cell_m, at);
        let climate_of = |p: Option<u32>| p.map_or_else(Climate::default, |p| Climate::of_parcel(world, p));
        if let Some((village, road)) = self
            .cdlod
            .neighbour_village(world, sim::town::settled::ROOM as usize)
        {
            let has = village
                .parcel
                .map_or_else(Default::default, |p| resources::of_parcel(world, p));
            let climate = climate_of(village.parcel);
            town.add_neighbour(self.request.seed, village, road, has, trees);
            town.set_climate(climate);
        }
        if let Some(village) = self
            .cdlod
            .overseas_village(world, sim::town::settled::ROOM as usize)
        {
            let has = village
                .parcel
                .map_or_else(Default::default, |p| resources::of_parcel(world, p));
            let climate = climate_of(village.parcel);
            town.add_overseas(self.request.seed, village, has, trees);
            town.set_climate(climate);
        }
        if let Some(known) = known {
            town.hide_land(known);
        }
        // Another hand each time, also in the same world.
        town.deal_ambitions(random_seed());
        self.open_town(ctx, town);
    }

    /// Goes on with a saved game.
    fn resume_town(&mut self, ctx: &egui::Context, storage: &mut dyn eframe::Storage) {
        let Some(save) = self.resume.take() else { return };
        self.wild = save.wild;
        if let Some(kept) = save.band() {
            match self.land_for(kept.at()) {
                Some(land) => {
                    self.saves.take_up(storage);
                    self.lead_band(BandPlay::go_on_with(kept.clone(), land));
                }
                None => self.unread = Some("The band would stand in water in the world as this version makes it".into()),
            }
            return;
        }
        let Some(town) = self.lay_out(*save, None) else {
            self.unread = Some("There is no room for its villages in the world as this version makes it".into());
            // As it was before.
            self.cdlod.reset();
            self.cdlod_loaded = false;
            return;
        };
        self.saves.take_up(storage);
        let at = town.home();
        self.people_before = std::mem::replace(&mut self.citizens, true);
        self.at_once = true;
        self.open_town(ctx, town);
        self.cam = Some(looking_at(at, view::HOME_HALF_W_M));
    }

    /// Lays out the villages of a saved game, or none if one of them has no room. It is the host's if
    /// the player is a `guest`, in that seat.
    fn lay_out(&mut self, save: Save, guest: Option<u8>) -> Option<TownPlay> {
        let world = self.world.as_ref()?;
        if save.wild {
            self.cdlod.clear_land();
        }
        let mut laid: Vec<(cdlod::PlayedVillage, Vec<glam::DVec2>, Climate)> = Vec::new();
        for v in save.villages() {
            let from = v.from.as_ref().map(|(k, road)| (laid[*k].0.settlement, road));
            let (village, road) = self.cdlod.village_again(world, laid.is_empty(), v.hearth, from)?;
            let climate = village.parcel.map_or_else(Climate::default, |p| Climate::of_parcel(world, p));
            laid.push((village, road, climate));
        }
        let cell_m = ScaleConfig::default().cell_m;
        let trees = |at| crate::town::trees_round(&world.terrain, cell_m, at);
        match guest {
            Some(seat) => TownPlay::join(seat, save, laid, trees),
            None => TownPlay::go_on_with(save, laid, trees),
        }
    }

    /// Writes the game being played to where it is kept.
    fn keep(&mut self, storage: &mut dyn eframe::Storage) {
        let Some(spec) = &self.spec else { return };
        // Somebody else's game is theirs to keep.
        if self.town.as_ref().is_some_and(TownPlay::is_guest) {
            return;
        }
        let save = match (&self.town, &self.band) {
            (Some(town), _) => town.save(spec.clone(), self.wild, |settlement| self.cdlod.road_plan(settlement)),
            (None, Some(band)) => Save::of_band(spec.clone(), band.keep()),
            (None, None) => return,
        };
        self.saves.keep(storage, &save);
        self.tell_of_saves();
    }

    fn tell_of_saves(&mut self) {
        if let Some(band) = &mut self.band {
            band.kept = self.saves.kept;
        }
        let Some(town) = &mut self.town else { return };
        town.kept = self.saves.kept;
        town.before.clone_from(&self.saves.before);
        town.before_opens = self.saves.before_opens;
    }

    /// Goes on with the game that is stored, in its own world.
    fn open_stored(&mut self, storage: &mut dyn eframe::Storage) {
        let read = self.saves.stored(Some(storage));
        let known = read.map(|r| r.and_then(|save| GenRequest::of(&save.world).map(|world| (save, world)).ok_or_else(|| "This version does not make such worlds".to_string())));
        match known {
            Some(Ok((save, world))) => {
                self.resume = Some(Box::new(save));
                if world != self.request || self.spec.as_ref().and_then(GenRequest::of).as_ref() != Some(&world) {
                    self.request = world.clone();
                    self.pending = Some((world, 2));
                }
            }
            Some(Err(why)) => self.unread = Some(why),
            None => {}
        }
    }

    /// Says that the saved game cannot be opened, and asks what to do.
    fn unread_card(&mut self, ctx: &egui::Context, storage: Option<&mut (dyn eframe::Storage + 'static)>) {
        let Some(why) = &self.unread else { return };
        let (mut anew, mut back) = (false, false);
        egui::Window::new("Your game did not open")
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(false)
            .resizable(false)
            .default_width(320.0)
            .show(ctx, |ui| {
                ui.label(format!("{why}."));
                ui.label("It is still kept, and a later version may open it. If you start a new game, find it under Settings as the game before.");
                ui.add_space(8.0);
                anew = ui.button("Start a new game").clicked();
                if let Some(before) = self.saves.before.as_ref().filter(|_| self.saves.before_opens) {
                    back = ui.button(format!("Go back to {before}")).clicked();
                }
            });
        if back && let Some(storage) = storage {
            self.unread = None;
            self.saves.swap(storage);
            self.open_stored(storage);
        }
        if anew {
            self.unread = None;
            self.start_anew();
        }
    }

    fn start_anew(&mut self) {
        (self.start_town, self.start_band) = (!self.wild, self.wild);
    }

    fn open_town(&mut self, ctx: &egui::Context, mut town: TownPlay) {
        let Some(world) = &self.world else { return };
        let (width, height) = self.cdlod.world_size_m();
        town.set_map(Map {
            picture: ctx.load_texture(
                "map",
                crate::map::picture(world),
                egui::TextureOptions::NEAREST,
            ),
            size_m: glam::DVec2::new(width, height),
        });
        self.town = Some(town);
        self.tell_of_saves();
        self.show_panel = false;
    }

    /// Starts with a band where the first settlement would be, on land without any villages.
    fn found_band(&mut self) {
        self.start_band = false;
        let Some(world) = &self.world else { return };
        let land = walk::Land::new(&world.terrain, ScaleConfig::default().cell_m, self.cdlod.drawn_rivers());
        // The first place with land enough to roam, or else the one with the most.
        let mut best: Option<(f64, glam::DVec2)> = None;
        for st in self.cdlod.settlements() {
            let roam = land.roam_km2(st.hearth);
            if best.is_none_or(|b| b.0 < ROAM_KM2 && roam > b.0) {
                best = Some((roam, st.hearth));
            }
        }
        let Some((_, at)) = best else {
            self.status = "This world has no place to start".into();
            return;
        };
        let mut band = BandPlay::new(at, land);
        if let Some(known) = self.unseen() {
            band.hide_land(known);
        }
        self.wild = true;
        self.saves.begin();
        self.lead_band(band);
    }

    /// The land for people who stand there, if anybody can.
    fn land_for(&self, at: glam::DVec2) -> Option<walk::Land> {
        let land = walk::Land::new(&self.world.as_ref()?.terrain, ScaleConfig::default().cell_m, self.cdlod.drawn_rivers());
        (land.roam_km2(at) > 0.0 && land.way(at, at, walk::How::Quickest).is_ok()).then_some(land)
    }

    /// Goes on with a band, on land without any villages.
    fn lead_band(&mut self, band: BandPlay) {
        self.cdlod.clear_land();
        let at = band.at();
        self.band = Some(band);
        self.tell_of_saves();
        self.people_before = std::mem::replace(&mut self.citizens, true);
        self.show_panel = false;
        self.cam = Some(looking_at(at, BAND_HALF_W_M));
    }

    /// Lets the band go on its way, and founds the first village where it settles.
    fn move_band(&mut self, dt: f32) {
        let (Some(band), Some(world)) = (&mut self.band, &self.world) else {
            return;
        };
        let before = band.at();
        band.advance(dt);
        if let Some(cam) = self.cam.as_mut().filter(|_| band.leads()) {
            let moved = band.at() - before;
            cam.target += glam::DVec3::new(moved.x, 0.0, moved.y);
        }
        let cell_m = ScaleConfig::default().cell_m;
        let at = band.at();
        let here = borders::smooth_parcel(world, cell_m as f32, at.x as f32, at.y as f32);
        if let Some(p) = band.new_parcel(here.map(|p| p.0)) {
            band.learn(p, resources::of_parcel(world, p));
        }
        if let Some(at) = band.wants_trial() {
            let (place, why, ratings) = self.cdlod.try_settling(world, at);
            let spot = place.map(|place| Spot {
                wooded: crate::town::trees_round(&world.terrain, cell_m, place.hearth),
                has: place
                    .parcel
                    .map_or_else(Default::default, |p| resources::of_parcel(world, p)),
                place,
            });
            band.tried(spot, why, ratings);
        }
        self.cdlod.walkers = band.people();
    }

    /// Has the renderer cover the land that the player has not seen, and shows the scouts.
    fn uncover(&mut self) {
        let Some(world) = &self.world else { return };
        if let Some(town) = &mut self.town {
            if town.wants_wilds() {
                let cell_m = ScaleConfig::default().cell_m;
                let land = walk::Land::new(&world.terrain, cell_m, self.cdlod.drawn_rivers());
                town.set_wilds(Wilds::of(world, cell_m, land));
            }
            self.cdlod.walkers = town.scouts_seen();
        }
        let known = self.town.as_ref().and_then(TownPlay::known).or(self.band.as_ref().and_then(BandPlay::seen));
        self.cdlod.set_seen(known.map(|k| (k.cells(), k.size())));
    }

    fn settle_band(&mut self, ctx: &egui::Context) {
        let Some(world) = &self.world else { return };
        let Some(first) = self.cdlod.settle_tried(world) else {
            return;
        };
        let Some(band) = self.band.take() else { return };
        self.cdlod.walkers.clear();
        let cell_m = ScaleConfig::default().cell_m;
        let trees = |at| crate::town::trees_round(&world.terrain, cell_m, at);
        let has = first
            .parcel
            .map_or_else(Default::default, |p| resources::of_parcel(world, p));
        let climate = first.parcel.map_or_else(Climate::default, |p| Climate::of_parcel(world, p));
        let mut town = TownPlay::settled_by(band.band(), self.request.seed, first, has, trees);
        town.set_climate(climate);
        self.wild = true;
        let at = town.home();
        self.play_town(ctx, town, band.seen().cloned());
        self.cam = Some(looking_at(at, view::HOME_HALF_W_M));
    }

    /// Opens the railway builder: no auto lines, empty network.
    fn found_rail(&mut self) {
        self.start_rail = false;
        if self.town.is_some() {
            return;
        }
        let preset = world::PRESETS[self.request.preset].to_string();
        self.rail = Some(RailPlay::new(preset, self.request.seed, self.request.size));
        self.show_panel = true;
    }

    fn end_rail(&mut self) {
        self.rail = None;
        self.cdlod.leave_builder();
        self.cdlod_loaded = false;
        self.cdlod.reset();
    }

    /// Founds the village that was laid out, if there is one, with the road to it.
    fn found_laid(&mut self, laid: Option<(cdlod::PlayedVillage, Vec<glam::DVec2>)>) {
        let (Some(town), Some(world), Some((village, road))) = (&mut self.town, &self.world, laid) else { return };
        let cell_m = ScaleConfig::default().cell_m;
        let trees = |at| crate::town::trees_round(&world.terrain, cell_m, at);
        let has = village
            .parcel
            .map_or_else(Default::default, |p| resources::of_parcel(world, p));
        let climate = village
            .parcel
            .map_or_else(Climate::default, |p| Climate::of_parcel(world, p));
        let goes_there =
            town.founded(self.request.seed, village, road, has, climate, trees);
        if let Some(cam) = self.cam.as_mut().filter(|_| goes_there) {
            cam.half_m = view::HOME_HALF_W_M;
        }
    }

    /// Looks for places where the demo could found a village, a little each frame, and founds
    /// one where the player says.
    fn found_more(&mut self) {
        let (Some(town), Some(world)) = (&mut self.town, &self.world) else {
            return;
        };
        let chosen = town.chosen_place();
        if town.is_guest() {
            // The host founds it, and then it is laid out here.
            let planned = chosen.and_then(|c| self.cdlod.planned(if let Chosen::Found(place) = c { Some(place) } else { None }));
            if let Some((hearth, road)) = planned {
                town.wish_village(hearth, road);
            }
        } else {
            let founded = match chosen {
                Some(Chosen::Found(place)) => self.cdlod.found_village(world, place),
                Some(Chosen::Tried) => self.cdlod.found_tried(world),
                None => None,
            };
            self.found_laid(founded);
        }
        let (Some(town), Some(world)) = (&mut self.town, &self.world) else {
            return;
        };
        self.cdlod.claims = town.claims();
        if let Some(hearth) = town.comes_ashore() {
            let village = self.cdlod.village_again(world, false, hearth, None).map(|v| v.0);
            let parcel = village.as_ref().and_then(|v| v.parcel);
            let has = parcel.map_or_else(Default::default, |p| resources::of_parcel(world, p));
            let climate = parcel.map_or_else(Climate::default, |p| Climate::of_parcel(world, p));
            let trees = |at| crate::town::trees_round(&world.terrain, ScaleConfig::default().cell_m, at);
            town.landed(self.request.seed, village, has, climate, trees);
            return;
        }
        if let Some(settlement) = town.wants_parcels() {
            let parcels = self.cdlod.parcels_next_door(world, settlement);
            let mut ratings = self.cdlod.ratings(world, &parcels);
            let across = town.port().map(|dock| self.cdlod.shores_across(world, dock)).unwrap_or_default();
            ratings.extend(across.ratings);
            town.look_in(parcels, ratings);
            town.look_across(across.likely);
            // The parcels next door reach further than a village is usually seen from.
            if let Some(cam) = &mut self.cam {
                cam.half_m = cam.half_m.max(LOOK_HALF_W_M);
            }
            return;
        }
        if let Some(settlement) = town.scout_wants_parcels() {
            town.scout_in(self.cdlod.parcels_next_door(world, settlement));
            return;
        }
        // What the player points at comes before looking for more.
        let spot = |place: cdlod::VillagePlace| {
            let wooded = crate::town::trees_round(
                &world.terrain,
                ScaleConfig::default().cell_m,
                place.hearth,
            );
            let has = place
                .parcel
                .map_or_else(Default::default, |p| resources::of_parcel(world, p));
            Spot { place, has, wooded }
        };
        if let Some(at) = town.wants_trial() {
            let (place, why) = self.cdlod.try_village(world, at);
            town.tried(at, place.map(spot), why);
        } else if let Some(settlement) = town.wants_road() {
            match self.cdlod.try_way(world, settlement, town.port()) {
                Some(cdlod::WayThere::Boat(p)) => town.passage_tried(p),
                Some(cdlod::WayThere::Road(m)) => town.road_tried(Some(m)),
                None => town.road_tried(None),
            }
        } else if let Some((settlement, parcel)) = town.next_parcel() {
            match self.cdlod.village_place(world, settlement, parcel) {
                Looked::More => {}
                Looked::Found(place) => town.add_spot(spot(place)),
                Looked::Done => town.parcel_done(),
            }
        } else if let Some((dock, at)) = town.next_shore() {
            town.shore_tried(self.cdlod.sails_to(world, dock, at));
        }
    }

    /// Passes on what is done in a shared game: to the guests, or from the host.
    fn share_town(&mut self, ctx: &egui::Context) {
        match self.client.role {
            Role::Host => self.tell_guests(),
            Role::Guest { .. } => self.follow_host(ctx),
            Role::Offline | Role::Waiting => {
                if let Some(town) = self.town.as_mut().filter(|t| t.is_shared()) {
                    self.go_on_alone |= town.is_guest();
                    town.play_alone();
                }
            }
        }
        if std::mem::take(&mut self.go_on_alone) {
            // It is this player's own game from here on, and kept like one.
            self.saves.begin();
            self.tell_of_saves();
            self.notes.push("This copy of the game goes on here, for you alone".into());
        }
    }

    fn tell_guests(&mut self) {
        let Some(town) = &mut self.town else { return self.client.close_game() };
        if !town.is_shared() {
            self.client.close_game();
            town.host();
        }
        while let Some((peer, seat, wish)) = self.client.wishes.pop_front() {
            let Some(town) = &mut self.town else { return };
            let granted = town.grant(seat, wish);
            let Ok(Some(wanted)) = granted else {
                if let Err(why) = granted {
                    self.client.refuse(peer, why);
                }
                continue;
            };
            let Some(world) = &self.world else { return };
            let laid = self.cdlod.village_again(world, false, wanted.hearth, Some((wanted.settlement, &wanted.road)));
            if laid.is_none() {
                let why = town.no_room_for_guest();
                self.client.refuse(peer, why);
            } else {
                self.found_laid(laid);
            }
        }
        let (Some(town), Some(spec)) = (&mut self.town, &self.spec) else { return };
        let road = |settlement| self.cdlod.road_plan(settlement);
        for deed in town.deeds(road) {
            self.client.tell_all(deed);
        }
        if self.client.wants_game() {
            let save = town.save(spec.clone(), self.wild, road).without_cards();
            self.client.give_game(&save.text(), &town.clock_for_guest());
        }
    }

    fn follow_host(&mut self, ctx: &egui::Context) {
        (self.start_town, self.start_band, self.start_rail) = (false, false, false);
        if let Some(text) = self.client.arrived.take() {
            if self.town.is_some() || self.band.is_some() {
                self.end_town();
            }
            self.resume = None;
            match Save::read(&text) {
                Ok(save) => self.joins = Some(Box::new(save)),
                Err(why) => self.notes.push(format!("The host's game did not open. {why}")),
            }
        }
        if !self.cdlod_loaded || self.pending.is_some() {
            return;
        }
        if let Some(save) = self.joins.take() {
            self.wild = save.wild;
            let seat = self.client.my_seat.unwrap_or(1);
            let Some(town) = self.lay_out(*save, Some(seat)) else {
                self.notes.push("The host's game has no room in the world as it is made here".into());
                self.cdlod.reset();
                self.cdlod_loaded = false;
                return;
            };
            let at = town.home();
            self.people_before = std::mem::replace(&mut self.citizens, true);
            self.at_once = true;
            log::info!("net: opened the host's game, on day {}", town.day());
            self.open_town(ctx, town);
            self.cam = Some(looking_at(at, view::HOME_HALF_W_M));
        }
        let Some(town) = self.town.as_mut().filter(|t| t.is_guest()) else {
            // There is no game for them, or it did not open.
            return self.client.deeds.clear();
        };
        let Some(world) = &self.world else { return };
        for wish in town.wishes() {
            self.client.want(wish);
        }
        if let Some(why) = self.client.refused.take() {
            town.was_refused(why);
        }
        while let Some(deed) = self.client.deeds.pop_front() {
            let laid = town.needs_laid(&deed).and_then(|(hearth, from)| self.cdlod.village_again(world, false, hearth, from));
            let laid = laid.map(|(village, road)| {
                let climate = village.parcel.map_or_else(Climate::default, |p| Climate::of_parcel(world, p));
                LaidOut { village, road, climate }
            });
            if town.follow(deed, laid) && let Some(cam) = &mut self.cam {
                cam.half_m = view::HOME_HALF_W_M;
            }
        }
        if let Some(day) = town.strayed().filter(|_| !matches!(self.client.sync, Sync::Diverged { .. })) {
            log::warn!("net: not like the host's game since day {day}");
            self.client.sync = Sync::Diverged { seq: day };
            self.notes.push(format!("This copy of the game is not like the host's since day {day}. Leave the room and join again"));
        }
        if std::mem::take(&mut self.client.closed) {
            town.play_alone();
            self.go_on_alone = true;
        }
    }

    /// Ends the demo: the world's own villages come back.
    fn end_town(&mut self) {
        self.town = None;
        self.band = None;
        self.citizens = self.people_before;
        self.cdlod.reset();
        self.cdlod_loaded = false;
        self.show_panel = true;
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

    /// Whether games begin here: the player is alone, or hosts.
    fn leads(&self) -> bool {
        self.net.is_none() || self.client.role == Role::Host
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
            #[cfg(target_arch = "wasm32")]
            crate::page::stage("Generating the world…");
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
            Err(e) => {
                self.status = format!("Error: {e}");
                // Let the player see it, and try another world.
                #[cfg(target_arch = "wasm32")]
                if std::mem::take(&mut self.page_waits) {
                    crate::page::ready();
                }
            }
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
                        self.request.seed = random_seed() % 1_000_000;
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

        let playing = self.town.is_some() || self.band.is_some();
        let building = self.rail.is_some();
        // Whoever hosts begins the game for all.
        let can_play = !playing && !building && self.leads() && self.pending.is_none();
        if can_play && self.resume.is_none() && self.unread.is_none() && self.saves.has_game {
            self.go_on = ui.button("Go on with your game").on_hover_text("From where it was last saved").clicked();
        }
        let play = ui.add_enabled(can_play, egui::Button::new("Play the village demo"));
        if play
            .on_hover_text("Give people jobs and build up the first village (ADR 0032)")
            .clicked()
        {
            self.start_town = true;
        }
        let wander = ui.add_enabled(can_play, egui::Button::new("Start as a band"));
        if wander
            .on_hover_text("Wander with a few people, and choose where to settle (ADR 0027)")
            .clicked()
        {
            self.start_band = true;
        }
        ui.add_enabled(can_play, egui::Checkbox::new(&mut self.unknown, "Unknown land"))
            .on_hover_text("A new game shows only the land near the first village. Scouts find the rest");
        let can_build = !playing && !building && self.net.is_none() && self.pending.is_none();
        let build = ui.add_enabled(can_build, egui::Button::new("Build railways"));
        if build
            .on_hover_text("Place stations and lay track. Auto railways stay off in this mode.")
            .clicked()
        {
            self.start_rail = true;
        }

        if let Some(town) = &mut self.town {
            town.try_ambitions(ui);
        }

        ui.add_enabled_ui(!playing, |ui| self.multiplayer(ui));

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

        egui::CollapsingHeader::new("View")
            .default_open(false)
            .show(ui, |ui| {
                ui.add_enabled_ui(self.rail.is_none(), |ui| {
                    ui.checkbox(&mut self.railways, "Railways")
                        .on_hover_text("Lines between the villages, with trains: a stand-in for the industrial age");
                });
                ui.checkbox(&mut self.citizens, "People")
                    .on_hover_text("Roads between the villages, and people on them, in the villages and on the platforms");
                ui.checkbox(&mut self.birds, "Birds")
                    .on_hover_text("Birds over the land, each kind where it belongs, and leaves and butterflies close to");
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
                ui.add(egui::Slider::new(&mut self.pixel_size, 1..=3).text("Pixel size"))
                    .on_hover_text("Screen pixels per drawn pixel: 2 draws a quarter as many, which is much faster on a dense (Retina, 4K) screen");
                ui.horizontal(|ui| {
                    ui.label("Frame cap");
                    for fps in pacing::CAPS {
                        if ui.selectable_value(&mut self.fps, fps, format!("{fps:.0} fps")).changed() {
                            self.pacing = Pacing::new(fps);
                        }
                    }
                })
                .response
                .on_hover_text("The most frames drawn a second: 60 spares the battery on a faster screen");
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
                        .view_dump(
                            "app",
                            self.game.as_ref(),
                            Some(app),
                            Some((&rgba, size, Some(png.clone()))),
                        )
                        .ok_or("no frame drawn yet")?;
                    let path = dir.join(format!("view-{stamp}.view.json"));
                    view_dump::write_dump(&path, &d)?;
                    Ok(path)
                });
            match res {
                Ok(path) => {
                    log::info!("view dump: {}", path.display());
                    self.notes
                        .push(format!("View dumped to {}", path.display()));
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
                    self.notes
                        .push("View dump copied to the clipboard (and the console)".into());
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
    fn view(
        &mut self,
        ui: &mut egui::Ui,
        rs: &eframe::egui_wgpu::RenderState,
        began: web_time::Instant,
    ) {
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
        if self.start_band && self.cdlod_loaded && self.leads() {
            self.start_town = false;
            self.found_band();
        }
        if self.start_town && self.cdlod_loaded && self.leads() {
            self.found_town(ui.ctx());
        }
        self.move_band(ui.input(|i| i.unstable_dt));
        self.uncover();
        if self.start_rail && self.cdlod_loaded && self.net.is_none() && self.town.is_none() && self.band.is_none() {
            self.found_rail();
        }
        // Before the day goes on: what was there when the player chose is then still there.
        self.found_more();
        if let Some(town) = &mut self.town {
            let before = town.follows();
            town.advance(ui.input(|i| i.unstable_dt));
            // The camera keeps up with the scouts picked.
            if let (Some(cam), Some(a), Some(b)) = (&mut self.cam, before, town.follows()) {
                cam.target += glam::DVec3::new(b.x - a.x, 0.0, b.y - a.y);
            }
            for (settlement, parcel, state) in town.changes() {
                self.cdlod.set_parcel(settlement, parcel, state);
            }
            if std::mem::take(&mut self.at_once) {
                self.cdlod.settle_villages();
            }
            for (settlement, folk) in town.new_folk() {
                self.cdlod.set_folk(settlement, folk);
            }
        }
        if let Some(town) = &self.town {
            self.cdlod.set_cart_roads(&town.cart_roads());
        }
        self.cdlod.season = match &self.town {
            Some(town) => town.season(),
            // They settle on the first day of a spring.
            None if self.band.is_some() => Season::of_day(0, sim::town::SEASON_DAYS),
            None => Season::from_env(),
        };
        self.cdlod.people_s = self
            .town
            .as_ref()
            .map(TownPlay::people_s)
            .or(self.band.as_ref().map(BandPlay::people_s));
        if let Some(world) = &self.world {
            let out = self.town.as_ref().map(TownPlay::boats).unwrap_or_default();
            self.cdlod.set_boats(world, &out);
            let ferries = self.town.as_ref().map(TownPlay::ferries).unwrap_or_default();
            self.cdlod.set_ferries(world, &ferries);
        }
        if let Some(town) = &mut self.town {
            town.at_sea = self.cdlod.goods_at_sea();
            town.courses = self.cdlod.boat_courses();
        }
        self.cdlod.goods = self.town.as_ref().map(TownPlay::goods).unwrap_or_default();
        self.cdlod.merchants = self
            .town
            .as_ref()
            .map(TownPlay::merchants)
            .unwrap_or_default();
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
        // (`stable_dt` is a fixed guess after any frame that was waited for.)
        let dt = ui.input(|i| i.unstable_dt).clamp(0.0, 0.1);
        // World pixels per point: each is a square of `pixel_size` screen pixels.
        let ppp = ui.ctx().pixels_per_point() / self.pixel_size as f32;
        let response = ui.interact(
            avail,
            ui.scope_id().with("view"),
            egui::Sense::click_and_drag(),
        );
        let screen = [
            (avail.width() * ppp - 0.01).ceil().max(1.0) as u32,
            (avail.height() * ppp - 0.01).ceil().max(1.0) as u32,
        ];
        // Metres per screen pixel: `half_m` is half the picture's width, so a drag keeps the
        // ground under the pointer.
        let m_px = 2.0 * cam.half_m / screen[0] as f32;
        if response.dragged_by(egui::PointerButton::Primary)
            && !self.rail.as_ref().is_some_and(RailPlay::dragging)
            && !self.band.as_ref().is_some_and(|b| b.holds() || b.can_hold())
            && !self.town.as_ref().is_some_and(|t| t.holds_scouts() || t.can_hold_scouts())
        {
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
                home |= i.key_pressed(egui::Key::R);
                self.grow_key |= i.key_pressed(egui::Key::G);
                self.dump_view |= i.key_pressed(egui::Key::F9);
                if i.key_pressed(egui::Key::Tab) {
                    self.show_panel = !self.show_panel;
                }
                if let Some(town) = &mut self.town {
                    town.keys(i);
                }
                if let Some(band) = &mut self.band {
                    band.keys(i);
                }
                if let Some(rail) = &mut self.rail {
                    let towns = self.cdlod.settlements().to_vec();
                    rail.keys(i, world, ScaleConfig::default().cell_m, &towns);
                }
            });
        }
        // Turning to a village goes there, and so does asking for home.
        let to = match &mut self.town {
            Some(town) => town.take_view().or(home.then(|| town.home())),
            None => {
                if home {
                    *cam = match &self.band {
                        Some(band) => looking_at(band.at(), cam.half_m),
                        None => home_camera(world),
                    };
                }
                None
            }
        };
        if let Some(at) = to {
            // Close enough to be in the town, if it was seen from far off.
            let half_m = if f64::from(cam.half_m) > FAR_M {
                view::HOME_HALF_W_M
            } else {
                cam.half_m
            };
            *cam = Camera {
                half_m,
                ..Camera::looking_at(glam::DVec3::new(at.x, 0.0, at.y))
            };
            // In the middle of what the ledger leaves to be seen.
            if let Some(town) = &self.town {
                cam.pan_pixels(
                    -town.covers(ui.ctx()) * 0.5 * ppp,
                    0.0,
                    2.0 * cam.half_m / screen[0] as f32,
                );
            }
        }
        // The cell under the pointer.
        let cell_m = ScaleConfig::default().cell_m;
        let aspect = screen[0] as f32 / screen[1].max(1) as f32;
        let seen_half_m = self.cdlod.seen_half_m();
        if let Some(m) = seen_half_m {
            cam.stay_near(m, aspect);
        }
        cam.settle(dt, self.cdlod.world_size_m(), |x, z| {
            view::ground_m(world, cell_m, x, z)
        });
        if let Some(town) = &mut self.town {
            if town.wants_survey() {
                town.set_survey(Survey::of(world, cell_m, self.cdlod.drawn_rivers()));
            }
            town.colour_view(ui.ctx());
            if let Some((at, half_m)) = town.take_wide_view() {
                (cam.target.x, cam.target.z) = (at.x, at.y);
                cam.half_m = half_m as f32;
            }
            if town.take_view_opened() {
                cam.half_m = cam.half_m.max(LOOK_HALF_W_M);
            }
            if let Some(m) = seen_half_m {
                cam.stay_near(m, aspect);
            }
            let ground = |x, y| {
                let hit = cam.pick(screen, [x, y], |x, z| view::ground_m(world, cell_m, x, z));
                glam::DVec2::new(hit.x, hit.z)
            };
            let (w, h) = (screen[0] as f32, screen[1] as f32);
            // The ledger hides a part of the view.
            let seen = w - town.covers(ui.ctx()) * ppp;
            town.look_at(crate::town::View {
                middle: ground(seen * 0.5, h * 0.5),
                half_m: f64::from(cam.half_m),
                corners: [
                    ground(0.0, 0.0),
                    ground(w, 0.0),
                    ground(w, h),
                    ground(0.0, h),
                ],
            });
            let parcel = town
                .over_land()
                .and_then(|at| self.cdlod.parcel_at(world, at));
            match parcel {
                Some(parcel) if town.knows_land(parcel) => {}
                Some(parcel) => {
                    let (own, beside) = self.cdlod.settlements_by(world, parcel);
                    town.set_land(Some(Land {
                        parcel,
                        has: resources::of_parcel(world, parcel),
                        climate: Climate::of_parcel(world, parcel),
                        town: own,
                        beside,
                    }));
                }
                None => town.set_land(None),
            }
        }
        // A finger is gone from the screen by the time that its tap counts as a click.
        let tapped = response.interact_pointer_pos().filter(|_| response.clicked());
        let hit = tapped.or(response.hover_pos()).map(|p| {
            let at = (p - avail.min) * ppp;
            cam.pick(screen, [at.x, at.y], |x, z| {
                // A band is seen from close by, where people stand on the ground as drawn.
                let on_foot = self.band.is_some() || self.town.as_ref().is_some_and(|t| t.known().is_some());
                let drawn = on_foot.then_some(()).and_then(|()| self.cdlod.drawn_ground_m(glam::DVec2::new(x, z)));
                drawn.unwrap_or_else(|| view::ground_m(world, cell_m, x, z))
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
        if let Some(town) = &mut self.town {
            // The village is played on its own plots; regions wait.
            self.hover_parcel = None;
            self.grow_key = false;
            let ground = hit.map(|h| glam::DVec2::new(h.x, h.z));
            let to_screen = |p: glam::DVec2| {
                let y = self.cdlod.drawn_ground_m(p).unwrap_or_else(|| view::ground_m(world, cell_m, p.x, p.y));
                let [x, y] = cam.project(screen, glam::DVec3::new(p.x, y, p.y));
                avail.min + egui::vec2(x, y) / ppp
            };
            let (then, down) = ui.input(|i| (i.modifiers.shift, i.pointer.primary_down()));
            let pressed = down && !ui.input(|i| i.pointer.primary_pressed());
            let theirs = town.point_scouts(tapped.or(response.hover_pos()).zip(ground), then, pressed, to_screen);
            town.point_at(ground.filter(|_| !theirs));
            if response.drag_started_by(egui::PointerButton::Primary) {
                town.hold_scouts();
            }
            if response.drag_stopped_by(egui::PointerButton::Primary) {
                town.let_scouts_go();
            }
            if response.clicked() {
                if !ground.is_some_and(|at| town.click_scouts(at, then)) {
                    town.click();
                }
            } else if response.secondary_clicked() && !town.click_scouts_away() {
                town.put_tool_away();
            }
        } else if let Some(band) = &mut self.band {
            self.hover_parcel = None;
            self.grow_key = false;
            let to_screen = |p: glam::DVec2| {
                let y = self.cdlod.drawn_ground_m(p).unwrap_or_else(|| view::ground_m(world, cell_m, p.x, p.y));
                let [x, y] = cam.project(screen, glam::DVec3::new(p.x, y, p.y));
                avail.min + egui::vec2(x, y) / ppp
            };
            let (then, down) = ui.input(|i| (i.modifiers.shift, i.pointer.primary_down()));
            let ground = hit.map(|h| glam::DVec2::new(h.x, h.z));
            // (A finger points at nothing before it is down.)
            let pressed = down && !ui.input(|i| i.pointer.primary_pressed());
            band.point_at(tapped.or(response.hover_pos()).zip(ground), then, pressed, to_screen);
            if response.drag_started_by(egui::PointerButton::Primary) {
                band.hold();
            }
            if response.drag_stopped_by(egui::PointerButton::Primary) {
                band.let_go();
            }
            if response.clicked()
                && let Some(at) = ground
            {
                band.click(at, then);
            } else if response.secondary_clicked() {
                band.click_away();
            }
        } else if self.rail.is_some() {
            self.hover_parcel = None;
            self.grow_key = false;
            if let Some(rail) = &mut self.rail {
                rail.point_at(hit.map(|h| glam::DVec2::new(h.x, h.z)));
                if response.drag_started_by(egui::PointerButton::Primary) {
                    rail.drag_start();
                }
                if response.drag_stopped_by(egui::PointerButton::Primary) {
                    rail.drag_stop();
                }
                if response.clicked() {
                    let towns = self.cdlod.settlements().to_vec();
                    rail.click(world, cell_m, &towns);
                } else if response.secondary_clicked() {
                    if !rail.undo_draft() {
                        rail.put_tool_away();
                    }
                }
            }
            if self.rail.as_ref().is_some_and(|r| r.dirty) {
                let towns = self.cdlod.settlements().to_vec();
                let bake = self.rail.as_ref().unwrap().bake(world, cell_m, &towns);
                self.rail.as_mut().unwrap().dirty = false;
                self.cdlod.set_built_railways(
                    &rs.device,
                    &rs.queue,
                    world,
                    bake.paths,
                    bake.stations,
                    bake.overrides,
                    bake.pads,
                );
            }
            if let Some(rail) = &self.rail {
                let towns = self.cdlod.settlements().to_vec();
                self.cdlod.set_rail_preview(
                    &rs.device,
                    rail.preview(world, cell_m),
                    rail.track_preview(world, cell_m, &towns),
                );
            }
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
        let views_parcels = self.town.as_ref().is_some_and(TownPlay::views_parcels);
        let game = match &mut self.town {
            Some(town) => self
                .world
                .as_ref()
                .and_then(|w| town.land(w, cell_m as f32)),
            None => self
                .game
                .as_ref()
                .filter(|_| self.band.is_none() && self.rail.is_none())
                .map(|g| (g, self.selected)),
        };
        let (game, selected) = (game.map(|g| g.0), game.and_then(|g| g.1));
        self.cdlod.set_borders(
            &rs.queue,
            game,
            selected,
            hover,
            self.show_parcels || views_parcels,
        );
        let Some(cam) = self.cam else { return };

        if self.cdlod.is_loaded() {
            self.cdlod.citizens_on = self.citizens;
            self.cdlod.birds_on = self.birds;
            if let Some(w) = &self.world {
                if self.rail.is_none() {
                    self.cdlod
                        .set_railways(&rs.device, &rs.queue, w, self.railways);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            let drawing = web_time::Instant::now();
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
            #[cfg(target_arch = "wasm32")]
            if self.page_waits {
                crate::page::stage("Preparing the graphics…");
                if self.cdlod.is_settled() {
                    self.page_waits = false;
                    rs.queue.on_submitted_work_done(crate::page::ready);
                }
            }
            if std::mem::take(&mut self.dump_view) {
                self.write_view_dump(ui.ctx(), rs, cam, ppp);
            }
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(p) = &mut self.profile {
                let encode_ms = drawing.elapsed().as_secs_f64() * 1000.0;
                let gpu = self.cdlod.gpu_times(&rs.device, &rs.queue);
                p.drawn(
                    screen,
                    cam.half_m as f32,
                    encode_ms,
                    drawing.elapsed().as_secs_f64() * 1000.0 - encode_ms,
                    gpu,
                );
            }
            if let Some(id) = self.cdlod_texture {
                ui.painter_at(avail).image(
                    id,
                    // (Its last row and column may be cut off, so that every pixel stays square.)
                    egui::Rect::from_min_size(
                        avail.min,
                        egui::vec2(screen[0] as f32, screen[1] as f32) / ppp,
                    ),
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
        }
        if let (Some(town), Some(w)) = (&self.town, &self.world) {
            let to_screen = |p: glam::DVec2| {
                let y = view::ground_m(w, cell_m, p.x, p.y);
                let [x, y] = cam.project(screen, glam::DVec3::new(p.x, y, p.y));
                avail.min + egui::vec2(x, y) / ppp
            };
            let far = f64::from(cam.half_m) > FAR_M;
            let pen = self.style.pen(crate::style::scale(ui.ctx(), self.look));
            let to_ground = |p: egui::Pos2| {
                let at = (p - avail.min) * ppp;
                let hit = cam.pick(screen, [at.x, at.y], |x, z| view::ground_m(w, cell_m, x, z).max(0.0));
                glam::DVec2::new(hit.x, hit.z)
            };
            town.view_overlay(&ui.painter_at(avail), pen, far, to_screen, to_ground);
            town.far_overlay(&ui.painter_at(avail), pen, far, to_screen);
            town.overlay(&ui.painter_at(avail), pen, far, to_screen);
            let on_ground = |p: glam::DVec2| {
                let y = self.cdlod.drawn_ground_m(p).unwrap_or_else(|| view::ground_m(w, cell_m, p.x, p.y));
                let [x, y] = cam.project(screen, glam::DVec3::new(p.x, y, p.y));
                avail.min + egui::vec2(x, y) / ppp
            };
            town.scouts_overlay(&ui.painter_at(avail), pen, on_ground);
        }
        if let (Some(band), Some(w)) = (&self.band, &self.world) {
            let to_screen = |p: glam::DVec2| {
                let y = self.cdlod.drawn_ground_m(p).unwrap_or_else(|| view::ground_m(w, cell_m, p.x, p.y));
                let [x, y] = cam.project(screen, glam::DVec3::new(p.x, y, p.y));
                avail.min + egui::vec2(x, y) / ppp
            };
            band.overlay(&ui.painter_at(avail), self.style.pen(1.0), to_screen);
        }
        if let (Some(rail), Some(w), Some(cam)) = (&self.rail, &self.world, self.cam) {
            let to_screen = |p: glam::DVec2| {
                let y = view::ground_m(w, cell_m, p.x, p.y);
                let [x, y] = cam.project(screen, glam::DVec3::new(p.x, y, p.y));
                avail.min + egui::vec2(x, y) / ppp
            };
            rail.overlay(
                &ui.painter_at(avail),
                to_screen,
                w,
                cell_m,
                self.cdlod.settlements(),
            );
        }
        if self.hover.is_some() && self.town.is_none() && self.band.is_none() {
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
        let refresh_hz = ui.input(|i| i.viewport().monitor_refresh_rate);
        ui.ctx()
            .request_repaint_after(self.pacing.wait(began, refresh_hz));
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
    /// Only the look is kept from one visit to the next, not where windows were.
    fn persist_egui_memory(&self) -> bool {
        false
    }

    /// Also called when the page is left or covered.
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.keep(storage);
    }

    fn auto_save_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(5)
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let Some(rs) = frame.wgpu_render_state().cloned() else {
            return;
        };
        let began = web_time::Instant::now();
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
        self.share_town(ui.ctx());
        if self.pending.is_some() {
            ui.ctx().request_repaint();
        }

        let ctx = ui.ctx().clone();
        let look = self.look;
        if self.show_panel {
            // Clear of the clock while the demo is played, where it can be dragged by itself.
            let (id, top) = match &self.town {
                Some(_) => ("World beside the village", 80.0),
                None => ("World", 12.0),
            };
            egui::Window::new("World")
                .id(egui::Id::unique(id))
                .default_pos([12.0, top])
                .default_width(260.0)
                .resizable(false)
                .collapsible(true)
                .title_bar(false)
                .show(&ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(ctx.content_rect().height() - 80.0)
                        .show(ui, |ui| {
                            self.controls(ui);
                            if let Some(rail) = &mut self.rail {
                                ui.separator();
                                rail.show(ui);
                            }
                        });
                });
        } else if self.town.is_none() && self.band.is_none() {
            egui::Area::new(ui.scope_id().with("menu button"))
                .fixed_pos([12.0, 12.0])
                .show(&ctx, |ui| {
                    if ui.button("☰ World").clicked() {
                        self.show_panel = true;
                    }
                });
        }
        let asks = self
            .town
            .as_mut()
            .map(|t| t.show(&ctx, &self.style, &mut self.look))
            .unwrap_or_default();
        if self.town.is_none() {
            self.style.put_on(&ctx, self.look, Dress::Plain);
        }
        let (pen, tempo) = (self.style.pen(1.0), self.look.tempo);
        let band::Asks { settle, end } = self
            .band
            .as_mut()
            .map(|b| b.show(&ctx, pen, tempo))
            .unwrap_or_default();
        if settle {
            self.settle_band(&ctx);
        }
        if end {
            if let Some(storage) = frame.storage_mut() {
                self.keep(storage);
            }
            self.end_town();
        }
        if self.look != look && let Some(storage) = frame.storage_mut() {
            self.look.save(storage);
        }
        if asks.tools {
            self.show_panel = !self.show_panel;
        }
        if asks.end || asks.anew || asks.back {
            if let Some(storage) = frame.storage_mut() {
                self.keep(storage);
                if asks.back {
                    self.saves.swap(storage);
                }
            }
            self.end_town();
        }
        if asks.anew {
            self.start_anew();
        }
        if (asks.back || std::mem::take(&mut self.go_on)) && let Some(storage) = frame.storage_mut() {
            self.open_stored(storage);
        }
        self.unread_card(&ctx, frame.storage_mut());
        if self.rail.as_mut().is_some_and(RailPlay::wants_leave) {
            self.end_rail();
        }
        // On a computer the demo has the corners, and no use for it but with the tools.
        let covered = self.town.as_ref().map_or(0.0, |t| t.covers(&ctx));
        let in_corners = self.town.is_some() && covered == 0.0;
        let (corner, x) = if in_corners {
            (egui::Align2::CENTER_BOTTOM, 0.0)
        } else {
            (egui::Align2::RIGHT_BOTTOM, -covered - 12.0)
        };
        if !in_corners || self.show_panel || self.pending.is_some() {
            egui::Area::new(ui.scope_id().with("status"))
                .anchor(corner, [x, -10.0])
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
        }
        let ready = self.resume.is_some() && self.cdlod_loaded && self.pending.is_none() && self.leads();
        if ready && let Some(storage) = frame.storage_mut() {
            self.resume_town(&ctx, storage);
        }
        egui::CentralPanel::no_frame().show(ui, |ui| self.view(ui, &rs, began));
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(p) = &mut self.profile {
            p.frame(began.elapsed().as_secs_f64() * 1000.0);
        }
    }
}

/// Half the width of the view (m) that a band starts in: wide enough to see where to go.
const BAND_HALF_W_M: f32 = 900.0;
/// A band starts where it can get to this much land on foot (square km), if there is such a place.
const ROAM_KM2: f64 = 20.0;

fn looking_at(at: glam::DVec2, half_m: f32) -> Camera {
    Camera {
        half_m,
        ..Camera::looking_at(glam::DVec3::new(at.x, 0.0, at.y))
    }
}

/// Half the width of the view (m) to look for a place for a new village in, or at a view of the map.
const LOOK_HALF_W_M: f32 = 2_200.0;

/// The camera a world opens on: its first settlement, close up.
fn home_camera(w: &World) -> Camera {
    Camera::looking_at(cdlod::pick_focus_site(w, &ScaleConfig::default(), "start"))
}
