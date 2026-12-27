//! The application: the main menu, the game being played, and the tools for looking at worlds.

use eframe::egui;
use eframe::egui_wgpu::wgpu;

use crate::band::{self, BandPlay};
use crate::cdlod::borders::{self, HoverKind};
use crate::cdlod::config::ScaleConfig;
use crate::cdlod::season::Season;
use crate::cdlod::weather::Weather;
use crate::climate::Climate;
use crate::cdlod::{self, CdlodRenderer, Looked};
use crate::menu::{self, Menu};
use crate::net::client::{Client, Ctx, Phase, Role, Sync, Welcomed, Who, WorldSpec};
use crate::net::driver::{self, NetEvent, NetHandle};
use crate::pacing::{self, Pacing};
#[cfg(not(target_arch = "wasm32"))]
use crate::profile;
use crate::rail::RailPlay;
use crate::regions;
use crate::resources;
use crate::starts;
use crate::saves::Saves;
use crate::style::{Dress, Look, Style};
use crate::town::save::Save;
use crate::town::scouts::Wilds;
use crate::town::players::{self, Company, Known as Player, Others};
use crate::town::together::{Hello, Settled, With, Word};
use crate::town::{Chosen, FAR_M, Land, Map, Spot, Survey, TownPlay};
use crate::view::{self, Camera};
use crate::walk;
use crate::world::{self, World};
use sim::town::scouts::Known;

#[derive(Debug, Clone, PartialEq)]
pub struct GenRequest {
    pub preset: usize,
    pub seed: u64,
    pub size: usize,
    players: u32,
    shape: world::Shape,
}

impl GenRequest {
    /// The world there is before the player chooses one.
    pub fn first() -> Self {
        Self { preset: 1, seed: 42, size: 1, players: 4, shape: world::Shape::default() }
    }

    /// None if this build does not know such worlds.
    fn of(spec: &WorldSpec) -> Option<Self> {
        let preset = world::PRESETS.iter().position(|p| *p == spec.preset)?;
        Some(Self { preset, seed: spec.seed, size: spec.size, players: spec.players, shape: spec.shape.clone() })
    }

    fn spec(&self) -> WorldSpec {
        WorldSpec { preset: world::PRESETS[self.preset].into(), seed: self.seed, size: self.size, players: self.players, shape: self.shape.clone() }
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
    /// What there is before a game.
    menu: Menu,
    /// The game of the villages, while it is being played (town.rs).
    town: Option<TownPlay>,
    /// Start on the first settlement and not with a band, once the world is drawn: for trying
    /// things out (`?town=1`).
    start_town: bool,
    /// The band that has not settled yet, if the game starts with one (band.rs).
    band: Option<BandPlay>,
    /// Start as a band once the world is drawn.
    start_band: bool,
    /// A new game starts with its land unseen but for what is near.
    unknown: bool,
    /// Where games are kept from one visit to the next.
    saves: Saves,
    /// The game to go on with once its world is drawn.
    resume: Option<Box<Save>>,
    /// Whom this game is shared with, if anybody.
    with: Option<With>,
    /// The others' villages, till the player has one (`TownPlay::of_another`).
    far: Option<TownPlay>,
    /// On the way to somebody's room, or in the lobby there, without a game yet.
    joining: bool,
    /// The player has a lobby open for others.
    hosting: bool,
    /// Ready to set out from somebody else's lobby.
    ready: bool,
    /// What the player is called, and what is made up for their next game with others.
    name: String,
    next_me: String,
    /// Why nobody can join, or be joined, if so.
    no_room: Option<String>,
    /// When to try the room again.
    retry: Option<web_time::Instant>,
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
    /// Connect once there is a game, or a world to join somebody from.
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

/// How long until a room is tried again (s).
const AGAIN_S: u64 = 4;

/// A band that comes later starts at least this far from others, and so far from a village (m).
const APART_M: [f64; 2] = [60.0, 1_250.0];

/// Where the player's name is kept.
const NAME: &str = "player name";

/// Something to know a game by.
fn random_name() -> String {
    driver::Identity::new().id().as_bytes()[..8].iter().map(|b| format!("{b:02x}")).collect()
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

pub fn random_seed() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
}

/// The number of a new world, short enough to pass on. A browser's clock goes by the millisecond,
/// so the last digits of the time are always the same there.
fn another_number(time: u64) -> u64 {
    (time.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) % 1_000_000
}

/// A short random room name, easy to read out to others.
fn random_room() -> String {
    const WORDS: [&str; 16] = [
        "amber", "birch", "cedar", "delta", "ember", "fjord", "grove", "heath", "inlet", "juniper",
        "kestrel", "lagoon", "meadow", "nettle", "orchid", "pine",
    ];
    let id = driver::Identity::new().id();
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
        let mut request = GenRequest::first();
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
        let room = query_param("room");
        if room.is_none() {
            // A link to another world than the game's asks for a new one there.
            let any = ["preset", "seed", "size"].iter().all(|p| query_param(p).is_none()) && (cfg!(target_arch = "wasm32") || !named);
            match saves.stored(cc.storage) {
                Some(Ok(save)) => match GenRequest::of(&save.world) {
                    Some(world) if any || world == request => {
                        request = world;
                        // The menu shows its world, and goes on with it when asked to.
                        if start_town || start_band {
                            resume = Some(Box::new(save));
                        }
                    }
                    _ => {}
                },
                Some(Err(why)) if start_town || start_band => unread = Some(why),
                _ => {}
            }
        } else if let Some(Ok(save)) = saves.stored(cc.storage)
            && let Some(world) = GenRequest::of(&save.world)
            && save.with.as_ref().zip(room.as_ref()).is_some_and(|(w, room)| w.is_by_link_to(room))
        {
            // Somebody who has been there before.
            request = world;
            resume = Some(Box::new(save));
        }
        if resume.is_some() || unread.is_some() || room.is_some() {
            (start_town, start_band) = (false, false);
        }
        let joining = room.is_some() && resume.is_none();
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
            show_panel: asked("rail"),
            cam: None,
            cdlod,
            railways: std::env::var("RAILWAYS").is_ok_and(|v| v != "0"),
            citizens: std::env::var("CITIZENS").map_or(true, |v| v != "0"),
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
            menu: Menu::default(),
            town: None,
            start_town,
            band: None,
            start_band,
            unknown: asked("unknown"),
            saves,
            resume,
            with: None,
            far: None,
            joining,
            hosting: false,
            ready: false,
            name: cc.storage.and_then(|s| s.get_string(NAME)).and_then(|n| players::tidy(&n)).unwrap_or_else(|| players::some_name(random_seed())),
            next_me: random_name(),
            no_room: None,
            retry: None,
            unread,
            wild: !start_town,
            at_once: false,
            rail: None,
            start_rail: asked("rail"),
            spec: None,
            client: Client::new(driver::Identity::new().id()),
            net: None,
            signal_url: query_param("signal").unwrap_or_else(|| DEFAULT_SIGNAL.to_string()),
            auto_connect: room.is_some(),
            room: room.unwrap_or_else(random_room),
            notes: Vec::new(),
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
        (self.town, self.band, self.far) = (None, None, None);
        self.rail = None;
        // A new world opens on its own home, unless the old view is wanted.
        if !keep_camera || self.cam.is_none() {
            self.cam = Some(home_camera(w));
        }
        if let Some(request) = self.spec.as_ref().and_then(GenRequest::of) {
            self.request = request;
        }
    }

    /// Starts on the first settlement, once the renderer has laid it out.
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
        self.citizens = true;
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

    /// Goes on from the first village, once there is a neighbour next door. `known`
    /// is what has been seen of the land, if not all of it is known.
    fn play_town(&mut self, ctx: &egui::Context, mut town: TownPlay, known: Option<Known>) {
        let Some(world) = &self.world else { return };
        town.begin();
        let cell_m = ScaleConfig::default().cell_m;
        let trees = |at| crate::town::trees_round(&world.terrain, cell_m, at);
        let climate_of = |p: Option<u32>| p.map_or_else(Climate::default, |p| Climate::of_parcel(world, p));
        // Neighbours do not take the place where somebody else is about to settle.
        self.cdlod.claims = town.others.bands();
        if let Some((village, road)) = self
            .cdlod
            .neighbour_village(world, town.home_settlement(), sim::town::settled::ROOM as usize)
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
            .overseas_village(world, town.home_settlement(), sim::town::settled::ROOM as usize)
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
        self.with.clone_from(&save.with);
        if let Some(with) = &self.with {
            (self.room, self.signal_url) = (with.room.clone(), with.signal.clone());
            self.auto_connect |= with.open && !with.players.is_empty();
        }
        let others = self.others_of_game();
        if let Some(kept) = save.band() {
            match self.land_for(kept.at()) {
                Some(land) => {
                    self.saves.take_up(storage);
                    let mut band = BandPlay::go_on_with(kept.clone(), land);
                    band.others = others;
                    if self.auto_connect {
                        band.go_on(0);
                    }
                    self.lead_band(band);
                }
                None => self.unread = Some("The band would stand in water in the world as this version makes it".into()),
            }
            return;
        }
        let Some(mut town) = self.lay_out(*save) else {
            self.unread = Some("There is no room for its villages in the world as this version makes it".into());
            // As it was before.
            self.cdlod.reset();
            self.cdlod_loaded = false;
            return;
        };
        self.saves.take_up(storage);
        town.others = others;
        town.names_alone();
        // A game opens paused, but others who play already are not to be held up.
        if self.auto_connect {
            town.go_on_together();
        }
        let at = town.home();
        self.citizens = true;
        self.at_once = true;
        self.open_town(ctx, town);
        self.cam = Some(looking_at(at, view::HOME_HALF_W_M));
    }

    /// Lays out the villages of a saved game, or none if one of them has no room.
    fn lay_out(&mut self, save: Save) -> Option<TownPlay> {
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
        TownPlay::go_on_with(save, laid, |at| crate::town::trees_round(&world.terrain, cell_m, at))
    }

    /// Writes the game being played to where it is kept.
    fn keep(&mut self, storage: &mut dyn eframe::Storage) {
        let Some(spec) = &self.spec else { return };
        let mut save = match (&self.town, &self.band) {
            (Some(town), _) => town.save(spec.clone(), self.wild, |settlement| self.cdlod.road_plan(settlement)),
            (None, Some(band)) => Save::of_band(spec.clone(), band.keep()),
            (None, None) => return,
        };
        save.with.clone_from(&self.with);
        let others = self.town.as_ref().map(|t| &t.others).or(self.band.as_ref().map(|b| &b.others));
        if let (Some(with), Some(others)) = (&mut save.with, others) {
            with.players.clone_from(&others.known);
        }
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

    /// What there is to see when there is no game: the main menu, or what is being waited for.
    fn front(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.town.is_some() || self.band.is_some() || self.unread.is_some() {
            return;
        }
        let in_lobby = self.hosting && !self.start_band || self.joining && self.client.lobby.is_some();
        if self.joining && !in_lobby {
            let text = match &self.no_room {
                _ if self.client.welcomed.is_some() => "You set out together. The world is being made…".into(),
                Some(why) => format!("{why}."),
                None => "Waiting for whoever invited you. Their game has to be open in front of them.".into(),
            };
            if menu::waiting(ctx, &self.style, self.look, "On the way to the others", &text, true) {
                self.leave_room();
            }
            return;
        }
        if self.start_band || self.start_town || self.resume.is_some() {
            menu::waiting(ctx, &self.style, self.look, "One moment", "The world is being made…", false);
            return;
        }
        if !in_lobby && (self.show_panel || self.world.is_none()) {
            return;
        }
        let link = self.invite_link();
        let was_called = self.name.clone();
        let about = menu::About {
            game: self.saves.game.as_deref(),
            before: self.saves.before.as_deref().map(|b| (b, self.saves.before_opens)),
            request: &mut self.request,
            unknown: &mut self.unknown,
            trouble: self.no_room.as_deref(),
            look: &mut self.look,
            name: &mut self.name,
            lobby: in_lobby.then_some(menu::Room { name: &self.room, link: link.as_deref(), lobby: self.client.lobby.as_ref(), me: &self.next_me, is_host: self.hosting }),
        };
        let look = *about.look;
        let ask = self.menu.show(ctx, &self.style, about);
        if self.name != was_called && let Some(storage) = frame.storage_mut() {
            storage.set_string(NAME, self.name.clone());
        }
        if self.look != look && let Some(storage) = frame.storage_mut() {
            self.look.save(storage);
        }
        match ask {
            Some(menu::Ask::GoOn) => {
                if let Some(storage) = frame.storage_mut() {
                    self.open_stored(storage);
                }
            }
            Some(menu::Ask::GoBack) => {
                if let Some(storage) = frame.storage_mut() {
                    self.saves.swap(storage);
                    self.open_stored(storage);
                }
            }
            Some(menu::Ask::Another) => self.request.seed = another_number(random_seed()),
            Some(menu::Ask::New) => {
                self.no_room = None;
                self.start_anew();
            }
            Some(menu::Ask::Open) => {
                self.no_room = None;
                self.request.seed = another_number(random_seed());
                (self.hosting, self.auto_connect) = (true, true);
                (self.room, self.next_me) = (random_room(), random_name());
            }
            Some(menu::Ask::SetOut) => self.start_anew(),
            Some(menu::Ask::Ready(ready)) => self.ready = ready,
            Some(menu::Ask::Leave) => self.leave_room(),
            Some(menu::Ask::Join { room, signal }) => {
                self.room = room;
                if let Some(signal) = signal {
                    self.signal_url = signal;
                }
                self.no_room = None;
                // Who has been there before goes on with their own game.
                let stored = frame.storage().and_then(|s| self.saves.stored(Some(s))).and_then(Result::ok);
                if stored.is_some_and(|s| s.with.is_some_and(|w| w.is_by_link_to(&self.room))) {
                    if let Some(storage) = frame.storage_mut() {
                        self.open_stored(storage);
                    }
                } else {
                    (self.joining, self.ready, self.next_me) = (true, false, random_name());
                }
                self.auto_connect = true;
            }
            Some(menu::Ask::Tools) => self.show_panel = true,
            Some(menu::Ask::Quit) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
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

    /// A new game in the world asked for: everybody starts with a band.
    fn start_anew(&mut self) {
        let there = self.spec.as_ref().and_then(GenRequest::of);
        if there.as_ref() != Some(&self.request) {
            self.pending = Some((self.request.clone(), 2));
        }
        self.start_band = true;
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

    /// Starts with a band where the first settlement would be, on land without any villages. Who
    /// was let in by a host has a start of their own by their seat (starts.rs), so far from each of
    /// `there` (m).
    fn found_band(&mut self, welcomed: Option<Welcomed>, there: &[(glam::DVec2, f64)]) {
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
        let seat = welcomed.as_ref().map_or(0, |w| w.seat);
        let at = best.map(|b| b.1).map(|first| {
            if seat == 0 {
                return first;
            }
            let cell_m = ScaleConfig::default().cell_m as f32;
            let all = resources::of_all(world);
            let all = starts::starts(&land, first, |at| borders::smooth_parcel(world, cell_m, at.x as f32, at.y as f32).map(|p| (p.0, all[p.0 as usize])), |at| self.cdlod.has_room(world, at));
            let at = all[usize::from(seat) % all.len()];
            // Somebody may have come here meanwhile.
            there.iter().find(|(p, apart)| p.distance(at) < *apart).map_or(at, |(p, apart)| beside(&land, *p, *apart))
        });
        let Some(at) = at else {
            self.status = "This world has no place to start".into();
            self.show_panel = true;
            return;
        };
        let mut band = BandPlay::new(at, land);
        if let Some(known) = self.unseen() {
            band.hide_land(known);
        }
        // Nobody is held up by who has just come, and there is no hurry in camp.
        band.go_on(0);
        self.wild = true;
        self.saves.begin();
        let shared = self.hosting || welcomed.is_some();
        let name = players::tidy(&self.name).unwrap_or_else(|| players::some_name(random_seed()));
        self.with = Some(With {
            me: if shared { self.next_me.clone() } else { random_name() },
            name: welcomed.as_ref().map_or(name, |w| w.name.clone()),
            seat,
            players: Vec::new(),
            room: self.room.trim().into(),
            signal: self.signal_url.trim().into(),
            open: shared,
            joined: welcomed.is_some(),
        });
        band.others = self.others_of_game();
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
        self.citizens = true;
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
        self.cdlod.walkers.extend(band.others.people(band.people_s()));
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
            self.cdlod.walkers.extend(town.others.people(town.people_s()));
        }
        let known = self.town.as_ref().and_then(TownPlay::known).or(self.band.as_ref().and_then(BandPlay::seen));
        self.cdlod.set_seen(known.map(|k| (k.cells(), k.size())));
    }

    fn settle_band(&mut self, ctx: &egui::Context) {
        let Some(world) = &self.world else { return };
        // Where others have settled, a road goes there if it can.
        let roots = self.far.as_ref().map(TownPlay::roots).unwrap_or_default();
        let Some((first, road)) = self.cdlod.settle_tried(world, &roots) else {
            if let Some(band) = &mut self.band {
                band.looks_again();
            }
            return;
        };
        let Some(mut band) = self.band.take() else { return };
        self.cdlod.walkers.clear();
        let cell_m = ScaleConfig::default().cell_m;
        let trees = |at| crate::town::trees_round(&world.terrain, cell_m, at);
        let has = first
            .parcel
            .map_or_else(Default::default, |p| resources::of_parcel(world, p));
        let climate = first.parcel.map_or_else(Climate::default, |p| Climate::of_parcel(world, p));
        let lanes = first.lanes.clone();
        let mut town = TownPlay::settled_by(band.band(), self.request.seed, first, has, trees);
        town.set_climate(climate);
        town.plays_with(std::mem::take(&mut band.others));
        if let Some(day) = town.others.day() {
            town.begins_on(day);
        }
        if let Some(far) = self.far.take() {
            town.takes_in(far, lanes, road);
        }
        if town.is_shared() {
            town.go_on_together();
        }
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

    /// Looks for places where the player could found a village, a little each frame, and founds
    /// one where the player says.
    fn found_more(&mut self) {
        let (Some(town), Some(world)) = (&mut self.town, &self.world) else {
            return;
        };
        let founded = match town.chosen_place() {
            Some(Chosen::Found(place)) => self.cdlod.found_village(world, place),
            Some(Chosen::Tried) => self.cdlod.found_tried(world),
            None => None,
        };
        if let Some((village, road)) = founded {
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

    /// Back to the main menu: the world's own villages come back.
    fn end_town(&mut self) {
        self.leave_room();
        (self.town, self.band, self.far, self.with) = (None, None, None, None);
        self.cdlod.reset();
        self.cdlod_loaded = false;
        self.show_panel = false;
        self.menu.page = menu::Page::Main;
        self.room = random_room();
    }

    fn connect(&mut self) {
        let handle = driver::start(
            self.signal_url.trim().to_string(),
            self.room.trim().to_string(),
        );
        self.client = Client::new(handle.me);
        self.net = Some(handle);
        self.retry = None;
        if let Some(with) = &mut self.with {
            (with.open, with.room, with.signal) = (true, self.room.trim().into(), self.signal_url.trim().into());
        }
        self.client.phase = self.phase();
        self.notes
            .push(format!("Connecting to room {}…", self.room.trim()));
    }

    fn disconnect(&mut self) {
        if let Some(net) = self.net.take() {
            for (to, bytes) in self.client.goodbyes() {
                net.send(to, bytes);
            }
            net.leave();
        }
        self.client.go_offline();
        self.notes
            .push("Left the room; the game carries on locally".into());
    }

    /// The player no longer wants to share the game, or to join one.
    fn leave_room(&mut self) {
        if self.net.is_some() {
            self.disconnect();
        }
        (self.joining, self.hosting, self.auto_connect, self.retry, self.no_room) = (false, false, false, None, None);
        if let Some(with) = &mut self.with {
            with.open = false;
        }
    }

    /// Leaves the room for a moment, to try it again.
    fn try_again(&mut self) {
        if self.net.is_some() {
            self.disconnect();
        }
        self.retry = Some(web_time::Instant::now() + std::time::Duration::from_secs(AGAIN_S));
    }

    fn phase(&self) -> Phase {
        match () {
            () if self.town.is_some() || self.band.is_some() => Phase::Game,
            () if self.hosting || self.joining => Phase::Lobby,
            () => Phase::Regions,
        }
    }

    /// The other players of the game that is being opened.
    fn others_of_game(&mut self) -> Others {
        // Games from before there were any have none.
        let name = players::tidy(&self.name).unwrap_or_else(|| players::some_name(random_seed()));
        let with = self.with.get_or_insert_with(|| With { me: random_name(), room: self.room.trim().into(), signal: self.signal_url.trim().into(), ..With::default() });
        if with.name.is_empty() {
            with.name = name;
        }
        Others::of(with.me.clone(), with.name.clone(), with.seat, with.players.clone())
    }

    fn others(&self) -> Option<&Others> {
        self.town.as_ref().map(|t| &t.others).or(self.band.as_ref().map(|b| &b.others))
    }

    fn others_mut(&mut self) -> Option<&mut Others> {
        match (&mut self.town, &mut self.band) {
            (Some(town), _) => Some(&mut town.others),
            (None, band) => band.as_mut().map(|b| &mut b.others),
        }
    }

    /// Several players in one world: meets the others, and passes on what the games tell each other.
    fn share(&mut self) {
        let gone: Vec<mesh::PeerId> = self.others().map(|o| o.peers().into_iter().filter(|p| !self.client.peers.contains(p)).collect()).unwrap_or_default();
        for peer in gone {
            match (&mut self.town, &mut self.band) {
                (Some(town), _) => town.is_left_by(peer),
                (None, Some(band)) => {
                    if let Some(who) = band.others.goes(peer) {
                        band.others.is_news(format!("{} has left", who.name));
                        if let Some(far) = &mut self.far {
                            far.is_away(&who.id);
                        }
                    }
                }
                (None, None) => {}
            }
        }
        if !self.cdlod_loaded || self.pending.is_some() || self.world.is_none() {
            return;
        }
        // The others are to be met before a place is chosen: at least whoever let the player in.
        if self.joining && self.client.welcomed.is_some() {
            let there: Vec<(glam::DVec2, f64)> = self.client.words.iter().filter_map(|(_, w)| if let Word::Hello(h) = w { Some((glam::DVec2::from_array(h.at), h.apart)) } else { None }).collect();
            if !there.is_empty() {
                let welcomed = self.client.welcomed.take();
                (self.joining, self.unknown) = (false, welcomed.as_ref().is_some_and(|w| w.unknown));
                self.found_band(welcomed, &there);
            }
        }
        if self.town.is_none() && self.band.is_none() {
            return;
        }
        self.hosting = false;
        // Who goes on with a game may find that their seat was given to somebody else.
        if let (Some(w), Some(with)) = (self.client.welcomed.take(), &mut self.with) {
            (with.seat, with.name) = (w.seat, w.name.clone());
            if let Some(others) = self.others_mut() {
                (others.seat, others.name) = (w.seat, w.name);
            }
        }
        if self.client.phase == Phase::Game && matches!(self.client.role, Role::Host | Role::Guest { .. }) {
            self.meet_and_talk();
        }
        let company = match (self.net.is_some() || self.retry.is_some(), &self.no_room) {
            (true, _) => Company::Open { room: self.room.trim().into(), link: self.invite_link() },
            (false, Some(why)) => Company::Failed(why.clone()),
            (false, None) => Company::Alone,
        };
        if let Some(others) = self.others_mut() {
            others.company = company;
        }
    }

    fn meet_and_talk(&mut self) {
        let (at, apart) = match (&self.town, &self.band) {
            (None, Some(band)) => (band.at(), APART_M[0]),
            (town, _) => (town.as_ref().map(TownPlay::home).unwrap_or_default(), APART_M[1]),
        };
        let there: Vec<mesh::PeerId> = self.client.peers.iter().copied().collect();
        if let Some(others) = self.others_mut() {
            for peer in there.into_iter().filter(|p| !others.has(p)).collect::<Vec<_>>() {
                let hello = Hello { id: others.me.clone(), name: others.name.clone(), seat: others.seat, at: at.to_array(), apart };
                others.comes(peer, Word::Hello(hello));
            }
        }
        for (peer, word) in std::mem::take(&mut self.client.words) {
            let who = self.others().and_then(|o| o.known(o.id_of(&peer)?)).cloned();
            match (word, who) {
                (Word::Village(v), Some(who)) => self.other_settles(*v, &who),
                (Word::Village(_), None) => {}
                (word, who) => match (&mut self.town, &mut self.band) {
                    (Some(town), _) => town.hear(peer, word),
                    (None, Some(band)) => match (word, &mut self.far) {
                        (Word::Hello(h), far) => {
                            self.no_room = None;
                            band.others.hello(peer, &h);
                            if let Some(far) = far {
                                far.others.known.clone_from(&band.others.known);
                            }
                        }
                        (Word::Town { number, town, own }, Some(far)) => {
                            if let Some(who) = who {
                                far.town_is(&who, number, *town, own);
                            }
                        }
                        (word, _) => band.others.hear(peer, word),
                    },
                    (None, None) => {}
                },
            }
        }
        let words = match (&mut self.town, &mut self.band) {
            (Some(town), _) => town.words(|settlement| self.cdlod.road_plan(settlement)),
            (None, Some(band)) => band.words(),
            (None, None) => Vec::new(),
        };
        for (peer, word) in words {
            self.client.say(peer, &word);
        }
        let Some((mine, seats, taken)) = self.others().map(|o| (o.seat, o.seats(), o.known.iter().map(|k| (k.id.clone(), (k.seat, k.name.clone()))).chain([(o.me.clone(), (o.seat, o.name.clone()))]).collect::<Vec<_>>())) else { return };
        self.client.lowest_lets_in(mine, seats);
        self.client.seats_taken(taken);
        let unknown = self.unseen_yet();
        if let Some(spec) = &self.spec {
            self.client.land_is_unknown(unknown, spec);
        }
    }

    /// Whether not all of the land is known in the game being played.
    fn unseen_yet(&self) -> bool {
        self.town.as_ref().is_some_and(|t| t.known().is_some()) || self.band.as_ref().is_some_and(|b| b.seen().is_some())
    }

    /// Another player has a village, new or as they have come back.
    fn other_settles(&mut self, v: Settled, who: &Player) {
        let me = self.others().map(|o| o.me.clone()).unwrap_or_default();
        let Some(world) = &self.world else { return };
        let here = self.town.as_mut().or(self.far.as_mut());
        let mut road = None;
        if let Some(play) = here {
            if play.knows_again(&v, who) {
                return;
            }
            road = play.road_to(&v, &me, &who.id);
        }
        let hearth = glam::DVec2::from_array(v.hearth);
        let by_road = road.and_then(|(settlement, from, plan)| {
            let (laid, line) = self.cdlod.village_again(world, false, hearth, Some((settlement, plan)))?;
            Some((laid, Some((from, line))))
        });
        let Some((laid, road)) = by_road.or_else(|| Some((self.cdlod.village_again(world, false, hearth, None)?.0, None))) else {
            log::warn!("no room for the village of another player");
            return;
        };
        if let Some(band) = &mut self.band {
            band.looks_again();
            if let Some(text) = v.news(&who.name) {
                band.others.is_news(text);
            }
        }
        let climate = laid.parcel.map_or_else(Climate::default, |p| Climate::of_parcel(world, p));
        self.at_once = true;
        match (&mut self.town, &mut self.far) {
            (Some(play), _) | (None, Some(play)) => play.other_settles(laid, road, climate, v, who),
            (None, far) => *far = Some(TownPlay::of_another(laid, climate, v, who)),
        }
        if let (Some(far), Some(band)) = (&mut self.far, &self.band) {
            far.others.known.clone_from(&band.others.known);
        }
    }

    /// The page that brings others into the room. There is none for a program.
    #[cfg(target_arch = "wasm32")]
    fn invite_link(&self) -> Option<String> {
        let href = web_sys::window()?.location().href().ok()?;
        let base = href.split('?').next().unwrap_or_default();
        let enc = |v: &str| js_sys::encode_uri_component(v).as_string().unwrap_or_default();
        Some(format!("{base}?signal={}&room={}", enc(self.signal_url.trim()), enc(self.room.trim())))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn invite_link(&self) -> Option<String> {
        None
    }

    /// Feed network events to the client and send what it wants to send.
    fn pump_network(&mut self) {
        let fixed = self.town.is_some() || self.band.is_some();
        let ready = self.world.is_some() && self.pending.is_none() && (self.joining || self.hosting || fixed);
        if ready && (std::mem::take(&mut self.auto_connect) || self.retry.is_some_and(|at| web_time::Instant::now() >= at)) {
            self.connect();
        }
        self.share();
        let phase = self.phase();
        let who = match (&self.with, fixed) {
            (Some(with), true) => Who { id: with.me.clone(), name: with.name.clone(), seat: Some(with.seat), ready: true },
            _ => Who { id: self.next_me.clone(), name: self.name.clone(), seat: None, ready: self.ready },
        };
        let unknown = self.unseen_yet();
        let (mut nobody, mut missed, mut in_use) = (false, false, false);
        let Some(net) = self.net.as_mut() else { return };
        let events = net.drain();
        let width_before = self.world.as_ref().map(|w| w.terrain.width);
        let mut ctx = Ctx {
            world: &mut self.world,
            spec: &mut self.spec,
            game: &mut self.game,
            fixed,
            world_changed: false,
            game_changed: false,
        };
        let mut closed = false;
        self.client.i_am(who);
        match (self.client.phase, phase) {
            (Phase::Lobby, Phase::Game) if self.client.role == Role::Host => self.client.set_out(unknown, &ctx),
            // The world they set out in is being made.
            (Phase::Game, Phase::Lobby) => {}
            _ => self.client.phase = phase,
        }
        if self.hosting {
            self.client.keep_lobby(self.request.spec(), self.unknown);
        }
        for e in events {
            match &e {
                NetEvent::Payload(from, bytes) => {
                    log::debug!("net: {} bytes from {from:?}", bytes.len())
                }
                other => log::info!("net event: {other:?}"),
            }
            match e {
                NetEvent::Joined(peers) if self.joining && peers.is_empty() => nobody = true,
                NetEvent::Joined(peers) if self.hosting && !peers.is_empty() => in_use = true,
                NetEvent::Joined(peers) => self.client.joined(&peers, &mut ctx),
                NetEvent::Up(p) => self.client.peer_up(p, &mut ctx),
                NetEvent::Down(p) => {
                    self.client.peer_down(p);
                    missed |= self.client.role == Role::Waiting && self.client.peers.is_empty();
                }
                NetEvent::Payload(from, bytes) => self.client.receive(from, &bytes, &mut ctx),
                NetEvent::Failed(why) => {
                    let why = if why.contains("RoomFull") { "It is full there".to_string() } else { why };
                    self.no_room = Some(why.clone());
                    self.client.notes.push(why);
                }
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
            let comes_back = self.with.as_ref().is_some_and(|w| w.open && !w.players.is_empty());
            if self.joining || comes_back {
                self.try_again();
            }
            if self.hosting && !self.start_band {
                (self.hosting, self.menu.page) = (false, menu::Page::Together);
            }
        }
        if in_use {
            self.disconnect();
            self.room = random_room();
            self.auto_connect = true;
        }
        // Both called each other at once, say. The mesh would only try again after half a minute.
        if missed {
            self.try_again();
        }
        if nobody {
            self.no_room = Some("Nobody is there yet. This goes on by itself once it is".into());
            self.try_again();
        }
        if let Some(why) = self.client.refused.take() {
            let joining = self.joining;
            self.leave_room();
            self.no_room = Some(why);
            if joining {
                self.menu.page = menu::Page::Together;
            }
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
        egui::CollapsingHeader::new("Shared regions (test)")
            .default_open(false)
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
        ui.horizontal(|ui| {
            ui.heading("World");
            if self.town.is_none() && self.band.is_none() && ui.button("Main menu").on_hover_text("Tab").clicked() {
                if self.rail.is_some() {
                    self.end_rail();
                }
                self.show_panel = false;
            }
        });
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
                        self.request.seed = another_number(random_seed());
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
        // Whoever joins gets the host's game.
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
        if self.start_band && self.cdlod_loaded && self.pending.is_none() {
            self.start_town = false;
            self.found_band(None, &[]);
        }
        if self.start_town && self.cdlod_loaded && self.pending.is_none() {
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
        }
        if let Some(town) = self.town.as_mut().or(self.far.as_mut()) {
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
            self.cdlod.set_great_roads(&town.great_roads());
        }
        // Before that it is as for the others who have settled.
        self.cdlod.season = match self.town.as_ref().or(self.far.as_ref()) {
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
            let out = self.town.as_ref().or(self.far.as_ref()).map(TownPlay::boats).unwrap_or_default();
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
        let playing = self.town.is_some() || self.band.is_some();
        let game = match &mut self.town {
            Some(town) => self
                .world
                .as_ref()
                .and_then(|w| town.land(w, cell_m as f32)),
            None => self
                .game
                .as_ref()
                .filter(|_| self.show_panel && self.band.is_none() && self.rail.is_none())
                .map(|g| (g, self.selected)),
        };
        let (game, selected) = (game.map(|g| g.0), game.and_then(|g| g.1));
        self.cdlod.set_borders(
            &rs.queue,
            game,
            selected,
            hover.filter(|_| playing || self.show_panel),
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
            let knows = |at: glam::DVec2| town.known().is_none_or(|k| k.has_seen((at.x as i32, at.y as i32)));
            town.others.overlay(&ui.painter_at(avail), pen, knows, on_ground);
        }
        if let (Some(band), Some(w)) = (&self.band, &self.world) {
            let to_screen = |p: glam::DVec2| {
                let y = self.cdlod.drawn_ground_m(p).unwrap_or_else(|| view::ground_m(w, cell_m, p.x, p.y));
                let [x, y] = cam.project(screen, glam::DVec3::new(p.x, y, p.y));
                avail.min + egui::vec2(x, y) / ppp
            };
            if let Some(far) = &self.far {
                far.names_overlay(&ui.painter_at(avail), self.style.pen(1.0), to_screen);
            }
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
        if self.hover.is_some() && self.show_panel && self.town.is_none() && self.band.is_none() {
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
                fixed: false,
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
        if self.pending.is_some() {
            ui.ctx().request_repaint();
        }

        let ctx = ui.ctx().clone();
        let look = self.look;
        self.front(&ctx, frame);
        if self.show_panel {
            // Clear of the clock while a game is played, where it can be dragged by itself.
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
        }
        let asks = self
            .town
            .as_mut()
            .map(|t| t.show(&ctx, &self.style, &mut self.look))
            .unwrap_or_default();
        if self.town.is_none() && (self.band.is_some() || self.show_panel) {
            self.style.put_on(&ctx, self.look, Dress::Plain);
        }
        let (pen, tempo) = (self.style.pen(1.0), self.look.tempo);
        let far = &self.far;
        let towns = |id: &str| far.as_ref().map_or(0, |f| f.towns_of(id));
        let band::Asks { settle, company, end } = self
            .band
            .as_mut()
            .map(|b| b.show(&ctx, pen, tempo, towns))
            .unwrap_or_default();
        if settle {
            self.settle_band(&ctx);
        }
        if end {
            if let Some(storage) = frame.storage_mut() {
                self.keep(storage);
            }
            self.end_town();
            self.saves.look(frame.storage().map(|s| s as &dyn eframe::Storage));
        }
        if self.look != look && let Some(storage) = frame.storage_mut() {
            self.look.save(storage);
        }
        if asks.company || company {
            if self.net.is_some() || self.retry.is_some() { self.leave_room() } else { self.connect() }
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
            self.saves.look(frame.storage().map(|s| s as &dyn eframe::Storage));
        }
        if asks.anew {
            self.request.seed = another_number(random_seed());
            self.start_anew();
        }
        if asks.back && let Some(storage) = frame.storage_mut() {
            self.open_stored(storage);
        }
        self.unread_card(&ctx, frame.storage_mut());
        if self.rail.as_mut().is_some_and(RailPlay::wants_leave) {
            self.end_rail();
        }
        // On a computer the game has the corners, and no use for it but with the tools.
        let covered = self.town.as_ref().map_or(0.0, |t| t.covers(&ctx));
        let in_corners = self.town.is_some() && covered == 0.0;
        let (corner, x) = if in_corners {
            (egui::Align2::CENTER_BOTTOM, 0.0)
        } else {
            (egui::Align2::RIGHT_BOTTOM, -covered - 12.0)
        };
        if self.show_panel || self.pending.is_some() {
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
        let ready = self.resume.is_some() && self.cdlod_loaded && self.pending.is_none();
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

/// A place to stand on, about so far from where somebody is (m).
fn beside(land: &walk::Land, at: glam::DVec2, apart: f64) -> glam::DVec2 {
    let round = |far: f64| (0..16).map(move |k| at + glam::DVec2::from_angle(f64::from(k) * std::f64::consts::TAU / 16.0 + 0.6) * far);
    let can = |to: &glam::DVec2| land.way(at, *to, walk::How::Dry).is_ok();
    [1.0, 1.4, 0.7, 2.0, 0.4].into_iter().flat_map(|k| round(apart * k)).find(can).unwrap_or(at)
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

#[cfg(test)]
mod tests {
    #[test]
    fn every_new_world_is_another_even_by_a_slow_clock() {
        let ms = 1_798_309_330_000_u64;
        let all: std::collections::BTreeSet<u64> = (ms..ms + 100).map(|t| super::another_number(t * 1_000_000)).collect();
        assert!(all.len() > 95 && all.iter().all(|n| *n < 1_000_000));
    }
}
