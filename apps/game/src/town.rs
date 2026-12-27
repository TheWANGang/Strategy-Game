//! The game of the villages (ADR 0032): `sim::town` played on the first settlement of the world, and on
//! those that the player founds in the parcels next to it, with roads between them. A neighbour
//! that is not the player's lives in one of those parcels from the start.
//!
//! The rules live in the sim, which knows plots only by number. Here is the rest: how long a
//! day lasts, which plot of the settlement each number is, how a building looks as it goes up
//! (`ParcelState`), and the panels and clicks that turn into `Command`s.

use eframe::egui;
use glam::DVec2;
use sim::ecs::Permille;
use sim::town::county::{County, FOUNDING_GOODS, FoundError, SendError, Shipment};
use sim::town::band::Band;
use sim::town::fishing::{Water, WaterId};
use sim::town::hall::Hall;
use sim::town::loyalty::Rank;
use sim::town::market::{Books, COIN, FAIR_DAYS, MOST_PAY, POCKET, expects};
use sim::town::merchants::{CARRIES, MERCHANTS_PURSE, Merchant};
use sim::town::palace::Grade;
use sim::town::orders::Order;
use sim::town::requests::{MOST_ASKED, Request};
use sim::town::roads::{CART_ROAD_CARRIES, CARTS_GO_FURTHER, GREAT_ROAD_CARRIES, GREAT_ROADS_GO_FURTHER, BOAT_CARRIES, BOAT_DAYS, BOAT_LOADS_DAYS, BOAT_WOOD, ImproveError, MOST_BOATS, RoadKind, TRACK_CARRIES};
use sim::town::lanes::BoatError;
use sim::town::routes::{Going, LEAST_DAYS, MOST_DAYS as MOST_KEPT, Route, RouteError, USUAL_DAYS};
use sim::town::works::{Project, Work};
use sim::town::yard::{LEAST_LAND, WORKSHOP_COST, WORKSHOP_PLACES, YARD_DAYS, Yard, YardKind};
use sim::town::{
    ALEHOUSE_SEATS, BEDS, BEER_PER_GRAIN, BREAD_PER_GRAIN, Building, BuildingKind, CIDER_PER_FRUIT, CRAFTS_PER_LOT, Class, Command, CommandError, Education, Event, FIRST_PEOPLE, GRAIN_PER_MEAT, Good, Ground, Group, HUNT_FULL, Job, KEPT_DAYS, Kind,
    LEARNING_DAYS, LEAVES_AFTER, Mood, Need, PLEASURE, PUPILS, PlotId, Resource, Resources, Soil, SCARCE, SEASON_DAYS, SEATS, Stage, Stock, TOWNHOUSE_BEDS, Town,
};

mod ambitions;
mod crown;
mod decrees;
mod desk;
mod hall;
mod hand;
mod laws;
mod ledger;
mod loyalty;
mod orders;
mod realm;
mod reasons;
mod refugees;
mod regions;
pub mod save;
pub mod scouts;
mod seasons;
mod shares;
mod towns;
pub mod players;
pub mod together;
mod turns;
mod views;
mod voyages;
mod watch;
mod workplace;
mod wishes;
mod works;

pub(crate) use ledger::{card, heading, look_rows};

use crate::cdlod::settlement::{Behind, CATHEDRAL_LEVEL, GOVERNORS_LEVEL, GRANARY_LEVEL, GREEN_LEVEL, HALL_LEVEL, PALACE_LEVEL, ParcelState, Purpose, ROYAL_LEVEL, Site, SiteKind};
use crate::cdlod::grounds::Fishing;
use crate::cdlod::cargo_boats::{Ferry, Mooring, Voyage};
use crate::cdlod::{Caravan, Consignment, Folk, Freight, LEAST_FIELDS, LEAST_PLOTS, Lies, NoRoom, PlayedVillage, Trade, VillagePlace};
use crate::climate::Climate;
use crate::saves::Kept;
use crate::style::{Dress, Face, NARROW, Pen, Tone};
use crate::world::Terrain;
pub use desk::{FAR_M, Land, Map, View};
use hall::duty_name;
use ledger::Page;
use loyalty::rank_name;
use towns::Scout;
pub use turns::{RUSHES, TURN_PACES, TURN_SPEEDS, Tempo};
use turns::Turns;
pub use views::Survey;

/// How long a day lasts at normal speed while a turn is played, and in real time: long enough
/// there to follow a boat or a cart with the eye.
pub const DAY_S: f32 = 2.0;
pub const REAL_DAY_S: f32 = 10.0;
pub const SPEEDS: [f32; 3] = [1.0, 3.0, 10.0];
/// How much faster people on screen go at each: at ten times they would be a blur.
pub const PACES: [f32; 3] = [1.0, 2.0, 4.0];
/// No more days than this in one frame, however long it took.
const MOST_DAYS: u32 = 5;
const LOG_LINES: usize = 60;
/// How many are kept, of all villages together.
const LOG_KEPT: usize = 400;

const SEASONS: [[&str; 3]; 4] = [["early spring", "spring", "late spring"], ["early summer", "high summer", "late summer"], ["early autumn", "autumn", "late autumn"], ["early winter", "deep winter", "late winter"]];

/// The year a day is in, which season of it, and which day of that, all from 0.
fn season(day: u64) -> (u64, usize, u64) {
    let year = SEASON_DAYS * SEASONS.len() as u64;
    (day / year, (day % year / SEASON_DAYS) as usize, day % SEASON_DAYS)
}

/// As the clock says it.
fn time_of_year(day: u64) -> String {
    let (year, season, day) = season(day);
    let third = day * SEASONS[0].len() as u64 / SEASON_DAYS;
    format!("Year {}, {}", year + 1, SEASONS[season][third as usize])
}

/// To the day, as the chronicle has it.
fn date(day: u64) -> String {
    let (year, season, day) = season(day);
    format!("Year {}, {} {}", year + 1, SEASONS[season][1].split(' ').next_back().unwrap_or_default(), day + 1)
}

/// Colours for the ground, which are to be seen on grass whatever the ledger looks like.
const GOOD: egui::Color32 = egui::Color32::from_rgb(120, 200, 110);
/// Plots by water.
const WATER: egui::Color32 = egui::Color32::from_rgb(110, 190, 240);
const FREE: egui::Color32 = egui::Color32::from_rgb(225, 250, 170);
const FAIR: egui::Color32 = egui::Color32::from_rgb(225, 180, 80);
const POOR: egui::Color32 = egui::Color32::from_rgb(225, 95, 75);

/// What a click on a plot does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Build(BuildingKind),
    Demolish,
    /// Found a new village.
    Found,
    /// Send the boats of the docks to a stretch of sea.
    Fish,
}

/// A place for a new village, and what it is like there.
pub struct Spot {
    pub place: VillagePlace,
    /// What its parcel has.
    pub has: Resources,
    /// How much of the land about it is wooded, 0 to 1 (`trees_round`).
    pub wooded: f64,
}

impl Spot {
    fn has_shore(&self) -> bool {
        !self.place.plan.docks.is_empty()
    }

    /// In a word or two.
    fn name(&self) -> String {
        let lies = match self.wooded {
            _ if self.place.by_stream => "By a stream",
            0.75.. => "In the woods",
            0.5.. => "Thin woods",
            _ => "Open land",
        };
        // Fish are no use without a place for a dock.
        let has = if self.has_shore() { self.has } else { self.has.without(Resource::Fish) };
        format!("{lies} · {}", land_names(has))
    }

    fn details(&self) -> String {
        let way = match (self.place.road_m, &self.place.passage) {
            (Some(m), _) => format!("{:.1} km by road", m / 1000.0),
            (None, Some(p)) => voyages::sails(p),
            (None, None) => "Looking for a way there…".into(),
        };
        format!("{} · {way}", self.land())
    }

    /// What there is, whatever the way there.
    pub fn land(&self) -> String {
        let (p, trees) = (&self.place, (self.wooded * 100.0).round());
        let docks = if self.has_shore() { format!(" · room for {}", ledger::many(p.plan.docks.len() as u32, "dock", "docks")) } else { String::new() };
        format!("{}\n{} plots · {} fields{docks}\n{trees}% wooded", self.name(), p.plan.plots.len(), p.plan.fields.len())
    }
}

/// Boats at sea for each dock.
const BOATS: usize = 2;

/// How far round a fishing ground its mark is drawn, and may be clicked (m).
const GROUND_M: f64 = 160.0;

/// How well kept a ruin is, in percent: some of its walls still stand.
const RUIN: u8 = 25;

/// How far round a spot its mark is drawn, and may be clicked (m).
const MARK_M: f64 = 90.0;
/// A place this near (m) to one that has been tried is the same.
const SAME_M: f64 = 15.0;
/// Half the side of a cell of the map (m).
const CELL_HALF_M: f64 = 50.0;
/// How many frames the pointer has to rest on a place before a village is tried there.
const RESTS: u32 = 5;

/// The search for places to found a village: one parcel at a time, as each takes a moment.
#[derive(Default)]
struct Search {
    /// The neighbour's village it looks from, if there was nowhere to go from the player's own.
    past: Option<usize>,
    /// Parcels still to be looked at, or none before it is known which.
    left: Option<Vec<(u32, DVec2)>>,
    /// In the order they were found, which the renderer knows them by.
    places: Vec<Spot>,
    /// The place under the pointer.
    hover: Option<usize>,
    /// The place the player chose.
    chosen: Option<Chosen>,
    /// How well a village would lie at each cell of the parcels next door.
    ratings: Vec<(DVec2, Lies)>,
    /// Good shores across the water, and how far they are by boat (m). And those still to be
    /// looked at, the best last.
    across: Vec<(DVec2, f64)>,
    likely: Vec<DVec2>,
    /// Where the pointer is, in one of those, and for how many frames it has been.
    pointer: Option<DVec2>,
    rests: u32,
    /// The village there would be where the pointer rested last.
    trial: Option<Trial>,
    /// The player has clicked there: it is founded as soon as its road is known.
    wanted: bool,
}

/// A place the player chose for a new village: one of those found, or the one tried last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    Found(usize),
    Tried,
}

/// A village tried out under the pointer.
struct Trial {
    at: DVec2,
    /// As far as there would be one.
    spot: Option<Spot>,
    why_not: Option<NoRoom>,
}

/// A plot, and how it was last shown to the renderer.
struct Plot {
    site: Site,
    shown: ParcelState,
}

impl Plot {
    fn id(&self) -> PlotId {
        PlotId(self.site.parcel as u32)
    }
}

/// What the villages are called: placeholders, until places have names.
const NAMES: [&str; 16] =
    ["Ashby", "Millbrook", "Thornwick", "Elmsford", "Hartwell", "Oakhollow", "Wrenfield", "Stonebridge",
     "Fernhill", "Gorsley", "Kestrelby", "Larkmoor", "Maplewick", "Netherford", "Pinecombe", "Rushbourne"];

fn a_name(number: usize) -> String {
    let name = NAMES[number % NAMES.len()];
    if number < NAMES.len() { name.into() } else { format!("{name} {}", number / NAMES.len() + 1) }
}

/// After the name of a village that is not the player's.
const NEIGHBOUR: &str = " (NPC)";
/// How much of a good one click sends; the last button sends all there is.
const LOADS: [u32; 2] = [10, 50];

/// One of the villages: what the rules do not know of it. Its number is the same as in
/// `County::towns`.
struct Village {
    name: String,
    /// The village at the other end of the road that was made for this one, and that road, from
    /// there to here.
    from: Option<(usize, Vec<DVec2>)>,
    /// Its number for the renderer.
    settlement: usize,
    hearth: DVec2,
    plots: Vec<Plot>,
    /// The level of the green, as last shown to the renderer.
    green: u8,
    /// Who lives there, as last shown to the renderer: as many as there are, at the same jobs.
    folk: Vec<Folk>,
    /// How many there have ever been.
    names: u32,
    climate: Climate,
    /// How its people like things to look.
    dress: Dress,
    /// Where its boats could fish.
    grounds: Vec<Fishing>,
    /// The ways by water from here to the villages there were before, by their numbers.
    lanes: Vec<(usize, Vec<DVec2>)>,
    /// The player who has it, if it is not this one's, or had it when they were last here.
    whose: Option<together::Whose>,
}

/// A part of a way from one village to another: over one road, or one lane.
struct Leg {
    ends: [usize; 2],
    by_water: bool,
    /// By what it takes, as metres of track.
    long: f64,
}

impl Village {
    fn new(number: usize, v: PlayedVillage, from: Option<(usize, Vec<DVec2>)>) -> Self {
        let bare = |site: Site| {
            let purpose = if site.is_field() { Purpose::Farmland } else { Purpose::Residential };
            Plot { shown: ParcelState::sound(purpose, 0), site }
        };
        Self {
            name: a_name(number),
            from,
            settlement: v.settlement,
            hearth: v.hearth,
            plots: v.sites.into_iter().map(bare).collect(),
            green: GREEN_LEVEL,
            folk: Vec::new(),
            names: 0,
            climate: Climate::default(),
            dress: Climate::default().into(),
            grounds: v.grounds,
            lanes: Vec::new(),
            whose: None,
        }
    }

    /// Who is to be seen here, if that has changed. The rules know only groups; here
    /// there is a body for each of their people, and as few as can be change job or house at a
    /// time, since whoever does is somewhere else at once.
    fn new_folk(&mut self, town: &Town) -> Option<Vec<Folk>> {
        let trades = [None].into_iter().chain(Job::ALL.map(Some));
        let mut wanted: Vec<(Trade, u32)> = trades
            .map(|job| (trade(job), job.map_or(town.idle(), |j| town.workers(j))))
            .collect();
        let (mut folk, mut free) = (Vec::new(), Vec::new());
        for f in &self.folk {
            match wanted.iter_mut().find(|(t, n)| *t == f.trade && *n > 0) {
                Some((_, n)) => {
                    *n -= 1;
                    folk.push(*f);
                }
                None => free.push(*f),
            }
        }
        for (trade, n) in wanted {
            for _ in 0..n {
                let f = free.pop().unwrap_or_else(|| {
                    self.names += 1;
                    Folk { id: ((self.settlement as u32) << 20 | self.names).wrapping_mul(0x9E37_79B1), trade, home: None }
                });
                folk.push(Folk { trade, ..f });
            }
        }
        folk.sort_by_key(|f| f.id);
        // A bed for everybody, as far as they go; nobody moves who need not.
        let beds = self.plots.iter().filter_map(|p| Some((p.site.parcel, town.building_on(p.id())?.1.beds())));
        let mut beds: Vec<(usize, u32)> = beds.collect();
        for f in &mut folk {
            let bed = beds.iter_mut().find(|(at, n)| Some(*at) == f.home && *n > 0);
            f.home = bed.map(|(at, n)| {
                *n -= 1;
                *at
            });
        }
        for f in folk.iter_mut().filter(|f| f.home.is_none()) {
            f.home = beds.iter_mut().find(|(_, n)| *n > 0).map(|(at, n)| {
                *n -= 1;
                *at
            });
        }
        (folk != self.folk).then(|| {
            self.folk.clone_from(&folk);
            folk
        })
    }
}

/// Something that has happened.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Told {
    day: u64,
    text: String,
    tone: Tone,
    /// Where, if it was in one of the villages.
    village: Option<usize>,
}

pub struct TownPlay {
    county: County,
    villages: Vec<Village>,
    /// The village that the panel and the tools are for.
    here: usize,
    /// The number the last village was sent goods to by, where there is a choice.
    send_to: usize,
    /// Places for a new village, while `Tool::Found` is in hand.
    search: Search,
    paused: bool,
    speed: usize,
    /// Days that have passed on the clock but not yet in the sim.
    owed: f32,
    /// The clock that people on screen go by (s).
    people_s: f64,
    /// Where boats have goods aboard, and what, for the labels.
    pub at_sea: Vec<(DVec2, String)>,
    /// The course of each boat, and how many of its points it has passed.
    pub courses: Vec<(std::rc::Rc<[DVec2]>, usize)>,
    /// The plot of the building whose card is open.
    picked: Option<PlotId>,
    tool: Option<Tool>,
    /// The water under the pointer, while one to fish is being chosen (`Village::grounds`).
    ground: Option<usize>,
    /// The plot under the pointer.
    hover: Option<usize>,
    /// The names over the world are shown: of buildings, villages, and what is on the road. Without
    /// them there is only what the player points at and what the tool in hand needs.
    labels: bool,
    /// Why the last order was refused.
    refusal: Option<String>,
    /// What has happened, the latest last.
    log: Vec<Told>,
    /// The page the ledger is open at, if it is not folded away.
    page: Page,
    open: bool,
    /// It is open at all towns at once, and not at the one turned to.
    all: bool,
    /// Where settlers at sea are bound for.
    bound: Vec<voyages::Bound>,
    /// The place for settlers that a mayor wants to send, or the search for one.
    scout: Option<Scout>,
    /// The parties that are out in unseen land.
    scouting: scouts::Scouting,
    /// The town whose settlers have just gone to found a village, and the neighbour they go past.
    left: Option<(usize, Option<usize>)>,
    settings: bool,
    /// How wide the ledger was when last shown.
    wide: f32,
    /// What only a computer has.
    desk: desk::Desktop,
    views: views::Views,
    shares: shares::Shares,
    /// Everybody's ambitions, once they are dealt.
    table: Option<ambitions::Table>,
    turns: Turns,
    watch: watch::Watch,
    /// The other players, those who are here and those who are away.
    pub others: players::Others,
    /// Since each of them has gone, if they have.
    apart: std::collections::BTreeMap<String, together::Apart>,
    /// Whether somebody can join, and how.
    heard: loyalty::Heard,
    court: crown::Court,
    /// What the player's towns are together, as last told.
    rank: Rank,
    /// Whether the game is being saved, and the one before it in a line (saves.rs).
    pub kept: Kept,
    pub before: Option<String>,
    pub before_opens: bool,
    /// The player has asked for a new game, and is asked if they are sure.
    leaving: bool,
}

impl TownPlay {
    /// Founds the first village on what `CdlodRenderer::first_village` says can be built on.
    /// It starts paused, so there is time to look round. `trees` says how much of the land round
    /// a place is wooded, from 0 to 1 (`trees_round`).
    pub fn new(seed: u64, first: PlayedVillage, has: Resources, trees: impl Fn(DVec2) -> f64) -> Self {
        let town = Town::found(seed, plots_of(&first, trees)).with_resources(has);
        Self::with(town, first)
    }

    /// The same for a village that a band founds with what it has left (band.rs).
    pub fn settled_by(band: &Band, seed: u64, first: PlayedVillage, has: Resources, trees: impl Fn(DVec2) -> f64) -> Self {
        let town = band.settle(seed, plots_of(&first, trees), has);
        Self::with(town, first)
    }

    fn with(mut town: Town, first: PlayedVillage) -> Self {
        town.set_waters(waters_of(&first));
        Self::on(County::new(town), Village::new(0, first, None))
    }

    fn on(county: County, first: Village) -> Self {
        Self {
            county,
            villages: vec![first],
            here: 0,
            send_to: 1,
            search: Search::default(),
            paused: true,
            speed: 0,
            owed: 0.0,
            people_s: 0.0,
            at_sea: Vec::new(),
            courses: Vec::new(),
            tool: None,
            hover: None,
            ground: None,
            picked: None,
            labels: true,
            refusal: None,
            log: Vec::new(),
            page: Page::Work,
            open: true,
            all: false,
            bound: Vec::new(),
            scout: None,
            scouting: scouts::Scouting::default(),
            left: None,
            settings: false,
            wide: 0.0,
            desk: desk::Desktop::default(),
            views: views::Views::default(),
            shares: shares::Shares::default(),
            table: None,
            turns: Turns::default(),
            watch: watch::Watch::default(),
            apart: std::collections::BTreeMap::new(),
            others: players::Others::default(),
            heard: loyalty::Heard::default(),
            court: crown::Court::default(),
            rank: Rank::default(),
            kept: Kept::Yes,
            before: None,
            before_opens: false,
            leaving: false,
        }
    }

    /// The settlement whose neighbouring parcels should be looked at for a new village, once.
    /// Answer with `look_in`.
    pub fn wants_parcels(&self) -> Option<usize> {
        let asks = self.tool == Some(Tool::Found) && self.search.left.is_none() && self.county.can_found(self.here).is_ok();
        asks.then(|| self.villages[self.looks_from()].settlement)
    }

    pub fn look_in(&mut self, mut parcels: Vec<(u32, DVec2)>, mut ratings: Vec<(DVec2, Lies)>) {
        // Nobody can tell of land that has not been seen.
        parcels.retain(|p| self.knows(p.1));
        ratings.retain(|r| self.knows(r.0));
        self.search.left = Some(parcels);
        self.search.ratings = ratings;
        self.search.trial = None;
        self.look_past();
    }

    /// The village that roads to the places looked for start from.
    fn looks_from(&self) -> usize {
        self.search.past.unwrap_or(self.here)
    }

    /// With nowhere to go from here, goes on looking from the neighbour next to it, if there is one.
    fn look_past(&mut self) {
        let none = self.search.left.as_ref().is_some_and(Vec::is_empty) && self.search.places.is_empty();
        if none && self.search.past.is_none() {
            self.search.past = self.past_neighbour(self.here);
            if self.search.past.is_some() {
                self.search.left = None;
            }
        }
    }

    /// The neighbour's village next to one of the player's, if there is one.
    fn past_neighbour(&self, town: usize) -> Option<usize> {
        let next_to = |k: &usize| !self.county.is_players(*k) && self.county.road(town, *k).is_some();
        (0..self.villages.len()).find(next_to)
    }

    /// The parcel to look at now, and the settlement to found from. Answer with `add_spot`
    /// for each place in it, and `parcel_done`.
    pub fn next_parcel(&self) -> Option<(usize, (u32, DVec2))> {
        if let Some(left) = &self.search.left {
            return Some((self.villages[self.looks_from()].settlement, *left.last()?));
        }
        let s = self.scout.as_ref()?;
        Some((self.villages[s.looks_from()].settlement, s.next_parcel()?))
    }

    /// A place has been found in that parcel. There may be more.
    pub fn add_spot(&mut self, spot: Spot) {
        match &mut self.scout {
            Some(s) if self.search.left.is_none() => s.add(spot),
            _ => self.search.places.push(spot),
        }
    }

    /// There are no more places in that parcel.
    pub fn parcel_done(&mut self) {
        let Some(left) = &mut self.search.left else { return self.scout_parcel_done() };
        left.pop();
        self.look_past();
    }

    /// The number of the place where the player has just chosen to found a village, or where a
    /// mayor's settlers go today. Answer with `founded`.
    pub fn chosen_place(&mut self) -> Option<Chosen> {
        self.left = None;
        self.search.chosen.take().or_else(|| {
            let (from, past, place) = self.settlers_leave()?;
            self.left = Some((from, past));
            Some(Chosen::Found(place))
        })
    }

    /// A place where a village should be tried out. Answer with `tried`.
    pub fn wants_trial(&self) -> Option<DVec2> {
        let s = &self.search;
        let at = s.pointer.filter(|_| s.hover.is_none() && (s.rests >= RESTS || s.wanted))?;
        s.trial.as_ref().is_none_or(|t| t.at.distance(at) > SAME_M).then_some(at)
    }

    /// The village there would be at `at`, as far as there would be one, and why there cannot be.
    pub fn tried(&mut self, at: DVec2, spot: Option<Spot>, why_not: Option<NoRoom>) {
        self.search.trial = Some(Trial { at, spot, why_not });
        self.settle_on_trial();
    }

    /// The settlement from which a way is wanted to the village tried. Answer with `road_tried` or
    /// `passage_tried`.
    pub fn wants_road(&self) -> Option<usize> {
        let t = self.search.trial.as_ref()?;
        let laid = t.why_not.is_none() && t.spot.as_ref().is_some_and(|s| s.place.road_m.is_none() && s.place.passage.is_none());
        laid.then(|| self.villages[self.looks_from()].settlement)
    }

    /// How long that road would be (m), if there can be one.
    pub fn road_tried(&mut self, metres: Option<f64>) {
        let Some(t) = &mut self.search.trial else { return };
        match (metres, &mut t.spot) {
            (Some(_), Some(s)) => s.place.road_m = metres,
            _ => t.why_not = Some(NoRoom::Unreached),
        }
        self.settle_on_trial();
    }

    /// Founds the village tried if the player has clicked there and all is known of it.
    fn settle_on_trial(&mut self) {
        let s = &mut self.search;
        let Some(t) = s.trial.as_ref().filter(|_| s.wanted) else { return };
        if let Some(why) = t.why_not {
            self.refusal = Some(no_room(why));
            s.wanted = false;
        } else if t.spot.as_ref().is_some_and(|p| p.place.road_m.is_some()) {
            s.chosen = Some(Chosen::Tried);
            s.wanted = false;
        } else if let Some((hearth, p)) = t.spot.as_ref().and_then(|p| Some((p.place.hearth, p.place.passage?))) {
            s.wanted = false;
            // Nothing is laid out before they are there, so it is no matter for the renderer yet.
            self.embark(u64::from(hearth.x.to_bits() as u32 ^ hearth.y.to_bits() as u32), hearth, p);
        }
    }

    /// A village has been laid out where the player or a mayor chose, at the end of `road`. True if
    /// it was founded and the player goes there.
    pub fn founded(&mut self, seed: u64, v: PlayedVillage, road: Vec<DVec2>, has: Resources, climate: Climate, trees: impl Fn(DVec2) -> f64) -> bool {
        let number = self.villages.len();
        let metres = length_m(&road);
        let seed = seed.wrapping_add(number as u64);
        let land = self.lay(seed, &v, has, trees);
        if let Some((from, past)) = self.left.take() {
            if self.bid(Order::Settle { from, past, road_m: metres, land }).is_ok() {
                self.add_village(v, Some((past.unwrap_or(from), road)));
                self.set_climate(climate);
                let text = format!("Founded by settlers from {}. {} leads them", self.villages[from].name, self.keepers_name(number));
                self.write(number, text, Tone::Good);
                self.settle_in(number);
            }
            return false;
        }
        let (from, past) = (self.here, self.search.past);
        self.want(Order::Found { from, past, road_m: metres, land });
        if self.county.towns.len() == number {
            return false;
        }
        self.add_village(v, Some((past.unwrap_or(from), road)));
        self.set_climate(climate);
        self.write(number, format!("Founded from {}", self.villages[from].name), Tone::Good);
        self.settle_in(number);
        self.go_to(number);
        true
    }

    /// The county has a village more: this is it, with the ways that boats could take from it. The
    /// rules know those already if it was founded by an order.
    fn add_village(&mut self, mut v: PlayedVillage, from: Option<(usize, Vec<DVec2>)>) {
        let number = self.villages.len();
        let lanes = std::mem::take(&mut v.lanes);
        let of = |settlement: usize| self.villages.iter().position(|o| o.settlement == settlement);
        let lanes: Vec<_> = lanes.into_iter().filter_map(|(s, line)| Some((of(s)?, line))).collect();
        for (to, line) in &lanes {
            self.county.add_lane(*to, number, length_m(line));
        }
        let name = self.free_name(number);
        self.villages.push(Village { lanes, name, ..Village::new(number, v, from) });
    }

    /// A name for a village with that number which no other one has.
    fn free_name(&self, number: usize) -> String {
        let taken = |n: &String| self.villages.iter().enumerate().any(|(k, v)| k != number && together::bare(&v.name) == n);
        // Players who settle at the same time do not all begin with the same one.
        let own = self.villages.iter().take(number).filter(|v| v.whose.is_none()).count();
        (own + 2 * usize::from(self.others.seat)..).map(a_name).find(|n| !taken(n)).unwrap_or_default()
    }

    /// There is a village at the end of `road` from the first that is not the player's.
    pub fn add_neighbour(&mut self, seed: u64, v: PlayedVillage, road: Vec<DVec2>, has: Resources, trees: impl Fn(DVec2) -> f64) {
        let number = self.villages.len();
        let mut town = Town::settled(seed.wrapping_add(number as u64), plots_of(&v, trees), has);
        town.set_waters(waters_of(&v));
        town.tick = self.today();
        self.county.add_neighbour(town, length_m(&road));
        self.add_village(v, Some((0, road)));
        self.villages[number].name += NEIGHBOUR;
        self.write(0, format!("{} is your neighbour, and a merchant from there is here", self.villages[number].name), Tone::Good);
    }

    /// There is a village across the water that is not the player's, and no road to it.
    pub fn add_overseas(&mut self, seed: u64, v: PlayedVillage, has: Resources, trees: impl Fn(DVec2) -> f64) {
        let number = self.villages.len();
        let mut town = Town::settled(seed.wrapping_add(number as u64), plots_of(&v, trees), has);
        town.set_waters(waters_of(&v));
        town.tick = self.today();
        self.county.add_overseas(town);
        self.add_village(v, None);
        let name = self.villages[number].name.clone();
        self.villages[number].name += NEIGHBOUR;
        self.write(0, format!("There is a village across the water, {name}. Only boats get there, from a dock"), Tone::Good);
    }

    /// Whether the village turned to is one of the player's.
    fn is_ours(&self) -> bool {
        self.county.is_players(self.here)
    }

    /// The villages of the player.
    fn ours(&self) -> impl Iterator<Item = &Town> {
        self.county.towns.iter().enumerate().filter(|(k, _)| self.county.is_players(*k)).map(|(_, t)| t)
    }

    /// A way over these roads and lanes, one after the other.
    fn legs(&self, from: usize, by: &[usize]) -> Vec<Leg> {
        let mut at = from;
        let leg = |k: &usize| {
            let r = self.county.roads().get(*k)?;
            let ends = [at, r.other_end(at)?];
            at = ends[1];
            Some(Leg { ends, by_water: r.kind == RoadKind::Lane, long: f64::from(r.as_track()) })
        };
        by.iter().filter_map(leg).collect()
    }

    /// The way that goods or merchants would take now.
    fn legs_now(&self, from: usize, to: usize) -> Vec<Leg> {
        self.legs(from, &self.county.way_by(from, to).unwrap_or_default())
    }

    /// The line that a leg follows on the map.
    fn line(&self, leg: &Leg) -> Vec<DVec2> {
        let [a, b] = leg.ends;
        let back = |line: &[DVec2]| line.iter().rev().copied().collect();
        let (here, there) = (&self.villages[a], &self.villages[b]);
        if leg.by_water {
            let of = |v: &Village, to: usize| v.lanes.iter().find(|(k, _)| *k == to).map(|(_, line)| line.clone());
            return of(here, b).or_else(|| of(there, a).map(|l| back(&l))).unwrap_or_default();
        }
        match (&here.from, &there.from) {
            (_, Some((k, road))) if *k == a => road.clone(),
            (Some((k, road)), _) if *k == b => back(road),
            _ => Vec::new(),
        }
    }

    /// Where on the map somebody is who has come that share of a way.
    fn place(&self, legs: &[Leg], share: f64) -> DVec2 {
        let mut left = legs.iter().map(|l| l.long).sum::<f64>() * share.clamp(0.0, 1.0);
        for (k, leg) in legs.iter().enumerate() {
            if left <= leg.long || k + 1 == legs.len() {
                return along(&self.line(leg), left / leg.long.max(1.0));
            }
            left -= leg.long;
        }
        DVec2::ZERO
    }

    /// The stretch by road that somebody is on who has come that share of a way: the settlements
    /// on it, and what share of it they have come. None on the water.
    fn on_foot(&self, legs: &[Leg], share: f64) -> Option<(Vec<usize>, f64)> {
        let mut left = legs.iter().map(|l| l.long).sum::<f64>() * share.clamp(0.0, 1.0);
        for run in legs.chunk_by(|a, b| a.by_water == b.by_water) {
            let long: f64 = run.iter().map(|l| l.long).sum();
            if left <= long {
                let towns = run.first().map(|l| l.ends[0]).into_iter().chain(run.iter().map(|l| l.ends[1]));
                return (!run[0].by_water).then(|| (towns.map(|k| self.villages[k].settlement).collect(), left / long.max(1.0)));
            }
            left -= long;
        }
        None
    }

    /// The boats on the lanes: where each is and what it has aboard.
    pub fn ferries(&self) -> Vec<Ferry> {
        // Also without a dock now: they lie on the shore until there is one.
        let open = self.county.roads().iter().enumerate().filter(|(_, r)| r.kind == RoadKind::Lane && r.boats > 0);
        let now = f64::from(self.owed.clamp(0.0, 1.0));
        let of = |(lane, r): (usize, &sim::town::roads::Road)| {
            let boats = r.fleet().iter().enumerate().map(|(k, b)| {
                let gone = (b.left > 0).then(|| ((f64::from(b.of - b.left) + now) / f64::from(b.of), b.of));
                // Goods that are still on the road to its dock are not aboard yet.
                let loaded = b.left > 0 || b.waits <= BOAT_LOADS_DAYS;
                let aboard = self.county.aboard(lane, k);
                let of = |g: &Good| Some((aboard.iter().filter(|s| s.0.good == *g).map(|s| s.1).sum::<u32>(), *g)).filter(|s| s.0 > 0);
                let all: Vec<String> = Good::ALL.iter().filter_map(of).map(|(n, g)| format!("{n} {}", good_name(g).to_lowercase())).collect();
                let days = if b.left > 0 { b.left } else { b.waits + r.at_sea() };
                let to = self.villages[r.ends[1 - b.from]].name.trim_end_matches(NEIGHBOUR);
                let aboard = (loaded && !all.is_empty()).then(|| format!("{} to {to}, {}", all.join(", "), ledger::many(days, "day", "days")));
                Voyage { from: b.from, gone, aboard, settlers: 0 }
            });
            Some(Ferry { docks: [self.mooring(r.ends[0])?, self.mooring(r.ends[1])?], boats: boats.collect() })
        };
        open.filter_map(of).chain(self.settlers_boats()).collect()
    }

    /// The roads that are cart roads or are being made into one: the settlements each joins, and
    /// what share of it is done.
    pub fn cart_roads(&self) -> Vec<([usize; 2], f64)> {
        let made = |r: &sim::town::roads::Road| match r.kind {
            RoadKind::CartRoad | RoadKind::GreatRoad => Some(1.0),
            RoadKind::Track if r.left > 0 => Some(1.0 - f64::from(r.left) / f64::from(r.metres.max(1))),
            RoadKind::Track | RoadKind::Lane => None,
        };
        let of = |r| made(r).map(|share| (r.ends.map(|k| self.villages.get(k).map(|v| v.settlement)), share));
        self.county.roads().iter().filter_map(of).filter_map(|([a, b], share)| Some(([a?, b?], share))).collect()
    }

    /// The same for great roads. The one under way is laid along all its roads together.
    pub fn great_roads(&self) -> Vec<([usize; 2], f64)> {
        let laid = self.county.site().filter(|s| s.project.work == Work::GreatRoad);
        let laid = laid.map(|s| (self.county.to_be_made(s.project.town).unwrap_or_default(), f64::from(s.progress().get()) / 1000.0));
        let share = |k: usize, r: &sim::town::roads::Road| match r.kind {
            RoadKind::GreatRoad => Some(1.0),
            _ => laid.as_ref().filter(|(roads, _)| roads.contains(&k)).map(|(_, share)| *share),
        };
        let ends = |r: &sim::town::roads::Road| Some([self.villages.get(r.ends[0])?.settlement, self.villages.get(r.ends[1])?.settlement]);
        self.county.roads().iter().enumerate().filter_map(|(k, r)| Some((ends(r)?, share(k, r)?))).collect()
    }

    /// How much of its way a load has come, from 0 to 1.
    fn come(&self, s: &Shipment) -> f64 {
        let days = f64::from(s.days - s.left) + f64::from(self.owed.clamp(0.0, 1.0));
        (days / f64::from(s.days)).min(1.0)
    }

    /// The goods on the road, for the people who carry them.
    pub fn goods(&self) -> Vec<Consignment> {
        let goods = self.county.shipments().iter().map(|s| {
            let (towns, share) = self.on_foot(&self.legs(s.from, &s.way), self.come(s))?;
            Some(Consignment {
                towns,
                share,
                freight: match s.good {
                    Good::Grain => Freight::Grain,
                    Good::Wood => Freight::Wood,
                    Good::Meat => Freight::Meat,
                    Good::Fruit => Freight::Fruit,
                    // PLACEHOLDER: in the same baskets and sacks.
                    Good::Bread | Good::Beer | Good::Cider | Good::Tools | Good::Crafts => Freight::Fruit,
                    Good::Stone | Good::Iron => Freight::Grain,
                },
            })
        });
        goods.flatten().collect()
    }

    /// How much of their way a merchant has come. Those in a village are at its end.
    fn merchant_come(&self, m: &Merchant) -> f64 {
        if m.left == 0 {
            return 1.0;
        }
        let days = f64::from(m.days - m.left) + f64::from(self.owed.clamp(0.0, 1.0));
        (days / f64::from(m.days)).min(1.0)
    }

    /// The merchants, for the map, and those who have left their homes.
    pub fn merchants(&self) -> Vec<Caravan> {
        let all = self.county.merchants().iter().zip(0..);
        let caravan = |(m, id): (&Merchant, u32)| {
            let (towns, share) = self.on_foot(&self.legs_now(m.from, m.to), self.merchant_come(m)).unwrap_or_default();
            Caravan { id, towns, share, market: m.is_in().map(|k| self.villages[k].hearth), laden: m.load() > 0 }
        };
        all.map(caravan).chain(self.wanderers()).collect()
    }

    /// The village the player is looking after now.
    fn town(&self) -> &Town {
        &self.county.towns[self.here]
    }

    fn plots(&self) -> &[Plot] {
        &self.villages[self.here].plots
    }

    /// Turns to a village and takes the camera there.
    fn go_to(&mut self, village: usize) {
        self.all = false;
        self.turn_to(village);
        self.desk.away = false;
        self.go_to_place(self.home());
    }

    /// Turns to another village, wherever the camera is.
    fn turn_to(&mut self, village: usize) {
        if village != self.here && village < self.villages.len() {
            self.here = village;
            self.hover = None;
            self.put_tool_away();
        }
    }

    /// Where the village turned to is.
    pub fn home(&self) -> DVec2 {
        self.villages[self.here].hearth
    }

    /// The same for the renderer, by its number there.
    pub fn home_settlement(&self) -> usize {
        self.villages[self.here].settlement
    }

    /// Says what climate the last village lies in, which for now decides how its people like
    /// things to look.
    pub fn set_climate(&mut self, climate: Climate) {
        if let Some(v) = self.villages.last_mut() {
            (v.climate, v.dress) = (climate, climate.into());
        }
    }

    /// How many days have passed in all.
    fn today(&self) -> u64 {
        // Another player's towns may be a day ahead.
        self.county.towns[self.county.seat()].tick
    }

    /// What the world round the towns shows of the year.
    pub fn season(&self) -> crate::cdlod::season::Season {
        crate::cdlod::season::Season::of_day(self.today(), SEASON_DAYS)
    }

    /// Lets `dt` seconds pass.
    pub fn advance(&mut self, dt: f32) {
        // Nobody holds up others with their cards.
        let passing = self.passing().filter(|_| self.is_shared() || !self.cards_wait());
        let behind = self.days_behind();
        if passing.is_none() && behind == 0 {
            self.scouts_go(dt);
            return;
        }
        let (days, pace) = passing.unwrap_or_default();
        self.people_s += f64::from(dt.min(0.25) * pace);
        self.owed += dt * days;
        if behind > 0 {
            self.owed = behind as f32;
        }
        for _ in 0..MOST_DAYS {
            if self.owed < 1.0 {
                break;
            }
            self.owed -= 1.0;
            let news = self.county.step();
            self.tell_others(&news.delivered);
            // What goes on at a neighbour's is its own affair.
            for (village, e) in news.events {
                if self.county.is_players(village) {
                    self.note(village, e);
                }
            }
            for d in news.deals {
                if !self.county.is_players(d.village) {
                    continue;
                }
                let did = if d.bought { "A merchant bought" } else { "A merchant sold us" };
                let text = format!("{did} {} for {}", list(&d.goods), coins(d.coins));
                self.write(d.village, text, Tone::Trade);
            }
            for r in news.asked {
                let text = format!("They ask for {} {}, and pay {} for each", r.amount, good_name(r.good).to_lowercase(), coins(r.pays));
                self.write(r.village, text, Tone::Trade);
            }
            for d in news.done {
                let day = self.today();
                self.tell(day, format!("It is done, as you decreed: {}", hall::lower_first(&decrees::decree_name(d))), Tone::Good);
            }
            for (kind, [a, b]) in news.roads {
                let name = |k: usize| self.villages[k].name.trim_end_matches(NEIGHBOUR);
                let text = if kind == RoadKind::Lane { format!("A new boat sails between {} and {}", name(a), name(b)) } else { format!("The road from {} to {} is a cart road now. Goods go {CARTS_GO_FURTHER} times as fast", name(a), name(b)) };
                self.write(if self.county.is_players(a) { a } else { b }, text, Tone::Good);
            }
            for d in news.delivered.into_iter().filter(|d| !d.for_works) {
                if !self.county.is_players(d.to) {
                    let paid = if d.pays > 0 { format!(", and paid {}", coins(d.pays)) } else { String::new() };
                    let text = format!("{} got {} {}{paid}", self.villages[d.to].name, d.amount, good_name(d.good).to_lowercase());
                    self.write(d.from, text, Tone::Good);
                    continue;
                }
                let what = format!("{} {} came from {}", d.amount, good_name(d.good).to_lowercase(), self.villages[d.from].name);
                self.write(d.to, what, Tone::Good);
            }
            for (village, change) in news.changed {
                self.heard(village, change);
            }
            for heard in news.heard {
                self.council_heard(heard);
            }
            for stir in news.stirs {
                self.region_heard(stir);
            }
            for wrought in news.works {
                self.works_heard(wrought);
            }
            self.scouts_heard(news.scouts);
            self.refugees_heard(news.refugees);
            self.note_rank();
            self.judge_ambitions();
            if self.turn_is_over() || self.evening() || self.cards_wait() && !self.is_shared() {
                self.owed = 0.0;
                break;
            }
        }
        // What could not be caught up with is let go.
        self.owed = self.owed.min(1.0);
        self.scouts_go(dt);
    }

    /// The parcels that should look different from last time, for `CdlodRenderer::set_parcel`:
    /// the settlement, the parcel and how it is.
    pub fn changes(&mut self) -> Vec<(usize, usize, ParcelState)> {
        let mut out = Vec::new();
        for (k, (v, town)) in self.villages.iter_mut().zip(&self.county.towns).enumerate() {
            let green = work_level(wrought(&self.county, Work::Granary, k), GREEN_LEVEL, GRANARY_LEVEL);
            if green != v.green {
                v.green = green;
                out.push((v.settlement, 0, ParcelState::sound(Purpose::Square, green)));
            }
            let cathedral = work_level(wrought(&self.county, Work::Cathedral, k), 100, CATHEDRAL_LEVEL);
            let church = town.finished(BuildingKind::Church).next().map(|(id, _)| id);
            for p in &mut v.plots {
                let now = match town.building_on(p.id()) {
                    Some((id, b)) => {
                        let yard = town.yard_on(p.id()).and_then(yard_look);
                        let as_built = look(&b, town.is_ruin(&b), town.hall());
                        let level = if Some(id) == church { cathedral } else { as_built.level };
                        ParcelState { yard, level, ..as_built }
                    }
                    None => ParcelState { level: 0, yard: None, ..p.shown },
                };
                if now != p.shown {
                    p.shown = now;
                    out.push((v.settlement, p.site.parcel, now));
                }
            }
        }
        out
    }

    /// How many fishing boats each settlement has out, and round where: some for each dock with
    /// anybody to sail them, wherever they are sent.
    pub fn boats(&self) -> Vec<(usize, usize, DVec2)> {
        let of = |v: &Village, t: &Town| {
            let ground = t.fishes().and_then(|w| v.grounds.iter().find(|g| g.parcel == w.id.0))?;
            let docks = t.finished(BuildingKind::Dock).count() * BOATS;
            Some((v.settlement, docks.min(t.workers(Job::Fisher) as usize), ground.at))
        };
        self.villages.iter().zip(&self.county.towns).filter_map(|(v, t)| of(v, t)).collect()
    }

    /// The water under the pointer, of those that boats from here can fish.
    fn ground_near(&self, at: DVec2) -> Option<usize> {
        let away = |g: &Fishing| g.at.distance(at);
        let all = self.villages[self.here].grounds.iter().enumerate();
        all.filter(|(_, g)| away(g) < GROUND_M).min_by(|a, b| away(a.1).total_cmp(&away(b.1))).map(|(k, _)| k)
    }

    /// Marks the waters there are to fish, while one is being chosen or a dock's card is open.
    fn mark_grounds(&self, painter: &egui::Painter, pen: Pen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        let picks = self.tool == Some(Tool::Fish);
        let at_dock = self.picked.and_then(|p| self.town().building_on(p)).is_some_and(|(_, b)| b.kind == BuildingKind::Dock);
        if !(picks || at_dock && self.tool.is_none()) {
            return;
        }
        let now = self.town().fishes().map(|w| w.id);
        for (k, (g, w)) in self.villages[self.here].grounds.iter().zip(waters_of_all(&self.villages[self.here].grounds)).enumerate() {
            let chosen = now == Some(w.id);
            if !picks && !chosen {
                continue;
            }
            let hot = self.ground == Some(k);
            let ring: Vec<_> = (0..48).map(|i| to_screen(g.at + DVec2::from_angle(f64::from(i) * std::f64::consts::TAU / 48.0) * GROUND_M)).collect();
            let colour = if chosen { GOOD } else { FREE };
            painter.add(egui::Shape::convex_polygon(ring, colour.gamma_multiply(if hot { 0.35 } else { 0.15 }), egui::Stroke::new(if hot { 3.0 } else { 1.5 }, colour)));
            let text = format!("{} meat a day for each dock, {:.1} km{}", w.catch().of(BuildingKind::Dock.output()), g.metres / 1000.0, if chosen { ". Boats fish here" } else { "" });
            label(painter, pen, to_screen(g.at), text, if chosen { Tone::Good } else { Tone::Trade });
        }
    }

    pub fn people_s(&self) -> f64 {
        self.people_s
    }

    /// Who is to be seen in each settlement where that has changed.
    pub fn new_folk(&mut self) -> Vec<(usize, Vec<Folk>)> {
        let all = self.villages.iter_mut().zip(&self.county.towns);
        all.filter_map(|(v, town)| Some((v.settlement, v.new_folk(town)?))).collect()
    }

    fn note(&mut self, village: usize, e: Event) {
        let (text, tone) = match e {
            Event::Finished { kind: BuildingKind::Dock, .. } if self.county.towns[village].boats_lie_idle() && !self.county.towns[village].fishing_waters().is_empty() => ("Dock finished. Click it to send its boats out to fish".to_string(), Tone::Good),
            Event::Finished { kind, .. } => (format!("{} finished", building_name(kind)), Tone::Good),
            Event::WorkshopReady { kind } => (format!("{} behind a townhouse is ready", workplace::yard_name(kind)), Tone::Good),
            Event::RanOut { good } => (format!("The village ran out of {}", good_name(good).to_lowercase()), Tone::Poor),
            Event::CouldNotPay => ("The treasury could not pay everybody in full".to_string(), Tone::Poor),
            Event::HuntedOut => ("The last of the game was killed: the cabins are left to ruin".to_string(), Tone::Poor),
            Event::Learnt => ("Somebody learnt to read and write".to_string(), Tone::Good),
            Event::Rose { count: 1 } => ("Somebody became a townsperson".to_string(), Tone::Good),
            Event::Rose { count } => (format!("{count} peasants became townsfolk"), Tone::Good),
            Event::Arrived => ("Somebody moved in".to_string(), Tone::Good),
            Event::Left => ("Somebody left: life here was too hard".to_string(), Tone::Poor),
            Event::Refused { why, .. } => (refusal(why, &self.county.towns[village]), Tone::Fair),
            Event::CameForward => ("Some of the people here would keep the guild hall".to_string(), Tone::Good),
            Event::Kept { order, why } => (self.what_was_done(village, order, why), Tone::Trade),
            Event::HallGrew { duty } => (format!("The hall has a new room, for {}", duty_name(duty)), Tone::Good),
            Event::LeaderKeepsHall => (format!("The guild hall stands, and {} looks after everything here", self.keepers_name(village)), Tone::Good),
            Event::BecameMayor => (format!("{} is mayor, and the guild hall a town hall", self.keepers_name(village)), Tone::Good),
            Event::BecameGovernor => (format!("{} is governor, and has a say in other towns", self.keepers_name(village)), Tone::Good),
            Event::HallRaised { grade } => (format!("Your capital has a {} now", realm::grade_name(grade)), Tone::Good),
            Event::HallGrewWing => ("The hall has a new range, for the towns that are governed from here".to_string(), Tone::Good),
        };
        self.write(village, text, tone);
    }

    /// Puts a line in the log, with the village's name if there are more.
    fn write(&mut self, village: usize, text: String, tone: Tone) {
        let text = if self.villages.len() > 1 { format!("{}: {text}", self.villages[village].name) } else { text };
        self.log_it(Told { day: self.county.towns[village].tick, text, tone, village: Some(village) });
    }

    /// The same, of what is no village's.
    fn tell(&mut self, day: u64, text: String, tone: Tone) {
        self.log_it(Told { day, text, tone, village: None });
    }

    fn log_it(&mut self, what: Told) {
        self.desk.news = true;
        self.log.push(what);
        if self.log.len() > LOG_KEPT {
            self.log.remove(0);
        }
    }

    fn order(&mut self, c: Command) {
        self.order_in(self.here, c);
    }

    /// The pointer is over this place on the ground, or not over the world at all.
    pub fn point_at(&mut self, at: Option<DVec2>) {
        // The nearest, as places can lie over each other.
        let away = |s: &Spot| at.map(|at| s.place.hearth.distance(at)).filter(|d| *d < MARK_M);
        let known = self.search.places.iter().enumerate().filter(|p| self.knows(p.1.place.hearth));
        let under = known.filter_map(|(k, p)| Some((k, away(p)?)));
        self.search.hover = under.min_by(|a, b| a.1.total_cmp(&b.1)).map(|p| p.0);
        if self.tool == Some(Tool::Found) {
            let s = &mut self.search;
            let next_door = |p: &DVec2| s.ratings.iter().any(|(c, _)| (*c - *p).abs().max_element() <= CELL_HALF_M);
            let to = at.filter(next_door);
            let rested = s.pointer.zip(to).is_some_and(|(a, b)| a.distance(b) < SAME_M);
            if rested {
                s.rests += 1;
            } else {
                (s.pointer, s.rests, s.wanted) = (to, 0, false);
            }
        }
        self.point_at_towns(at);
        self.ground = at.filter(|_| self.tool == Some(Tool::Fish)).and_then(|at| self.ground_near(at));
        // A new village is no matter of plots.
        let Some(p) = at.filter(|_| !matches!(self.tool, Some(Tool::Found | Tool::Fish)) && !self.desk.away && !self.is_private()) else {
            self.hover = None;
            return;
        };
        // Farmland reaches in a little under the plots beside it: where two lie over each
        // other it is the one the tool can be used on, or else the one something stands on.
        let there = |k: &usize| self.town().has_plot(self.plots()[*k].id());
        let under = (0..self.plots().len()).filter(|k| there(k) && holds(&self.plots()[*k].site.outline, p));
        self.hover = under.max_by_key(|k| {
            let plot = &self.plots()[*k];
            let built = self.town().building_on(plot.id()).is_some();
            (self.is_usable(plot), built, !plot.site.is_field(), std::cmp::Reverse(*k))
        });
    }

    /// Whether the tool in hand can be used on a plot.
    fn is_usable(&self, p: &Plot) -> bool {
        match self.tool {
            Some(Tool::Build(kind)) => self.town().can_build(p.id(), kind).is_ok(),
            Some(Tool::Demolish) => self.town().can_demolish(p.id()).is_ok(),
            Some(Tool::Found | Tool::Fish) | None => false,
        }
    }

    /// A click on the world: whatever the tool in hand does to the plot under the pointer, or
    /// without one, the card of the building there.
    pub fn click(&mut self) {
        if self.click_town() {
            return;
        }
        if self.tool == Some(Tool::Found) && (self.search.hover.is_some() || self.search.pointer.is_some()) {
            // Things may have changed since the tool was picked up.
            self.refusal = self.county.can_found(self.here).err().map(cannot_found);
            if self.refusal.is_none() {
                self.search.chosen = self.search.hover.map(Chosen::Found);
                self.search.wanted = self.search.chosen.is_none();
                let same = |t: &Trial| self.search.pointer.is_some_and(|p| p.distance(t.at) <= SAME_M);
                if self.search.trial.as_ref().is_some_and(same) {
                    self.settle_on_trial();
                }
            }
        }
        let Some(tool) = self.tool else { return self.pick() };
        if tool == Tool::Fish {
            if let Some(g) = self.ground.and_then(|k| self.villages[self.here].grounds.get(k)) {
                let water = Some(WaterId(g.parcel));
                self.order(Command::Fish { water });
                self.tool = None;
                // Back to the dock it was chosen from.
                let dock = self.picked.and_then(|p| self.plots().iter().find(|o| o.id() == p)).map(|p| p.site.middle);
                self.go_to_place(dock.unwrap_or(self.home()));
            }
            return;
        }
        let Some(at) = self.hover else { return };
        let plot = self.plots()[at].id();
        self.order(match tool {
            Tool::Build(kind) => Command::Build { plot, kind },
            Tool::Demolish => Command::Demolish { plot },
            Tool::Found | Tool::Fish => return,
        });
    }

    pub fn put_tool_away(&mut self) {
        self.ground = None;
        self.tool = None;
        self.picked = None;
        self.refusal = None;
        self.search = Search::default();
    }

    pub fn keys(&mut self, i: &egui::InputState) {
        if self.has_moment() && !self.ambitions_wait() {
            if i.key_pressed(egui::Key::Escape) {
                self.end_moment();
            }
            return;
        }
        if self.cards_wait() {
            if i.key_pressed(egui::Key::C) || i.key_pressed(egui::Key::Escape) {
                self.put_ambitions_down();
            }
            return;
        }
        if i.key_pressed(egui::Key::C) {
            self.turn_up_ambitions();
        }
        if i.key_pressed(egui::Key::Space) {
            self.pause_or_go_on();
        }
        if self.is_by_turns() && i.key_pressed(egui::Key::Enter) {
            self.next();
        }
        let keys = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4];
        for (n, key) in keys.into_iter().enumerate().take(self.speeds().len()) {
            if i.key_pressed(key) {
                self.go_on(n);
            }
        }
        if i.key_pressed(egui::Key::L) {
            self.open = !self.open;
        }
        if i.key_pressed(egui::Key::B) {
            self.fold_drawer();
        }
        if i.key_pressed(egui::Key::N) {
            self.labels = !self.labels;
        }
        if i.key_pressed(egui::Key::M) {
            self.next_view();
        }
        if i.key_pressed(egui::Key::V) {
            self.go_to((self.here + 1) % self.villages.len());
        }
        // On a computer, zooming out does it.
        if i.key_pressed(egui::Key::T) && i.content_rect().width() < NARROW {
            if self.is_at_all() { self.all = false } else { self.turn_to_all() }
        }
        if i.key_pressed(egui::Key::Escape) && !self.put_scouts_away() {
            self.put_tool_away();
        }
    }

    /// Plots the tool in hand can be used on, names of what stands there, and what is under
    /// the pointer. `to_screen` says where a place on the ground is drawn. From `far` off, only
    /// what the tool in hand needs.
    pub fn overlay(&self, painter: &egui::Painter, pen: Pen, far: bool, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        if self.desk.away {
            return;
        }
        self.mark_grounds(painter, pen, &to_screen);
        let outline = |p: &Plot| p.site.outline.iter().map(|c| to_screen(*c)).collect::<Vec<_>>();
        for (k, plot) in self.plots().iter().enumerate() {
            let on = self.town().building_on(plot.id()).map(|(_, b)| b);
            let usable = self.is_usable(plot);
            let hovered = self.hover == Some(k) || self.picked == Some(plot.id());
            if usable || (hovered && (on.is_some() || self.tool.is_some())) {
                let p = pen.p;
                let bright = |colour: egui::Color32| (colour, colour.gamma_multiply(if hovered { 0.3 } else { 0.12 }));
                let (line, fill) = match (usable, self.tool) {
                    (true, Some(Tool::Demolish)) | (false, Some(_)) => bright(POOR),
                    (true, _) => (p.plot_line, if hovered { p.plot_hot } else { p.plot }),
                    (false, None) => bright(egui::Color32::WHITE),
                };
                let stroke = egui::Stroke::new(if hovered { p.width + 1.0 } else { p.width }, line);
                painter.add(egui::Shape::convex_polygon(outline(plot), fill, stroke));
            }
            // How good a place it would be, where that differs.
            if let (true, true, Some(Tool::Build(kind))) = (usable, hovered, self.tool)
                && let Some(good) = kind.makes().filter(|_| kind.ground() == Ground::Village && kind.uses().is_empty())
            {
                let suits = self.town().suits(plot.id(), kind);
                let makes = suits.of(kind.output());
                label(painter, pen, to_screen(plot.site.middle), format!("{makes} {} a day here", good_name(good).to_lowercase()), Tone::Trade);
            }
            if usable && hovered && self.tool == Some(Tool::Build(BuildingKind::House)) {
                let land = self.town().spare_land(plot.id());
                let (text, tone) = if land < LEAST_LAND { ("No room for a yard".into(), Tone::Plain) } else { (format!("{land} m² for a yard"), Tone::Trade) };
                label(painter, pen, to_screen(plot.site.middle), text, tone);
            }
            if let Some(b) = on.filter(|_| !far && !self.is_private() && (self.labels || hovered)) {
                let ruin = self.town().is_ruin(&b);
                let text = if b.kind == BuildingKind::Urban && b.is_finished() {
                    if !hovered {
                        continue; // what stands in it has names of its own
                    }
                    building_name(b.kind).to_string()
                } else if ruin {
                    format!("Ruined {}", building_name(b.kind).to_lowercase())
                } else if b.is_finished() {
                    self.standing_name(b.kind).to_string()
                } else {
                    format!("{} {}%", building_name(b.kind), b.progress().get() / 10)
                };
                let tone = if b.is_finished() && !ruin { Tone::Plain } else { Tone::Fair };
                label(painter, pen, to_screen(plot.site.middle), text, tone);
            }
        }
    }

    /// The other villages, the places for new ones, and how far goods on the road have come. From
    /// `far` off every village has its name with how many live there and how happy they are, and
    /// goods are left out. Names and goods are only there while `labels` is on.
    pub fn far_overlay(&self, painter: &egui::Painter, pen: Pen, far: bool, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        self.courses_mark(painter, &to_screen);
        // The parcels next door.
        rated_ground(painter, &self.search.ratings, &to_screen);
        for (k, (v, t)) in self.villages.iter().zip(&self.county.towns).enumerate().filter(|(_, (v, _))| self.labels && self.knows(v.hearth)) {
            let ours = self.county.is_players(k);
            if far {
                village_label(painter, pen.dressed(v.dress), to_screen(v.hearth), &v.name, (!self.is_closed(k)).then_some(t), ours);
            } else if k != self.here || self.desk.away {
                label(painter, pen, to_screen(v.hearth), v.name.clone(), Tone::Plain);
            }
        }
        let ring = |at: DVec2, r: f64| {
            let to = |i: u32| at + DVec2::from_angle(f64::from(i) * std::f64::consts::TAU / 48.0) * r;
            (0..48).map(|i| to_screen(to(i))).collect::<Vec<_>>()
        };
        let mark = |at: DVec2, width: f32, fill: f32| {
            let stroke = egui::Stroke::new(width, FREE);
            painter.add(egui::Shape::convex_polygon(ring(at, MARK_M), FREE.gamma_multiply(fill), stroke));
        };
        for (k, s) in self.search.places.iter().enumerate() {
            if self.search.hover != Some(k) {
                mark(s.place.hearth, 1.5, 0.15);
                label(painter, pen, to_screen(s.place.hearth), s.name(), Tone::Trade);
            }
        }
        // Until the pointer is there and it is known what the village would be like.
        for (at, metres) in self.search.across.iter().filter(|a| self.search.pointer.is_none_or(|p| p.distance(a.0) > MARK_M)) {
            mark(*at, 1.5, 0.15);
            label(painter, pen, to_screen(*at), format!("By boat · {:.0} km", (metres / 1000.0).max(1.0)), Tone::Trade);
        }
        // Last, to lie over the others: the village there would be, and more about it.
        let over = |at: DVec2| to_screen(at) - egui::vec2(0.0, 46.0);
        if let Some(s) = self.search.hover.and_then(|k| self.search.places.get(k)) {
            plan(painter, s, true, &to_screen);
            label(painter, pen, over(s.place.hearth), s.details(), Tone::Trade);
        } else if let Some(t) = self.search.trial.as_ref().filter(|_| self.search.pointer.is_some()) {
            if let Some(s) = &t.spot {
                plan(painter, s, t.why_not.is_none(), &to_screen);
            }
            let at = t.spot.as_ref().map_or(t.at, |s| s.place.hearth);
            match (t.why_not, &t.spot) {
                (Some(why), _) => label(painter, pen, over(at), no_room(why), Tone::Poor),
                (None, Some(s)) => label(painter, pen, over(at), s.details(), Tone::Trade),
                _ => {}
            }
        }
        if self.labels {
            self.settlers_mark(painter, pen, &to_screen);
            self.bound_mark(painter, pen, &to_screen);
            self.refugees_mark(painter, pen, &to_screen);
        }
        if far || !self.labels {
            return;
        }
        for (k, s) in self.county.shipments().iter().enumerate() {
            let legs = self.legs(s.from, &s.way);
            // Those on the water are read where the boat is.
            if self.on_foot(&legs, self.come(s)).is_none() {
                continue;
            }
            let at = self.place(&legs, self.come(s));
            if !self.knows(at) {
                continue;
            }
            // Loads sent together would lie on each other.
            let same = |o: &&Shipment| (o.from, o.to, o.left) == (s.from, s.to, s.left);
            let row = self.county.shipments()[..k].iter().filter(same).count();
            let text = format!("{} {} to {}", s.amount, good_name(s.good).to_lowercase(), self.villages[s.to].name);
            label(painter, pen, to_screen(at) + egui::vec2(0.0, row as f32 * 20.0), text, Tone::Trade);
        }
        for (at, text) in self.at_sea.iter().filter(|s| self.knows(s.0)) {
            label(painter, pen, to_screen(*at) + egui::vec2(0.0, 34.0), text.clone(), Tone::Trade);
        }
        for (k, l) in self.county.waiting().iter().enumerate() {
            let row = self.county.waiting()[..k].iter().filter(|o| o.from == l.from).count();
            let text = format!("{} {} wait for the road to {}", l.amount, good_name(l.good).to_lowercase(), self.villages[l.to].name);
            // Under the village, clear of its name and the merchants over it.
            label(painter, pen, to_screen(self.villages[l.from].hearth) + egui::vec2(0.0, 45.0 + row as f32 * 20.0), text, Tone::Trade);
        }
        for (k, m) in self.county.merchants().iter().enumerate() {
            // Nobody is seen aboard a boat.
            if m.left > 0 && self.on_foot(&self.legs_now(m.from, m.to), self.merchant_come(m)).is_none() {
                continue;
            }
            let on_road = || self.place(&self.legs_now(m.from, m.to), self.merchant_come(m));
            let at = m.is_in().map_or_else(on_road, |k| self.villages[k].hearth);
            if !self.knows(at) {
                continue;
            }
            // Several may be in a village: over its name, and clear of the people at the fire.
            let same = |o: &&Merchant| m.left == 0 && (o.to, o.left) == (m.to, 0);
            let row = self.county.merchants()[..k].iter().filter(same).count();
            let up = if m.left == 0 { -45.0 - row as f32 * 20.0 } else { 0.0 };
            let text = if m.left == 0 { "Merchant".to_string() } else { format!("Merchant to {}", self.villages[m.to].name) };
            label(painter, pen, to_screen(at) + egui::vec2(0.0, up), text, Tone::Plain);
        }
    }

    /// The courses of the boats, dotted faintly over the water: clearer ahead of them than behind.
    fn courses_mark(&self, painter: &egui::Painter, to_screen: &impl Fn(DVec2) -> egui::Pos2) {
        const APART: f32 = 17.0;
        // The points are 5 m apart.
        const BOAT: usize = 5;
        for (points, passed) in &self.courses {
            let mut last = None::<egui::Pos2>;
            for (k, p) in points.iter().enumerate() {
                let at = to_screen(*p);
                // As far apart whatever the scale, and none under the boat.
                if last.is_some_and(|l| l.distance(at) < APART) || k.abs_diff(*passed) < BOAT {
                    continue;
                }
                last = Some(at);
                if painter.clip_rect().contains(at) {
                    let strength = if k > *passed { 0.7 } else { 0.28 };
                    painter.circle_filled(at, 2.2, egui::Color32::WHITE.gamma_multiply(strength));
                }
            }
        }
    }

    /// Whether a kind of building is any good to this village: the player has come to it, the parcel
    /// has what it needs, and for a cider press there is fruit, from here or elsewhere.
    fn has_use_for(&self, k: BuildingKind) -> bool {
        let t = self.town();
        let fruit = || t.has(Resource::Fruit) || t.stock().get(Good::Fruit) > 0 || t.places(Job::CiderMaker) > Some(0);
        let shore = k != BuildingKind::Dock || self.plots().iter().any(|p| p.site.kind == SiteKind::Shore);
        shore && k.stage() <= t.stage() && k.needs().is_none_or(|r| t.has(r)) && (k != BuildingKind::CiderPress || fruit())
    }
}

/// The plots of a village, as the rules know them.
fn plots_of(v: &PlayedVillage, trees: impl Fn(DVec2) -> f64) -> Vec<sim::town::Plot> {
    // The sim has no fractions of a metre, and only distances matter to it.
    let plot = |s: &Site| {
        let at = (s.middle - v.hearth).round();
        sim::town::Plot {
            id: PlotId(s.parcel as u32),
            ground: match s.kind {
                SiteKind::Plot => Ground::Village,
                SiteKind::Field => Ground::Field,
                SiteKind::Shore => Ground::Shore,
            },
            at: (at.x as i32, at.y as i32),
            trees: Permille::new((trees(s.middle).clamp(0.0, 1.0) * 1000.0).round() as u16),
            within: s.within.map(|f| PlotId(f as u32)),
            spare_m2: s.spare_m2.round() as u32,
        }
    };
    v.sites.iter().map(plot).collect()
}

/// The waters that boats from a village can fish, as the rules know them.
fn waters_of(v: &PlayedVillage) -> Vec<Water> {
    waters_of_all(&v.grounds)
}

fn waters_of_all(grounds: &[Fishing]) -> Vec<Water> {
    grounds.iter().map(|g| Water { id: WaterId(g.parcel), metres: g.metres.round() as u32 }).collect()
}

/// What it takes to found a village, in words.
fn founding_cost() -> String {
    let goods = FOUNDING_GOODS.map(|(g, n)| format!("{n} {}", good_name(g).to_lowercase()));
    format!("{} and {FIRST_PEOPLE} idle people", goods.join(", "))
}

/// The names of resources, or nothing if there are none.
fn resource_names(has: Resources) -> String {
    let names = Resource::ALL.into_iter().filter(|r| has.has(*r)).map(resource_name);
    names.collect::<Vec<_>>().join(", ")
}

/// What there is to say about land: its soil, and its resources if it has any.
pub fn land_names(has: Resources) -> String {
    let (soil, names) = (soil_name(has.soil()), resource_names(has));
    if names.is_empty() { soil.into() } else { format!("{soil}, {names}") }
}

fn soil_name(s: Soil) -> &'static str {
    match s {
        Soil::Poor => "poor soil",
        Soil::Fair => "fair soil",
        Soil::Rich => "rich soil",
    }
}

/// What farms make of it.
fn soil_gives(s: Soil) -> String {
    match s.grows() / 10 {
        100 => "the usual harvest".into(),
        n if n < 100 => format!("{}% less grain", 100 - n),
        n => format!("{}% more grain", n - 100),
    }
}

fn resource_name(r: Resource) -> &'static str {
    match r {
        Resource::Fish => "fish",
        Resource::Hunt => "hunt",
        Resource::Fruit => "fruit",
        Resource::Stone => "stone",
        Resource::Iron => "iron",
    }
}

/// Land by how a village would lie there.
pub fn rated_ground(painter: &egui::Painter, ratings: &[(DVec2, Lies)], to_screen: impl Fn(DVec2) -> egui::Pos2) {
    let mut ground = egui::Mesh::default();
    for (at, lies) in ratings {
        let colour = match lies {
            Lies::Well => GOOD,
            Lies::Tightly => FAIR,
            Lies::Badly => POOR,
        };
        let first = ground.vertices.len() as u32;
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            ground.colored_vertex(to_screen(*at + DVec2::new(x, y) * CELL_HALF_M), colour.gamma_multiply(0.32));
        }
        ground.add_triangle(first, first + 1, first + 2);
        ground.add_triangle(first, first + 2, first + 3);
    }
    painter.add(ground);
}

/// Draws a village that could be founded, or could not.
pub fn plan(painter: &egui::Painter, s: &Spot, can_be: bool, to_screen: impl Fn(DVec2) -> egui::Pos2) {
    let p = &s.place.plan;
    let on_screen = |line: &[DVec2]| line.iter().map(|q| to_screen(*q)).collect::<Vec<_>>();
    let of = |colour| if can_be { colour } else { POOR };
    for f in &p.fields {
        painter.add(egui::Shape::closed_line(on_screen(f), egui::Stroke::new(1.0, of(GOOD).gamma_multiply(0.7))));
    }
    for s in &p.streets {
        painter.add(egui::Shape::line(on_screen(s), egui::Stroke::new(3.0, egui::Color32::from_rgb(235, 220, 190))));
    }
    for (hut, path) in &p.docks {
        painter.add(egui::Shape::line(on_screen(path), egui::Stroke::new(2.0, of(WATER))));
        painter.add(egui::Shape::convex_polygon(on_screen(hut), of(WATER).gamma_multiply(0.45), egui::Stroke::new(1.0, of(WATER))));
    }
    for plot in &p.plots {
        let colour = of(FREE);
        painter.add(egui::Shape::convex_polygon(on_screen(plot), colour.gamma_multiply(0.45), egui::Stroke::new(1.0, colour)));
    }
    painter.add(egui::Shape::convex_polygon(on_screen(&p.green), of(FAIR).gamma_multiply(0.7), egui::Stroke::new(1.5, of(FAIR))));
}

pub fn no_room(why: NoRoom) -> String {
    match why {
        NoRoom::Elsewhere => "Neither next door nor by water that boats get to".into(),
        NoRoom::Water => "Too wet here".into(),
        NoRoom::Near => "Too near another village".into(),
        // Only what is missing.
        NoRoom::Cramped(plots, _) if plots < LEAST_PLOTS => format!("Too cramped: room for {plots} of the {LEAST_PLOTS} buildings it takes"),
        NoRoom::Cramped(_, fields) => format!("Too cramped: room for {fields} of the {LEAST_FIELDS} fields it takes"),
        NoRoom::Road => "There is a road in the way".into(),
        NoRoom::Unreached => "No road can get here, and no boat has a shore to land on".into(),
    }
}

fn not_improved(why: ImproveError) -> String {
    match why {
        ImproveError::NotYours => "It is not your village".into(),
        ImproveError::NoRoad => "No road goes straight there".into(),
        ImproveError::Done => "It is one already, or soon will be".into(),
        ImproveError::NotEnough { good, needs } => format!("It takes {needs} {}", good_name(good).to_lowercase()),
    }
}

fn no_boat(why: BoatError) -> String {
    match why {
        BoatError::NotYours => "It is not your village".into(),
        BoatError::NoLane => "No water that carries boats goes there".into(),
        BoatError::NoDock => "That takes a finished dock at both ends".into(),
        BoatError::Busy => "One is being built".into(),
        BoatError::Enough => format!("{MOST_BOATS} are as many as the docks can take"),
        BoatError::NotEnough { good, needs } => format!("It takes {needs} {}", good_name(good).to_lowercase()),
    }
}

fn cannot_found(why: FoundError) -> String {
    match why {
        FoundError::UnknownVillage => "There is no village to found it from".into(),
        FoundError::NotYours => "This village is not yours".into(),
        FoundError::TooFewPeople { needs } => format!("That takes {needs} people"),
        FoundError::TooFewIdle { needs } => format!("That takes {needs} idle people"),
        FoundError::NoDock => "That takes a finished dock, for their boat".into(),
        FoundError::NobodyLeft => "Nobody would be left here: it takes one more person".into(),
        FoundError::NotEnough { good, needs } => format!("That takes {needs} {}", good_name(good).to_lowercase()),
    }
}

/// How much of the land round a place is wooded: the share of the renderer's tree sites that
/// hold a tree (`tree_at` in forest_map.wgsl), averaged over the 200 m round it.
pub fn trees_round(t: &Terrain, cell_m: f64, at: DVec2) -> f64 {
    const N: i32 = 4;
    let (mut sum, mut n) = (0.0, 0.0);
    for (x, y) in (-N..=N).flat_map(|y| (-N..=N).map(move |x| (x, y))) {
        let off = DVec2::new(f64::from(x), f64::from(y)) / f64::from(N);
        if off.length_squared() > 1.0 {
            continue;
        }
        let cell = ((at + off * 200.0) / cell_m).floor();
        let canopy = t.index(cell.x as i64, cell.y as i64).map_or(0.0, |i| f64::from(t.canopy[i]) / 255.0);
        let s = ((canopy - 0.03) / (0.72 - 0.03)).clamp(0.0, 1.0);
        sum += s * s * (3.0 - 2.0 * s);
        n += 1.0;
    }
    sum / n
}

/// A few words on the ground, on a slip of the ledger's paper so that they can be read on anything.
pub fn label(painter: &egui::Painter, pen: Pen, at: egui::Pos2, text: String, tone: Tone) {
    label_in(painter, pen, at, text, pen.p.tone(tone));
}

fn label_in(painter: &egui::Painter, pen: Pen, at: egui::Pos2, text: String, colour: egui::Color32) {
    let galley = painter.layout_no_wrap(text, pen.font(Face::Text, 16.0), colour);
    let at = egui::Align2::CENTER_CENTER.anchor_size(at, galley.size());
    slip(painter, pen, at.expand2(egui::vec2(6.0, 1.0)));
    painter.galley(at.min, galley, colour);
}

fn slip(painter: &egui::Painter, pen: Pen, at: egui::Rect) {
    painter.rect(at, 0.0, pen.p.page, egui::Stroke::new(pen.p.width / 2.0, pen.p.line), egui::StrokeKind::Outside);
}

/// A village seen from far off: its name, and under it how many live there and how happy they are.
/// One that is not the player's is dim. Of another player's nothing more is known.
fn village_label(painter: &egui::Painter, pen: Pen, at: egui::Pos2, name: &str, t: Option<&Town>, ours: bool) {
    let only = (!ours).then_some(pen.p.dim);
    let title = only.unwrap_or(pen.p.ink);
    let name = painter.layout_no_wrap(name.to_string(), pen.font(Face::Title, 23.0), title);
    let (text, tone) = match t {
        None => ("Another player's".to_string(), Tone::Plain),
        Some(t) if t.population() == 0 => ("Nobody lives here".to_string(), Tone::Poor),
        Some(t) => {
            let happy = t.happiness();
            (format!("{} people · {}% happy", t.population(), happy.get() / 10), mood_name(Mood::at(happy)).1)
        }
    };
    let colour = only.unwrap_or(pen.p.tone(tone));
    let under = painter.layout_no_wrap(text, pen.font(Face::Text, 16.0), colour);
    let size = egui::vec2(name.size().x.max(under.size().x), name.size().y + under.size().y);
    let all = egui::Align2::CENTER_CENTER.anchor_size(at, size);
    slip(painter, pen, all.expand2(egui::vec2(9.0, 3.0)));
    let left = |w: f32| all.center().x - w * 0.5;
    let below = all.top() + name.size().y;
    painter.galley(egui::pos2(left(name.size().x), all.top()), name, title);
    painter.galley(egui::pos2(left(under.size().x), below), under, colour);
}

/// What is seen of a yard, if there is one.
fn yard_look(y: Yard) -> Option<(Behind, u8)> {
    let what = match y.kind? {
        YardKind::Garden => Behind::Garden,
        YardKind::Pen => Behind::Pen,
        YardKind::FruitTrees => Behind::FruitTrees,
        YardKind::Brewhouse => Behind::Brewhouse,
        YardKind::Smithy => Behind::Smithy,
        YardKind::CraftShop => Behind::CraftShop,
    };
    Some((what, (y.progress().get() / 10).max(1) as u8))
}

/// How far a work of the crown has come in a town: all the way once it is built. It stands there for
/// good, whoever the town belongs to.
fn wrought(county: &County, work: Work, town: usize) -> Permille {
    let project = Project { work, town };
    let built = county.built().iter().any(|b| b.project == project);
    let site = county.site().filter(|s| s.project == project);
    if built { Permille::ONE } else { site.map_or(Permille::ZERO, |s| s.progress()) }
}

/// The level from `from` up to `to` that a work has come to.
fn work_level(share: Permille, from: u8, to: u8) -> u8 {
    from + share.of(u32::from(to - from)) as u8
}

/// How a building looks: what stands on its parcel, and how far it is built up.
/// PLACEHOLDER: all of these are what the renderer happens to have; the art comes later.
/// `grown` is how far the village's hall has come on the way to a town hall, and then to a governor's.
fn look(b: &Building, ruin: bool, hall: Option<&Hall>) -> ParcelState {
    let (purpose, full) = match b.kind {
        // Further on a cottage makes way for a tall tiled house, which is no peasant's.
        BuildingKind::House => (Purpose::Residential, 45),
        BuildingKind::Farm => (Purpose::Farmland, 100),
        BuildingKind::Orchard => (Purpose::Orchard, 100),
        BuildingKind::AnimalFarm => (Purpose::Pasture, 100),
        BuildingKind::WoodcuttersHut => (Purpose::Woodcutter, 100),
        BuildingKind::HuntsmansCabin => (Purpose::Huntsman, 100),
        BuildingKind::Dock => (Purpose::Fishery, 100),
        BuildingKind::Church => (Purpose::Church, 100),
        BuildingKind::TradingPost => (Purpose::Market, 100),
        // At its lowest it is the cottage that it is made out of.
        BuildingKind::Townhouse => (Purpose::Townhouse, 100),
        BuildingKind::Quarry => (Purpose::Quarry, 100),
        BuildingKind::Bakery => (Purpose::Bakery, 100),
        BuildingKind::Brewery => (Purpose::Brewery, 100),
        BuildingKind::Alehouse => (Purpose::Alehouse, 100),
        BuildingKind::Workshop => (Purpose::Workshop, 100),
        BuildingKind::IronMine => (Purpose::Mine, 100),
        BuildingKind::Blacksmith => (Purpose::Blacksmith, 100),
        BuildingKind::Schoolhouse => (Purpose::Schoolhouse, 100),
        BuildingKind::CiderPress => (Purpose::CiderPress, 100),
        BuildingKind::Urban => (Purpose::Urban, 100),
        BuildingKind::GuildHall => (Purpose::Hall, u32::from(HALL_LEVEL)),
    };
    // A plot is pegged out as soon as it is taken.
    let level = match hall.filter(|_| b.kind == BuildingKind::GuildHall && b.is_finished()) {
        Some(h) => hall_level(h),
        None => 1 + b.progress().of(full - 1),
    };
    ParcelState { condition: if ruin { RUIN } else { 100 }, ..ParcelState::sound(purpose, level as u8) }
}

/// How far a finished guild hall has grown.
fn hall_level(h: &Hall) -> u32 {
    let of = |g: Grade| u32::from(if g == Grade::Royal { ROYAL_LEVEL } else { PALACE_LEVEL });
    let first = u32::from(HALL_LEVEL);
    let plain = first + h.grown().of(100 - first) + h.wing().of(u32::from(GOVERNORS_LEVEL) - 100);
    let level = h.grade().map_or(plain, of);
    h.grade_under_way().map_or(level, |(g, share)| level + share.of(of(g) - level))
}

/// How long a road is (m).
fn length_m(road: &[DVec2]) -> u32 {
    road.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>().round() as u32
}

/// The place a share of the way along a line, from 0 to 1.
fn along(line: &[DVec2], share: f64) -> DVec2 {
    let whole: f64 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = whole * share.clamp(0.0, 1.0);
    for w in line.windows(2) {
        let step = w[0].distance(w[1]);
        if left <= step && step > 0.0 {
            return w[0].lerp(w[1], left / step);
        }
        left -= step;
    }
    line.last().copied().unwrap_or_default()
}

/// Goods in words, those there are most of first.
fn list(goods: &Stock) -> String {
    let mut all: Vec<Good> = Good::ALL.into_iter().filter(|g| goods.get(*g) > 0).collect();
    all.sort_by_key(|g| std::cmp::Reverse(goods.get(*g)));
    let each = all.iter().map(|g| format!("{} {}", goods.get(*g), good_name(*g).to_lowercase()));
    each.collect::<Vec<_>>().join(", ")
}

/// Whether a place lies within a shape, whichever way round its corners go.
fn holds(shape: &[DVec2], p: DVec2) -> bool {
    let next = shape.iter().cycle().skip(1);
    let crossed = shape.iter().zip(next).filter(|(a, b)| {
        (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x)
    });
    crossed.count() % 2 == 1
}

fn building_name(k: BuildingKind) -> &'static str {
    match k {
        BuildingKind::House => "House",
        BuildingKind::Farm => "Farm",
        BuildingKind::Orchard => "Orchard",
        BuildingKind::AnimalFarm => "Animal farm",
        BuildingKind::WoodcuttersHut => "Woodcutter's hut",
        BuildingKind::HuntsmansCabin => "Huntsman's cabin",
        BuildingKind::Dock => "Dock",
        BuildingKind::Church => "Church",
        BuildingKind::TradingPost => "Trading post",
        BuildingKind::Townhouse => "Townhouse",
        BuildingKind::Quarry => "Quarry",
        BuildingKind::Bakery => "Bakery",
        BuildingKind::Brewery => "Brewery",
        BuildingKind::Alehouse => "Alehouse",
        BuildingKind::Workshop => "Workshop",
        BuildingKind::IronMine => "Iron mine",
        BuildingKind::Blacksmith => "Blacksmith",
        BuildingKind::Schoolhouse => "Schoolhouse",
        BuildingKind::CiderPress => "Cider press",
        BuildingKind::Urban => "Urbanised field",
        BuildingKind::GuildHall => "Guild hall",
    }
}

fn building_hint(k: BuildingKind) -> String {
    let what = match k {
        BuildingKind::House => format!("Beds for {BEDS}"),
        BuildingKind::Church => format!("Serves {SEATS} with 2 priests, and teaches one in ten to read"),
        BuildingKind::Townhouse => format!("Beds for {TOWNHOUSE_BEDS}. Made out of a finished house, which is lived in all the while. Happy peasants who can read become townsfolk in it"),
        BuildingKind::Alehouse => format!("Company for {ALEHOUSE_SEATS} with 2 bartenders, for those who have a beer or cider that day. They have it there and not at home, so it takes no more drinks"),
        BuildingKind::Schoolhouse => format!("Serves {PUPILS} with 2 teachers, townsfolk only, and teaches half of them to read. Teachers need a high education, and teach themselves first"),
        BuildingKind::Urban => "Turns a field into a lane with small plots along it, for any building that stands by a street. It can only be taken down once all of those are empty".to_string(),
        BuildingKind::GuildHall => "Somebody who lives here can keep it, and look after pages of this ledger for you. The more they keep, the more it grows into a town hall. A village has one".to_string(),
        BuildingKind::TradingPost => "One serves the whole village, and can send goods to others; needs no staff".to_string(),
        _ => {
            let (job, n) = k.places().map_or(("", 0), |(job, n)| (job_name(job), n));
            let most = match k {
                BuildingKind::WoodcuttersHut => ", less where there are fewer trees".to_string(),
                BuildingKind::HuntsmansCabin => ", a tenth less for each building near it. Hunted too hard, the game is gone for good".to_string(),
                BuildingKind::Dock => " once you have sent its boats somewhere to fish, less from further off. Only where the water carries boats: the sea, a lake, or a river 20 m wide".to_string(),
                BuildingKind::Orchard => {
                    let too = k.makes_too().map_or(String::new(), |(g, n)| format!(", and {n} {}", good_name(g).to_lowercase()));
                    format!("{too}. Only in parcels with warm summers")
                }
                BuildingKind::Farm => ", less on poor soil and more on rich. Twice that with tools, of which it wears out one a day".to_string(),
                BuildingKind::Quarry => ". Twice that with tools, of which it wears out one a day. Only in parcels with hills".to_string(),
                BuildingKind::IronMine => ". Only in some parcels in the mountains".to_string(),
                BuildingKind::CiderPress => format!(". {CIDER_PER_FRUIT} take a fruit"),
                BuildingKind::Bakery => format!(". {BREAD_PER_GRAIN} take a grain. One more kind of food, that soon goes stale"),
                BuildingKind::Brewery => format!(", townsfolk only. {BEER_PER_GRAIN} take a grain"),
                BuildingKind::Workshop => format!(", townsfolk only. {CRAFTS_PER_LOT} take a stone and a wood"),
                BuildingKind::Blacksmith => ", townsfolk only. Each takes an iron. Farms and quarries make twice as much with tools".to_string(),
                BuildingKind::AnimalFarm => format!(". The animals eat {GRAIN_PER_MEAT} grain for each meat"),
                _ => String::new(),
            };
            let good = k.makes().map_or("", good_name).to_lowercase();
            format!("Makes {} {good} a day with {n} {}{most}", k.output(), job.to_lowercase())
        }
    };
    let stone = if k.stone() > 0 { format!(", {} stone", k.stone()) } else { String::new() };
    format!("{what}\nCosts {} wood{stone} and {} days' work for one builder", k.wood(), k.labour())
}

fn trade(j: Option<Job>) -> Trade {
    match j {
        None => Trade::None,
        Some(Job::Farmer) => Trade::Farmer,
        Some(Job::TreeKeeper) => Trade::TreeKeeper,
        Some(Job::Herder) => Trade::Herder,
        Some(Job::Woodcutter) => Trade::Woodcutter,
        Some(Job::Hunter) => Trade::Hunter,
        // PLACEHOLDER: they are dressed like hunters.
        Some(Job::Fisher) => Trade::Fisher,
        Some(Job::Priest) => Trade::Priest,
        Some(Job::Builder) => Trade::Builder,
        Some(Job::Digger) => Trade::Digger,
        Some(Job::Miner) => Trade::Miner,
        Some(Job::Baker) => Trade::Baker,
        Some(Job::Brewer) => Trade::Brewer,
        Some(Job::Bartender) => Trade::Bartender,
        Some(Job::Crafter) => Trade::Crafter,
        Some(Job::Smith) => Trade::Smith,
        Some(Job::Teacher) => Trade::Teacher,
        Some(Job::CiderMaker) => Trade::CiderMaker,
    }
}

fn job_name(j: Job) -> &'static str {
    match j {
        Job::Farmer => "Farmers",
        Job::TreeKeeper => "Tree keepers",
        Job::Herder => "Herders",
        Job::Woodcutter => "Woodcutters",
        Job::Hunter => "Hunters",
        Job::Fisher => "Fishers",
        Job::Priest => "Priests",
        Job::Builder => "Builders",
        Job::Digger => "Diggers",
        Job::Miner => "Miners",
        Job::Baker => "Bakers",
        Job::Brewer => "Brewers",
        Job::Bartender => "Bartenders",
        Job::Crafter => "Crafters",
        Job::Smith => "Smiths",
        Job::Teacher => "Teachers",
        Job::CiderMaker => "Cider makers",
    }
}

fn job_hint(j: Job) -> String {
    match j.workplace() {
        None => "Put up buildings, what is quickest first".to_string(),
        Some(k) => format!("{}\n{}", building_name(k), building_hint(k)),
    }
}

/// A sum of money, in coins.
fn coins(hundredths: u32) -> String {
    format!("{}.{:02}", hundredths / COIN, hundredths % COIN)
}

/// A sum that comes in or goes out.
fn signed(hundredths: i64) -> String {
    let sign = if hundredths < 0 { "−" } else { "+" };
    format!("{sign}{}", coins(u32::try_from(hundredths.unsigned_abs()).unwrap_or(u32::MAX)))
}

/// Those who ask the least for a job of all who may do it.
fn least_for(j: Job, living: [u32; Class::ALL.len()]) -> u32 {
    let kind = |class, education| Kind { class, education, job: None };
    let all = Class::ALL.into_iter().flat_map(|c| [Education::None, Education::Basic, Education::High].map(|e| kind(c, e)));
    all.filter(|k| j.is_open_to(k)).map(|k| expects(&k, living)).min().unwrap_or(0)
}

fn salary_hint(j: Job, living: [u32; Class::ALL.len()]) -> String {
    let ask = |class, education| coins(expects(&Kind { class, education, job: None }, living));
    let peasants = format!("Peasants do it for {} or more, {} if they can read. ", ask(Class::Peasant, Education::None), ask(Class::Peasant, Education::Basic));
    let peasants = if j.is_for_townsfolk() { String::new() } else { peasants };
    let folk = format!("Townsfolk do it for {} or more, {} with a high education", ask(Class::Townsfolk, Education::Basic), ask(Class::Townsfolk, Education::High));
    format!("What you pay each a day. Drag, or click to type: then it stays so, in all villages.\n{peasants}{folk}")
}

fn good_name(g: Good) -> &'static str {
    match g {
        Good::Grain => "Grain",
        Good::Wood => "Wood",
        Good::Meat => "Meat",
        Good::Fruit => "Fruit",
        Good::Bread => "Bread",
        Good::Beer => "Beer",
        Good::Cider => "Cider",
        Good::Stone => "Stone",
        Good::Iron => "Iron",
        Good::Tools => "Tools",
        Good::Crafts => "Crafts",
    }
}

fn mood_name(m: Mood) -> (&'static str, Tone) {
    match m {
        Mood::Happy => ("Happy", Tone::Good),
        Mood::Content => ("Content", Tone::Good),
        Mood::Unhappy => ("Unhappy", Tone::Fair),
        Mood::Rebellious => ("Rebellious", Tone::Poor),
    }
}

fn class_name(c: Class) -> &'static str {
    match c {
        Class::Peasant => "Peasants",
        Class::Townsfolk => "Townsfolk",
    }
}

/// What a class asks for, and what gives it.
fn need_hint(class: Class, n: Need) -> String {
    let asks = class.asks(n);
    let several = if asks > 1 { format!(" {asks} different ones, or it is met in part.") } else { String::new() };
    let hint = match n {
        Need::Food => format!("One a day each of grain, fruit or meat.{several} People without work gather their own, others buy it"),
        Need::Warmth => format!("One wood a day for every home of {}, twice that in winter and half in summer and autumn; people without work gather their own. If there is too little, townsfolk get theirs first", class.share_a_home()),
        Need::Shelter => "A bed in a finished house".to_string(),
        Need::Variety => "One more food a day each, of a kind they have not had: grain, fruit or meat".to_string(),
        Need::Community => {
            format!("A seat in a church or an alehouse.{several} Each priest who can read serves 25, each bartender 35 as long as there is beer or cider")
        }
        Need::Drinks => format!("One a day each of beer or cider.{several} Wine and mead cannot be made yet"),
        Need::Connection => "A finished trading post does for everybody".to_string(),
        Need::Crafts => "One a day each, from a workshop".to_string(),
    };
    format!("{}. {hint}", if n.is_basic() { "Need" } else { "Want" })
}

fn need_name(n: Need) -> &'static str {
    match n {
        Need::Food => "Food",
        Need::Warmth => "Warmth",
        Need::Shelter => "Shelter",
        Need::Variety => "Varied food",
        Need::Community => "Community",
        Need::Drinks => "Drinks",
        Need::Connection => "Connection",
        Need::Crafts => "Crafts",
    }
}

fn refusal(why: CommandError, t: &Town) -> String {
    let takes = |needs, good| format!("That takes {needs} {}, and there is {}", good_name(good).to_lowercase(), t.stock().get(good));
    match why {
        CommandError::UnknownPlot(_) => "Nothing can be built there".into(),
        CommandError::PlotTaken(_) => "Something already stands there".into(),
        CommandError::WrongGround(Ground::Field) => "That needs a field outside the village".into(),
        CommandError::WrongGround(Ground::Village) => "That needs a plot by a street".into(),
        CommandError::WrongGround(Ground::Shore) => "That needs a shore with water that carries boats".into(),
        CommandError::NoResource(Resource::Fish) => "That needs fish: only parcels by the sea have it".into(),
        CommandError::NoResource(Resource::Hunt) => "There is nothing to hunt here: only parcels with a large forest have game, until it is hunted out".into(),
        CommandError::NoResource(Resource::Fruit) => "Fruit trees do not do well here: only parcels with warm summers have them".into(),
        CommandError::NoResource(Resource::Stone) => "There is no stone here: only parcels with hills have it".into(),
        CommandError::NoResource(Resource::Iron) => "There is no iron here: only some parcels in the mountains have it".into(),
        CommandError::NotEnoughStone { needs } => takes(needs, Good::Stone),
        CommandError::NotYet(_) => "That takes townsfolk: turn a house into a townhouse first".into(),
        CommandError::NoHouse(_) => "A townhouse is made out of a finished house".into(),
        CommandError::NoHome(_) => "Only a finished house has a yard".into(),
        CommandError::NoSpareLand(_) => format!("There is too little land behind this house: a yard takes {LEAST_LAND} m²"),
        CommandError::NoTownhouse(_) => "Only a finished townhouse has a workshop behind it".into(),
        CommandError::NobodyRises => "No peasant here is happy and can read, to live in it. Churches and schoolhouses teach".into(),
        CommandError::NoDock => "That takes a finished dock for the boats".into(),
        CommandError::OutOfReach(_) => "No boat from here gets there in time to fish".into(),
        CommandError::NotUrban(_) => "That takes an urbanised field".into(),
        CommandError::NoSmallPlots(_) => "There is no room for a lane with plots in that field".into(),
        CommandError::SmallPlotsTaken(_) => "Take down everything on its small plots first".into(),
        CommandError::NothingThere(_) => "There is nothing there to take down".into(),
        CommandError::NoPlaces { job, places } => {
            format!("There are only {places} places for {}", job_name(job).to_lowercase())
        }
        CommandError::NotEnoughWood { needs } => takes(needs, Good::Wood),
        CommandError::NoFieldLeft => "There is no field left for another farm".into(),
        CommandError::OnlyOne(kind) => format!("A village has only one {}", building_name(kind).to_lowercase()),
        CommandError::NoHall => "That takes a finished guild hall".into(),
        CommandError::NotStanding => "They have gone back to their work: others have come forward".into(),
        CommandError::NoKeeper => "Nobody keeps the guild hall".into(),
        CommandError::NothingPlanned => "It has been done already".into(),
        CommandError::NoSettlers => "Nobody means to leave".into(),
        CommandError::NoUseFor { kind, good } => format!("{} makes nothing out of {}", building_name(kind), good_name(good).to_lowercase()),
    }
}

#[cfg(test)]
pub(crate) mod tests {

    use crate::cdlod::settlement::Plan;
    use super::*;
    use crate::style::{Look, Style};

    /// Six plots in a row, then three fields behind them.
    pub(super) fn villages() -> (PlayedVillage, PlayedVillage) {
        let site = |parcel: usize| {
            let kind = if parcel > 6 { SiteKind::Field } else { SiteKind::Plot };
            let c = DVec2::new(parcel as f64 * 20.0, if kind == SiteKind::Field { 100.0 } else { 0.0 });
            let corners = [(-8.0, -8.0), (8.0, -8.0), (8.0, 8.0), (-8.0, 8.0)];
            Site { parcel, kind, within: None, middle: c, outline: corners.map(|(x, y)| c + DVec2::new(x, y)).to_vec(), spare_m2: if parcel == 1 { 300.0 } else { 60.0 } }
        };
        let village = |settlement| PlayedVillage { settlement, hearth: DVec2::ZERO, parcel: None, grounds: Vec::new(), lanes: Vec::new(), sites: (1..10).map(site).collect() };
        (village(0), village(4))
    }

    /// In real time.
    pub(super) fn play() -> TownPlay {
        let mut p = TownPlay::new(1, villages().0, Resources::default(), |_| 1.0);
        p.set_tempo(Tempo::RealTime);
        p
    }

    /// Two villages: the second founded from the first, 1500 m from it.
    fn play_two() -> TownPlay {
        let mut p = play();
        p.county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 16, Stock::new(640, 480, 160));
        let road = vec![DVec2::ZERO, DVec2::new(1_000.0, 0.0), DVec2::new(1_000.0, 500.0)];
        p.founded(1, villages().1, road, Resources::default(), Climate::default(), |_| 1.0);
        assert_eq!((p.here, p.villages.len()), (1, 2), "it goes to the new one");
        p.go_to(0);
        p
    }

    /// A village with a dock, and enough of everything to send settlers by sea.
    pub(super) fn play_port() -> TownPlay {
        let mut v = villages().0;
        v.sites[5].kind = SiteKind::Shore;
        let mut town = Town::with(1, plots_of(&v, |_| 1.0), 16, Stock::new(640, 480, 160));
        town.apply(&Command::Build { plot: PlotId(6), kind: BuildingKind::Dock }).expect("room");
        town.buildings.iter_mut().for_each(|(_, b)| b.work = b.kind.labour());
        let mut p = TownPlay::new(1, v, Resources::default(), |_| 1.0);
        p.set_tempo(Tempo::RealTime);
        p.county.towns[0] = town;
        p
    }

    /// A village on a day of its first year with so much wood, in which everybody has a job.
    fn play_on(day: u64, wood: u32) -> TownPlay {
        let mut p = play();
        let mut t = Town::with(1, plots_of(&villages().0, |_| 1.0), 8, Stock::new(2_000, wood, 0));
        t.apply(&Command::SetPosts { job: Job::Builder, count: 8 }).expect("allowed");
        t.tick = day - 1;
        t.step(&[]);
        p.county.towns[0] = t;
        p
    }

    /// The changes in the first village.
    fn here(all: Vec<(usize, usize, ParcelState)>) -> Vec<(usize, ParcelState)> {
        all.into_iter().filter(|c| c.0 == 0).map(|c| (c.1, c.2)).collect()
    }

    fn folk(p: &mut TownPlay) -> Option<Vec<Folk>> {
        p.new_folk().into_iter().find(|f| f.0 == 0).map(|f| f.1)
    }

    #[test]
    fn the_clock_runs_at_its_speed_and_stops_when_paused() {
        let mut p = play();
        p.advance(100.0);
        assert_eq!(p.town().tick, 0, "it starts paused");
        p.paused = false;
        (0..500).for_each(|_| p.advance(0.1));
        assert!((4..=5).contains(&p.town().tick), "{} days in 50 s", p.town().tick);
        let was = p.town().tick;
        p.speed = 1;
        (0..500).for_each(|_| p.advance(0.1));
        assert!((14..=15).contains(&(p.town().tick - was)));
        let was = p.town().tick;
        p.advance(1000.0);
        assert!(p.town().tick - was <= u64::from(MOST_DAYS) + 1, "a long stall is not made up for");
    }

    /// By turns, at the usual speed.
    fn play_by_turns() -> (TownPlay, Desk) {
        let mut desk = Desk::new(1_600.0, 900.0);
        desk.look.tempo = Tempo::STANDARD;
        let mut p = play();
        desk.frame(&mut p, Vec::new());
        (p, desk)
    }

    pub(super) fn wait(p: &mut TownPlay, seconds: u32) {
        (0..seconds * 10).for_each(|_| p.advance(0.1));
    }

    #[test]
    fn it_says_what_would_bring_more_people_in() {
        let mut p = play();
        let few = |p: &mut TownPlay| p.needs().into_iter().map(|n| n.1.text).find(|t| t.starts_with("Few move in"));
        for kind in [BuildingKind::House, BuildingKind::WoodcuttersHut] {
            let plot = p.plots().iter().map(|q| q.id()).find(|q| p.town().can_build(*q, kind).is_ok()).expect("a plot");
            p.order(Command::Build { plot, kind });
        }
        for (job, count) in [(Job::Builder, 2), (Job::Woodcutter, 2), (Job::Farmer, 4)] {
            p.order(Command::SetPosts { job, count });
        }
        assert_eq!(few(&mut p), None, "they come in good spirits");
        p.paused = false;
        let said = (0..60).find_map(|_| {
            pass(&mut p, 1);
            few(&mut p)
        });
        assert!(said.as_ref().is_some_and(|t| t.contains("community") && t.contains("connection")), "{said:?}");
    }

    #[test]
    fn a_turn_starts_and_ends_when_the_player_says_or_with_its_days() {
        let (mut p, mut desk) = play_by_turns();
        wait(&mut p, 60);
        assert_eq!(p.today(), 0, "nothing moves before the first turn");
        p.next();
        wait(&mut p, 5);
        let day = p.today();
        assert!((1..5).contains(&day), "{day}: at normal speed");
        // Orders are heard while it runs, and it can be paused.
        p.order(Command::SetPosts { job: Job::Builder, count: 3 });
        assert_eq!((p.town().posts(Job::Builder), p.refusal.is_none()), (3, true));
        p.pause_or_go_on();
        wait(&mut p, 5);
        assert_eq!(p.today(), day);
        assert!(!p.shows_report());
        p.tool = Some(Tool::Demolish);
        p.refusal = Some("Something already stands there".into());
        p.next();
        wait(&mut p, 2);
        assert_eq!((p.tool, &p.refusal), (None, &None), "an old refusal is no news");
        assert_eq!(p.today(), SEASON_DAYS, "the rest goes by at once, and no more");
        assert!(p.shows_report());
        desk.frame(&mut p, Vec::new());
        let said = desk.frame(&mut p, Vec::new());
        for text in ["Turn 1 is over", "Spring, year 1", "What needs you", "Next turn"] {
            assert!(said.iter().any(|t| t.0 == text), "{text} in {said:?}");
        }
        wait(&mut p, 60);
        assert_eq!(p.today(), SEASON_DAYS, "it waits for the player");
        p.go_on(3);
        assert!(!p.shows_report());
        wait(&mut p, 60);
        assert_eq!(p.today(), 2 * SEASON_DAYS, "it ends by itself");
    }

    #[test]
    fn one_press_goes_on_to_the_next_turn() {
        let (mut p, mut desk) = play_by_turns();
        desk.click(&mut p, "Next turn", 0.0);
        desk.click(&mut p, "End turn", 0.0);
        wait(&mut p, 2);
        assert_eq!((p.today(), p.shows_report()), (SEASON_DAYS, true));
        desk.click(&mut p, "Next turn", 0.0);
        wait(&mut p, 3);
        assert!(p.today() > SEASON_DAYS && !p.shows_report());
        // On a phone the buttons are on another clock.
        let (mut p, _) = play_by_turns();
        let mut phone = Desk::new(390.0, 844.0);
        phone.look.tempo = Tempo::STANDARD;
        phone.click(&mut p, "Next turn", 0.0);
        phone.click(&mut p, "1×", 0.0);
        assert_eq!((p.is_running(), p.speed), (true, 1));
    }

    #[test]
    fn turns_can_be_longer_or_shorter_and_keep_in_step_with_the_seasons() {
        let (mut p, mut desk) = play_by_turns();
        let mut turn = |p: &mut TownPlay, name: &str| {
            desk.look.tempo = Tempo::named(name).expect("one of them");
            desk.frame(p, Vec::new());
            p.next();
            p.next();
            wait(p, 6);
            p.today()
        };
        assert_eq!(turn(&mut p, "Marathon"), 4);
        assert_eq!(turn(&mut p, "Standard"), 12);
        assert_eq!(turn(&mut p, "Epic"), 18);
        assert_eq!(turn(&mut p, "Quick"), 24);
        assert_eq!(turn(&mut p, "Quick"), 48);
        assert_eq!(turn(&mut p, "Fastest"), 96);
        // Real time knows no turns.
        desk.look.tempo = Tempo::RealTime;
        desk.frame(&mut p, Vec::new());
        assert!(p.paused);
        p.go_on(2);
        wait(&mut p, 50);
        assert!(p.today() > 100, "{}", p.today());
    }

    #[test]
    fn a_report_calls_the_days_by_their_season() {
        use turns::span;
        assert_eq!(span(0, 12), "Spring, year 1");
        assert_eq!(span(0, 4), "Spring 1 to 4, year 1");
        assert_eq!(span(48, 72), "Spring to summer, year 2");
        assert_eq!(span(0, 48), "Year 1");
        assert_eq!(span(0, 96), "Years 1 to 2");
        assert_eq!(span(8, 24), "Spring 9 to summer 12, year 1");
    }

    #[test]
    fn from_autumn_on_a_note_says_if_stores_run_out_before_spring() {
        let warns = |day, wood| {
            let p = play_on(day, wood);
            p.notes().into_iter().find(|n| n.text.contains("winter")).map(|n| (n.text, n.tone))
        };
        let (autumn, winter) = (2 * SEASON_DAYS, 3 * SEASON_DAYS);
        // Two homes: 1 a day in autumn and 4 in winter, so 60 to come through both.
        assert_eq!(warns(autumn, 100), None);
        let says = |days| format!("Firewood runs out in {days} days, before the winter is over");
        assert_eq!(warns(autumn + 2, 31), Some((says(15), Tone::Fair)));
        assert_eq!(warns(winter + 2, 24), Some((says(5), Tone::Poor)));
        assert_eq!(warns(autumn - 6, 31), None, "summer is too early to tell");
    }

    #[test]
    fn a_click_builds_and_the_picture_follows() {
        let mut p = play();
        p.order(Command::SetYard { plot: PlotId(1), kind: None });
        // The two first houses, whole but not grown into town houses.
        let first = here(p.changes());
        assert_eq!(first.iter().map(|c| c.0).collect::<Vec<_>>(), [1, 2]);
        assert!(first.iter().all(|c| c.1 == ParcelState::sound(Purpose::Residential, 45)));
        assert!(here(p.changes()).is_empty(), "nothing is told twice");

        p.tool = Some(Tool::Build(BuildingKind::Church));
        p.point_at(Some(DVec2::new(60.0, 3.0)));
        p.click();
        assert_eq!(here(p.changes()), [(3, ParcelState::sound(Purpose::Church, 1))]);
        p.click();
        assert!(p.refusal.is_some(), "it is taken now");
        p.order(Command::SetPosts { job: Job::Builder, count: 8 });
        (p.paused, p.speed) = (false, 2);
        (0..200).for_each(|_| p.advance(0.1));
        assert_eq!(here(p.changes()), [(3, ParcelState::sound(Purpose::Church, 100))]);

        p.tool = Some(Tool::Demolish);
        p.click();
        assert_eq!(here(p.changes()), [(3, ParcelState::sound(Purpose::Church, 0))]);
        p.point_at(Some(DVec2::new(60.0, 50.0)));
        assert_eq!(p.hover, None);
    }

    #[test]
    fn everybody_has_a_body_that_changes_as_little_as_can_be() {
        let mut p = play();
        let first = folk(&mut p).expect("eight of them");
        assert_eq!(first.len(), 8);
        for home in [1, 2] {
            assert_eq!(first.iter().filter(|f| f.home == Some(home)).count(), 4);
        }
        assert!(folk(&mut p).is_none(), "nothing is told twice");
        p.order(Command::SetSalary { job: Job::Farmer, pay: 2 * COIN });
        p.order(Command::SetPosts { job: Job::Farmer, count: 3 });
        let now = folk(&mut p).expect("some farm");
        let changed: Vec<_> = first.iter().zip(&now).filter(|(a, b)| a != b).collect();
        assert_eq!(changed.len(), 3);
        assert!(changed.iter().all(|(a, b)| a.id == b.id && a.home == b.home && b.trade == Trade::Farmer));
        // Without a house four have nowhere to go.
        p.order(Command::Demolish { plot: PlotId(2) });
        let now = folk(&mut p).expect("turned out");
        assert_eq!(now.iter().filter(|f| f.home.is_none()).count(), 4);
    }

    /// The first village with `n` happy peasants who can read, plenty of everything, and rock.
    fn play_hopeful(n: u32) -> TownPlay {
        let mut p = play();
        let has = Resources::default().and(Resource::Stone).and(Resource::Iron);
        let stock = Good::ALL.into_iter().fold(Stock::default(), |s, g| s.with(g, 9_000));
        let mut t = Town::with(1, plots_of(&villages().0, |_| 1.0), 0, stock).with_resources(has);
        let kind = Kind { education: Education::Basic, ..Kind::default() };
        let e = t.spawn();
        t.groups.insert(e, Group::new(kind, n, Permille::ONE));
        p.county.towns[0] = t;
        p.order(Command::SetPosts { job: Job::Builder, count: 0 });
        // Paid so well that everybody would do anything.
        for job in Job::ALL {
            p.order(Command::SetSalary { job, pay: 20 * COIN });
        }
        p
    }

    pub(crate) fn words(mut shown: egui::FullOutput) -> Vec<(String, egui::Pos2)> {
        fn within(s: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
            match s {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect().center())),
                egui::Shape::Vec(all) => all.iter().for_each(|s| within(s, out)),
                _ => {}
            }
        }
        // In debug, egui panics if textures are dropped that nobody has taken.
        shown.textures_delta.clear();
        let mut out = Vec::new();
        shown.shapes.iter().for_each(|s| within(&s.shape, &mut out));
        out
    }

    /// The interface in a window of its own.
    pub(super) struct Desk {
        ctx: egui::Context,
        style: Style,
        look: Look,
        asks: ledger::Asks,
        size: egui::Vec2,
    }

    impl Desk {
        pub(in crate::town) fn new(width: f32, height: f32) -> Self {
            let (ctx, look) = (egui::Context::default(), Look { tempo: Tempo::RealTime, ..Look::default() });
            Self { style: Style::new(&ctx, look), ctx, look, asks: ledger::Asks::default(), size: egui::vec2(width, height) }
        }

        /// One frame: the lines of text there are, and where.
        pub(in crate::town) fn frame(&mut self, p: &mut TownPlay, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.size);
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            words(self.ctx.run_ui(input, |ui| self.asks = p.show(ui.ctx(), &self.style, &mut self.look)))
        }

        /// The lines of text in whatever is drawn.
        fn read(&mut self, draw: impl Fn(&egui::Context, &Style)) -> Vec<(String, egui::Pos2)> {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.size);
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            words(self.ctx.run_ui(input, |ui| draw(ui.ctx(), &self.style)))
        }

        /// Until the cards lie still.
        fn settle(&mut self, p: &mut TownPlay) {
            for _ in 0..80 {
                self.frame(p, Vec::new());
            }
        }

        /// Clicks on the text, or on what is `right` of it.
        pub(in crate::town) fn click(&mut self, p: &mut TownPlay, text: &str, right: f32) {
            // An area does not show until it has been measured.
            self.frame(p, Vec::new());
            let all = self.frame(p, Vec::new());
            let at = all.iter().find(|t| t.0 == text).unwrap_or_else(|| panic!("{text} in {all:?}")).1 + egui::vec2(right, 0.0);
            self.click_at(p, at);
        }

        /// Clicks on the ledger's `n`th tab.
        fn click_tab(&mut self, p: &mut TownPlay, n: usize) {
            self.frame(p, Vec::new());
            let k = p.wide / ledger::WIDE;
            self.frame(p, Vec::new());
            let at = egui::pos2(self.size.x - p.covers(&self.ctx) - 20.0 * k, (ledger::TABS + 29.0 + 66.0 * n as f32) * k);
            self.click_at(p, at);
        }

        fn click_at(&mut self, p: &mut TownPlay, at: egui::Pos2) {
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() };
            self.frame(p, vec![egui::Event::PointerMoved(at)]);
            self.frame(p, vec![button(true)]);
            self.frame(p, vec![button(false)]);
        }
    }

    /// Everything that the ledger says, on all its pages.
    fn read_ledger(p: &mut TownPlay) -> String {
        let mut desk = Desk::new(390.0, 3_000.0);
        let mut out = String::new();
        let was = p.page;
        for page in Page::ALL {
            if !p.page_is_here(page) {
                continue;
            }
            p.page = page;
            desk.frame(p, Vec::new());
            for (text, _) in desk.frame(p, Vec::new()) {
                out.push_str(&text);
                out.push('\n');
            }
        }
        p.page = was;
        out
    }

    #[test]
    fn names_over_the_world_can_be_hidden() {
        let mut p = play_busy();
        p.point_at(None);
        let read = |p: &TownPlay, far: bool| {
            let mut desk = Desk::new(1_600.0, 900.0);
            desk.read(|ctx, style| {
                let (painter, pen) = (ctx.debug_painter(), style.pen(1.0));
                let to_screen = |at: DVec2| egui::pos2(at.x as f32, at.y as f32);
                p.far_overlay(&painter, pen, far, to_screen);
                p.overlay(&painter, pen, far, to_screen);
            })
        };
        let has = |all: &[(String, egui::Pos2)], name: &str| all.iter().any(|t| t.0.starts_with(name));
        let neighbour = p.villages[1].name.clone();
        let near = read(&p, false);
        assert!(["Farm", "Orchard", "Merchant", &neighbour].iter().all(|n| has(&near, n)), "{near:?}");
        assert!(has(&read(&p, true), &neighbour));

        // The button is next to the last speed.
        let mut desk = Desk::new(390.0, 844.0);
        desk.click(&mut p, "10×", 29.0);
        assert!(!p.labels && !p.settings);
        assert_eq!((read(&p, false), read(&p, true)), (Vec::new(), Vec::new()));

        p.point_at(Some(DVec2::new(140.0, 100.0)));
        let pointed = read(&p, false);
        assert!(pointed.len() == 1 && has(&pointed, "Farm"), "{pointed:?}");
        desk.click(&mut p, "10×", 29.0);
        assert!(p.labels);
    }

    #[test]
    fn what_is_on_the_pages_can_be_clicked() {
        let mut p = play();
        let mut desk = Desk::new(890.0, 1_800.0);
        let (now, others) = (p.town().posts(Job::Builder), p.town().posts(Job::Farmer));
        desk.frame(&mut p, Vec::new());
        let all = desk.frame(&mut p, Vec::new());
        let row = all.iter().find(|t| t.0 == "Builders").expect("their row").1.y;
        let more = all.iter().find(|t| t.0 == "+" && (t.1.y - row).abs() < 8.0).expect("a button for one more").1;
        desk.click_at(&mut p, more);
        assert_eq!((p.town().posts(Job::Builder), p.town().posts(Job::Farmer)), (now + 1, others));

        desk.click(&mut p, "3×", 0.0);
        assert_eq!((p.speed, p.paused), (1, false));
        p.paused = true;

        desk.click_tab(&mut p, 2);
        assert_eq!(p.page, Page::Building);
        desk.click(&mut p, "House", 0.0);
        assert_eq!(p.tool, Some(Tool::Build(BuildingKind::House)));
        let card = desk.frame(&mut p, Vec::new());
        assert!(card.iter().any(|t| t.0 == "Set it on a marked plot."), "{card:?}");
        desk.click(&mut p, "House", 0.0);
        assert_eq!(p.tool, None, "a second click puts it away");
        desk.click(&mut p, "Brewery", 0.0);
        let card = desk.frame(&mut p, Vec::new());
        assert!(card.iter().any(|t| t.0 == "It takes townsfolk, and you have none yet."), "{card:?}");
        desk.click(&mut p, "Tap here to put the order away", 0.0);
        assert_eq!(p.tool, None);

        desk.click_tab(&mut p, 2);
        assert!(!p.open, "the tab of the open page folds it away");
        assert_eq!(p.covers(&desk.ctx), 0.0);
        desk.click_tab(&mut p, 4);
        assert!(p.open && p.page == Page::Chronicle);

        p.settings = true;
        desk.click(&mut p, "The town's own", 0.0);
        desk.click(&mut p, "Fjord", 0.0);
        assert_eq!((desk.look.size, desk.look.dress), (None, Some(Dress::Fjord)));
        desk.click(&mut p, "Main menu", 0.0);
        assert!(desk.asks.end && !desk.asks.tools);
    }

    /// Two villages of the player's, the first with a trading post.
    fn play_trading() -> TownPlay {
        let mut p = play_two();
        p.tool = Some(Tool::Build(BuildingKind::TradingPost));
        p.point_at(Some(DVec2::new(60.0, 0.0)));
        p.click();
        assert_eq!(p.refusal, None);
        for (_, b) in p.county.towns[0].buildings.iter_mut() {
            b.work = b.kind.labour();
        }
        p.put_tool_away();
        p.page = Page::Merchants;
        p
    }

    #[test]
    fn goods_are_sent_from_the_page_of_the_merchants() {
        let mut p = play_trading();
        let mut desk = Desk::new(890.0, 1_800.0);
        desk.click(&mut p, "50", 0.0);
        let sent: Vec<_> = p.county.shipments().iter().map(|s| (s.from, s.to, s.good, s.amount)).collect();
        assert_eq!(sent, [(0, 1, Good::Grain, 30)], "what a track carries in a day");
        let text = read_ledger(&mut p);
        assert!(text.contains("On the road") && text.contains("30 grain to Millbrook"), "{text}");
        assert!(text.contains("Waiting for the road") && text.contains("20 grain to Millbrook"), "{text}");
        assert!(text.contains("30 a day, full today"), "{text}");
        let had = p.county.towns[0].stock().get(Good::Grain);
        desk.click(&mut p, "Call off", 0.0);
        assert_eq!((p.county.waiting().len(), p.county.towns[0].stock().get(Good::Grain)), (0, had + 20));
    }

    #[test]
    fn a_track_is_made_a_cart_road_from_the_page_of_the_merchants() {
        let mut p = play_trading();
        assert!(read_ledger(&mut p).contains("Track, "));
        assert_eq!(p.cart_roads(), []);
        let mut stock = Stock::new(640, 480, 160);
        stock.add(Good::Stone, 100);
        p.county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 16, stock);
        let mut desk = Desk::new(890.0, 1_800.0);
        desk.click(&mut p, "Make a cart road", 0.0);
        let road = *p.county.road(0, 1).expect("a road");
        assert_eq!((road.kind, road.left), (RoadKind::Track, road.metres));
        assert!(read_ledger(&mut p).contains("ready in "));
        assert_eq!(p.cart_roads().len(), 1);
        p.go_on(0);
        pass(&mut p, road.days_to_make());
        assert_eq!(p.cart_roads()[0].1, 1.0);
        let text = read_ledger(&mut p);
        assert!(text.contains("Cart road, "), "{text}");
        assert!(p.log.iter().any(|t| t.text.contains("is a cart road now")));
    }

    #[test]
    fn a_boat_is_built_from_the_page_of_the_merchants_and_carries_goods() {
        let mut p = play_trading();
        assert!(!read_ledger(&mut p).contains("By water"));
        // Round by the sea it is 3 km.
        let sea = vec![DVec2::ZERO, DVec2::new(1_500.0, 900.0), DVec2::new(3_000.0, 0.0)];
        p.county.add_lane(0, 1, length_m(&sea));
        p.villages[1].lanes.push((0, sea));
        let text = read_ledger(&mut p);
        assert!(text.contains("By water to") && text.contains("Needs a dock at both ends"), "{text}");
        assert_eq!(p.ferries(), []);
        let mut stock = Stock::new(640, 480, 160);
        stock.add(Good::Wood, 200);
        for k in 0..2 {
            let mut plots = plots_of(&villages().0, |_| 1.0);
            let shore = sim::town::Plot { id: PlotId(77), ground: Ground::Shore, at: (90, 0), ..plots[0] };
            plots.push(shore);
            let mut t = Town::with(1, plots, 16, stock);
            for (kind, plot) in [(BuildingKind::Dock, PlotId(77)), (BuildingKind::TradingPost, PlotId(5))] {
                t.apply(&Command::Build { plot, kind }).expect("room");
            }
            t.buildings.iter_mut().for_each(|(_, b)| b.work = b.kind.labour());
            p.county.towns[k] = t;
        }
        p.go_on(0);
        pass(&mut p, 1);
        let mut desk = Desk::new(890.0, 1_800.0);
        let text = read_ledger(&mut p);
        assert!(text.contains("No boat yet"), "{text}");
        desk.click(&mut p, "Build a boat", 0.0);
        assert!(read_ledger(&mut p).contains("boat in "));
        p.go_on(0);
        pass(&mut p, BOAT_DAYS);
        assert!(p.log.iter().any(|t| t.text.contains("A new boat sails between")));
        let [f] = &p.ferries()[..] else { panic!("one lane") };
        assert_eq!((&f.boats[..], f.docks[0]), (&[Voyage { from: 0, gone: None, aboard: None, settlers: 0 }][..], Mooring::Dock(0, 77)));
        p.county.send(0, 1, Good::Grain, 20).expect("by boat");
        let boat = |p: &TownPlay| p.ferries()[0].boats[0].clone();
        assert_eq!((boat(&p).gone, boat(&p).aboard), (None, Some("20 grain to Millbrook, 7 days".into())));
        pass(&mut p, 3);
        p.advance(REAL_DAY_S / 2.0);
        assert_eq!((boat(&p).gone, boat(&p).aboard), (Some((2.5 / 6.0, 6)), Some("20 grain to Millbrook, 4 days".into())));
        assert!(read_ledger(&mut p).contains("1 at sea"));
        assert_eq!(p.goods(), [], "nobody carries it on the water");
    }

    #[test]
    fn a_village_asks_for_goods_from_the_page_of_the_merchants() {
        let mut p = play_with_neighbour();
        p.page = Page::Merchants;
        let mut desk = Desk::new(890.0, 1_800.0);
        assert!(read_ledger(&mut p).contains("Of goods you ask for"));
        desk.click(&mut p, "+50", 0.0);
        desk.click(&mut p, "+10", 0.0);
        let asked: Vec<_> = p.county.requests().iter().map(|r| (r.village, r.good, r.amount)).collect();
        assert_eq!(asked, [(0, Good::Grain, 60)]);
        assert!(read_ledger(&mut p).contains("60 asked for"));
        desk.click(&mut p, "×", 0.0);
        assert_eq!(p.county.requests(), []);
    }

    /// The first village has a trading post and plenty, and its neighbour asks for something.
    fn play_asked() -> TownPlay {
        let mut p = play_with_neighbour();
        p.page = Page::Merchants;
        while p.county.requests().is_empty() {
            assert!(p.county.towns[0].tick < 60, "it asks for nothing");
            p.paused = false;
            pass(&mut p, 1);
        }
        let stock = Good::ALL.into_iter().fold(Stock::default(), |s, g| s.with(g, 700));
        p.county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 16, stock);
        p.tool = Some(Tool::Build(BuildingKind::TradingPost));
        p.point_at(Some(DVec2::new(60.0, 0.0)));
        p.click();
        assert_eq!(p.refusal, None);
        p.put_tool_away();
        p
    }

    #[test]
    fn a_town_is_kept_stocked_from_the_page_of_the_merchants() {
        let mut p = play_trading();
        let mut desk = Desk::new(890.0, 1_800.0);
        desk.click(&mut p, "Keep", 0.0);
        let r = p.county.routes()[0];
        assert_eq!((r.from, r.to, r.good, r.days, r.by_keeper), (0, 1, Good::Grain, USUAL_DAYS, false));
        let text = read_ledger(&mut p);
        assert!(text.contains("Of standing routes") && text.contains("Millbrook: 30 days of grain") && text.contains("from "), "{text}");
        desk.click(&mut p, "+", 0.0);
        assert_eq!((p.refusal.clone(), p.county.routes()[0].days), (None, 40));
        p.county.end_route(0);
        assert!(!read_ledger(&mut p).contains("Of standing routes"));
    }

    #[test]
    fn what_a_neighbour_asks_for_can_be_sent() {
        let mut p = play_asked();
        let r = p.county.requests()[0];
        assert!(p.log.iter().any(|l| l.text.contains("They ask for")), "{:?}", p.log);
        let mut desk = Desk::new(890.0, 1_800.0);
        let button = format!("Send {}", r.amount);
        desk.click(&mut p, &button, 0.0);
        assert_eq!(p.county.shipments(), [], "not before the trading post is up");
        for (_, b) in p.county.towns[0].buildings.iter_mut() {
            b.work = b.kind.labour();
        }
        desk.click(&mut p, &button, 0.0);
        let sent: Vec<_> = p.county.shipments().iter().map(|s| (s.to, s.good, s.amount, s.pays)).collect();
        assert_eq!(sent, [(1, r.good, 30, 30 * r.pays)], "what a track carries in a day");
        let waits: u32 = p.county.waiting().iter().map(|l| l.amount).sum();
        assert_eq!(waits, r.amount - 30);
        assert!(read_ledger(&mut p).contains("all of it is on the way"));
        pass(&mut p, 9);
        assert!(p.log.iter().any(|l| l.text.contains("and paid")), "{:?}", p.log);
    }

    #[test]
    fn a_click_makes_a_house_a_townhouse_and_opens_the_tier() {
        let mut p = play_hopeful(3);
        p.changes();
        let shut = read_ledger(&mut p);
        assert!(shut.contains("3 peasants are ready to become townsfolk"), "{shut}");
        assert!(!shut.contains("Brewers") && !shut.contains("Smiths"), "{shut}");
        assert!(!p.why_not_build(BuildingKind::Brewery).is_empty());
        assert_eq!(p.why_not_build(BuildingKind::Townhouse), []);

        p.tool = Some(Tool::Build(BuildingKind::Townhouse));
        p.point_at(Some(DVec2::new(20.0, 3.0)));
        p.click();
        assert_eq!(p.refusal, None);
        assert_eq!(here(p.changes()), [(1, ParcelState::sound(Purpose::Townhouse, 1))], "still the cottage it was");
        folk(&mut p).expect("three");
        assert!(p.villages[0].folk.iter().all(|f| f.home.is_some()), "and is lived in");
        // It is up, and they have moved in.
        for (_, b) in p.county.towns[0].buildings.iter_mut() {
            b.work = b.kind.labour();
        }
        p.county.step();
        assert_eq!(here(p.changes()), [(1, ParcelState::sound(Purpose::Townhouse, 100))]);
        let open = read_ledger(&mut p);
        for what in ["3 townsfolk", "Brewers", "Bartenders", "Smiths", "Teachers", "Schoolhouse", "(want)", "Crafts", "Tools", "Iron mine"] {
            assert!(open.contains(what), "{what} in {open}");
        }
        let one = |p: &mut TownPlay, x: f64, y: f64, kind| {
            p.tool = Some(Tool::Build(kind));
            p.point_at(Some(DVec2::new(x, y)));
            p.click();
            assert_eq!(p.refusal, None, "{kind:?}");
        };
        for (x, y, kind) in [
            (60.0, 0.0, BuildingKind::Brewery),
            (80.0, 0.0, BuildingKind::Alehouse),
            (100.0, 0.0, BuildingKind::Workshop),
            (120.0, 0.0, BuildingKind::Blacksmith),
            (140.0, 100.0, BuildingKind::Quarry),
            (160.0, 100.0, BuildingKind::IronMine),
        ] {
            one(&mut p, x, y, kind);
        }
        assert_eq!(here(p.changes()).len(), 6);
        for (_, b) in p.county.towns[0].buildings.iter_mut() {
            b.work = b.kind.labour();
        }
        for job in [Job::Brewer, Job::Crafter, Job::Smith] {
            p.order(Command::SetPosts { job, count: 1 });
            assert_eq!(p.refusal, None, "{job:?}");
        }
        p.order(Command::SetPosts { job: Job::Miner, count: 1 });
        assert_eq!(p.town().workers(Job::Miner), 0, "nobody is idle");
        let busy = folk(&mut p).expect("at work");
        for trade in [Trade::Brewer, Trade::Crafter, Trade::Smith] {
            assert_eq!(busy.iter().filter(|f| f.trade == trade).count(), 1);
        }
    }

    /// A village some way on with a finished guild hall.
    fn play_with_hall() -> TownPlay {
        let mut p = play_busy_with(600);
        p.order(Command::Build { plot: PlotId(5), kind: BuildingKind::GuildHall });
        assert_eq!(p.refusal, None);
        for (_, b) in p.county.towns[0].buildings.iter_mut() {
            b.work = b.kind.labour();
        }
        p.advance(REAL_DAY_S);
        p
    }

    fn pass(p: &mut TownPlay, days: u32) {
        for _ in 0..days {
            p.advance(REAL_DAY_S);
            p.end_moment();
        }
    }

    #[test]
    fn a_hall_gets_a_keeper_who_becomes_mayor() {
        let mut p = play_busy();
        assert!(!p.page_is_here(Page::Hall));
        p = play_with_hall();
        assert!(!p.why_not_build(BuildingKind::GuildHall).is_empty());
        p.paused = false;
        assert!(read_ledger(&mut p).contains("Who shall keep the hall?"));
        p.changes();

        p.page = Page::Hall;
        let mut desk = Desk::new(890.0, 1_500.0);
        desk.click(&mut p, "Choose", 0.0);
        let name = p.keepers_name(0);
        assert_ne!(name, "Nobody", "{:?}", p.refusal);
        // From the page itself, and from the page of the hall.
        p.page = Page::Building;
        desk.click(&mut p, &format!("Hand to {name}"), 0.0);
        assert!(p.town().hall().is_some_and(|h| h.keeps(sim::town::hall::Duty::Building)));
        p.page = Page::Hall;
        for _ in 0..3 {
            desk.click(&mut p, "Hand over", 0.0);
        }
        let aim = |p: &TownPlay| p.town().hall().and_then(Hall::aim);
        desk.click(&mut p, "More people", 0.0);
        assert_eq!(aim(&p), Some(sim::town::hall::Aim::People));
        desk.click(&mut p, "More money", 0.0);
        pass(&mut p, 1);
        assert!(read_ledger(&mut p).contains("You asked for more money"));
        p.page = Page::Hall;
        desk.click(&mut p, "More money", 0.0);
        assert_eq!(aim(&p), None);
        let all = read_ledger(&mut p);
        assert!(all.contains(&format!("{name} looks after what is built")) && !all.contains("Hand over"), "{all}");
        for _ in 0..10 {
            pass(&mut p, 1);
            if read_ledger(&mut p).contains("Not this") {
                break;
            }
        }
        p.page = Page::Hall;
        desk.click(&mut p, "Not this", 0.0);
        assert_eq!(p.refusal, None);

        pass(&mut p, sim::town::hall::ROOM_DAYS + 2);
        assert!(p.log.iter().any(|l| l.text.contains(&format!("{name}: "))), "{:?}", p.log);
        assert!(p.log.iter().any(|l| l.text.contains(&format!("{name} is mayor"))));
        assert!(here(p.changes()).contains(&(5, ParcelState::sound(Purpose::Hall, 100))));
        assert_eq!(p.standing_name(BuildingKind::GuildHall), "Town hall");
        assert!(read_ledger(&mut p).contains(&format!("Mayor {name}")));
        // They are asked for again if the player lets them go.
        desk.click(&mut p, "Let them go", 0.0);
        assert!(read_ledger(&mut p).contains("Who shall keep the hall?"));
    }

    pub(super) fn a_spot(at: DVec2, has: Resources) -> Spot {
        let plan = Plan { green: Vec::new(), streets: Vec::new(), plots: Vec::new(), docks: Vec::new(), fields: Vec::new() };
        let place = VillagePlace { hearth: at, parcel: Some(5), plan, road_m: Some(1_200.0), passage: None, by_stream: false };
        Spot { place, has, wooded: 0.0 }
    }

    /// A town whose mayor has no plots left, and plenty of everything for settlers.
    fn play_full() -> TownPlay {
        let mut p = play_with_hall();
        let name = p.town().hall().expect("a hall").candidates()[0].name;
        p.order(Command::Appoint { name });
        for duty in sim::town::hall::Duty::ALL {
            p.order(Command::HandOver { duty, on: true });
        }
        p.paused = false;
        pass(&mut p, sim::town::hall::ROOM_DAYS + 2);
        let t = &mut p.county.towns[0];
        let free: Vec<_> = t.plots.iter().filter(|(_, p)| t.building_on(p.id).is_none()).map(|(e, _)| e).collect();
        for plot in free {
            let kind = if t.plots.get(plot).is_some_and(|p| p.ground == Ground::Field) { BuildingKind::Farm } else { BuildingKind::House };
            let b = t.spawn();
            t.buildings.insert(b, Building { kind, plot, work: kind.labour() });
        }
        let e = t.spawn();
        let kind = Kind { education: Education::High, ..Kind::default() };
        t.groups.insert(e, Group::new(kind, 40, Permille::ONE));
        for (_, v) in t.village.iter_mut() {
            v.stock = Stock::new(9_000, 9_000, 900);
        }
        pass(&mut p, 1);
        p
    }

    /// Three towns, the first full and about to send settlers, the last just founded by some.
    fn play_towns() -> TownPlay {
        let mut p = play_full();
        for n in 1..3_u32 {
            p.county.found(0, None, u64::from(n), plots_of(&villages().0, |_| 1.0), Resources::default(), 900).ok();
            let t = &mut p.county.towns[0];
            let e = t.spawn();
            t.groups.insert(e, Group::new(Kind::default(), 12 * n, Permille::ONE));
        }
        while p.villages.len() < p.county.towns.len() {
            let new = PlayedVillage { settlement: 7 + p.villages.len(), ..villages().1 };
            p.villages.push(Village::new(p.villages.len(), new, Some((0, vec![DVec2::ZERO, DVec2::new(900.0, 0.0)]))));
        }
        p.scout_wants_parcels();
        p.scout_in(vec![(5, DVec2::ZERO)]);
        p.add_spot(a_spot(DVec2::new(0.0, 900.0), Resources::default().and(Resource::Iron)));
        p.parcel_done();
        pass(&mut p, 3);
        p.turn_to_all();
        p
    }

    #[test]
    fn a_mayors_settlers_find_a_place_and_go_unless_refused() {
        let mut p = play_full();
        let ours = p.ours().count();
        assert_eq!(p.scout_wants_parcels(), Some(0), "{:?}", p.town().party());
        assert_eq!(p.wants_parcels(), None, "the player looks for nothing");
        p.scout_in(vec![(5, DVec2::ZERO)]);
        assert_eq!((p.scout_wants_parcels(), p.next_parcel()), (None, Some((0, (5, DVec2::ZERO)))));
        p.add_spot(a_spot(DVec2::new(900.0, 0.0), Resources::default()));
        p.add_spot(a_spot(DVec2::new(0.0, 900.0), Resources::default().and(Resource::Iron)));
        assert!(p.search.places.is_empty());
        let mut desk = Desk::new(1_600.0, 900.0);
        assert!(!desk.frame(&mut p, Vec::new()).iter().any(|t| t.0 == "Settlers"));
        p.parcel_done();
        assert!(p.log.iter().any(|l| l.text.contains("would found a village")));
        desk.frame(&mut p, Vec::new());
        let card = desk.frame(&mut p, Vec::new());
        for what in ["Settlers", "They go in 10 days."] {
            assert!(card.iter().any(|t| t.0 == what), "{what} in {card:?}");
        }
        assert!(card.iter().any(|t| t.0.starts_with("Open land · fair soil, iron")), "{card:?}");

        // A search of the player's own forgets the places found, so they are looked for again.
        p.tool = Some(Tool::Found);
        assert_eq!(p.scout_wants_parcels(), None);
        p.put_tool_away();
        assert_eq!(p.scout_wants_parcels(), Some(0));
        p.scout_in(vec![(5, DVec2::ZERO)]);
        p.add_spot(a_spot(DVec2::new(900.0, 0.0), Resources::default()));
        p.parcel_done();
        assert_eq!(p.log.iter().filter(|l| l.text.contains("would found")).count(), 1);
        assert_eq!(p.chosen_place(), None, "not yet");

        let mut stays = TownPlay { county: p.county.clone(), ..play() };
        stays.scout = p.scout.take();
        desk.click(&mut stays, "Stay here", 0.0);
        assert!(stays.town().party().is_none() && stays.scout_wants_parcels().is_none());

        p.scout_wants_parcels();
        p.scout_in(vec![(5, DVec2::ZERO)]);
        p.add_spot(a_spot(DVec2::new(900.0, 0.0), Resources::default()));
        p.parcel_done();
        desk.click(&mut p, "Go now", 0.0);
        assert_eq!(p.chosen_place(), Some(Chosen::Found(0)));
        let road = vec![DVec2::ZERO, DVec2::new(900.0, 0.0)];
        let new = PlayedVillage { settlement: 7, ..villages().1 };
        assert!(!p.founded(1, new, road, Resources::default(), Climate::default(), |_| 1.0), "the player stays");
        assert_eq!((p.here, p.ours().count()), (0, ours + 1));
        let last = p.villages.len() - 1;
        assert!(p.county.towns[last].leader().is_some());
        assert!(p.log.last().is_some_and(|l| l.text.contains("Founded by settlers")));
        assert_eq!(p.chosen_place(), None);
    }

    #[test]
    fn with_nowhere_to_go_the_settlers_stay() {
        let mut p = play_full();
        for _ in 0..3 {
            if p.scout_wants_parcels().is_some() {
                p.scout_in(Vec::new());
            }
        }
        assert!(p.town().party().is_none() && p.scout.is_none());
    }

    #[test]
    fn the_ledger_can_be_open_at_all_towns() {
        let mut p = play_full();
        let mut desk = Desk::new(890.0, 1_800.0);
        p.turn_to_all();
        assert!(!p.is_at_all(), "there is only one");
        p.county.found(0, None, 1, plots_of(&villages().0, |_| 1.0), Resources::default(), 900).expect("founded");
        let new = PlayedVillage { settlement: 7, ..villages().1 };
        p.villages.push(Village::new(2, new, Some((0, vec![DVec2::ZERO, DVec2::new(900.0, 0.0)]))));
        assert!(p.county.is_players(2) && !p.county.is_players(1));
        p.go_to(0);
        desk.click(&mut p, "All", 0.0);
        assert!(p.is_at_all());
        let all = read_ledger(&mut p);
        for what in ["Your confederation", "Mayor", "You look after it", "Of goods and work", "Of building", "Of trade", "What each should work towards", "It has no guild hall."] {
            assert!(all.contains(what), "{what} in {all}");
        }
        assert!(!all.contains("Send to") && !all.contains("Guild hall"), "{all}");
        p.page = Page::Hall;
        let aim = |p: &TownPlay| p.county.towns[0].hall().and_then(Hall::aim);
        desk.click(&mut p, "Goods", 0.0);
        assert_eq!(aim(&p), Some(sim::town::hall::Aim::Goods));
        desk.click(&mut p, "Goods", 0.0);
        assert_eq!(aim(&p), None);
        p.page = Page::People;
        let name = p.villages[2].name.clone();
        desk.click(&mut p, &name, 0.0);
        assert_eq!((p.here, p.is_at_all(), p.page), (2, false, Page::People));
    }

    #[test]
    fn far_off_each_page_about_all_towns_has_a_tab_beside_the_books() {
        let mut p = play_towns();
        let mut desk = Desk::new(1_600.0, 900.0);
        let has = |all: &[(String, egui::Pos2)], what: &str| all.iter().any(|t| t.0 == what);
        p.open_page(Page::Merchants);
        p.look_at(over(500.0, 250.0, 2_000.0));
        desk.frame(&mut p, Vec::new());
        let all = desk.frame(&mut p, Vec::new());
        for tab in ["Balance sheet", "People", "Work", "Building", "Merchants", "The Hall", "Chronicle"] {
            assert_eq!(all.iter().filter(|t| t.0 == tab).count(), 1, "{tab}, with no window open: {all:?}");
        }
        desk.click(&mut p, "Work", 0.0);
        desk.click(&mut p, "The Hall", 0.0);
        desk.click(&mut p, "Balance sheet", 0.0);
        desk.frame(&mut p, Vec::new());
        let all = desk.frame(&mut p, Vec::new());
        for what in ["posts free", "What each should work towards", "All together"] {
            assert!(has(&all, what), "{what} in {all:?}");
        }
        let aim = |p: &TownPlay| p.county.towns[0].hall().and_then(Hall::aim);
        // The books lie over it, until their tab puts them away.
        desk.click(&mut p, "Balance sheet", 0.0);
        // The aims are below what is there of the realm and the decrees.
        let page = desk.frame(&mut p, Vec::new()).into_iter().find(|t| t.0 == "What you decree").expect("the page of the halls").1;
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -400.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: egui::Modifiers::default() };
        desk.frame(&mut p, vec![egui::Event::PointerMoved(page), wheel]);
        desk.settle(&mut p);
        desk.click(&mut p, "Goods", 0.0);
        assert_eq!(aim(&p), Some(sim::town::hall::Aim::Goods));

        // A town's own windows are as they were.
        p.look_at(over(0.0, 0.0, 200.0));
        desk.frame(&mut p, Vec::new());
        let near = desk.frame(&mut p, Vec::new());
        assert!(!has(&near, "All together") && !has(&near, "Balance sheet") && !has(&near, "posts free"), "{near:?}");
        assert_eq!(near.iter().filter(|t| t.0 == "Merchants").count(), 2, "its tab and its window: {near:?}");
    }

    #[test]
    fn a_mayor_is_given_towns_and_decrees_hold_in_all_of_them() {
        use sim::town::decrees::Decree;
        let mut p = play_towns();
        let mut desk = Desk::new(390.0, 3_000.0);
        p.page = Page::Hall;
        let text = read_ledger(&mut p);
        assert!(text.contains("Up to 3 hold in all your towns") && text.contains("Mayor"), "{text}");
        // The others have no hall yet, so nobody could look after them.
        assert!(!text.contains("Governor"), "{text}");

        for (name, d) in [("10 more houses", Decree::Houses(10)), ("Heavy taxes", Decree::Tax(Permille::new(150))), ("Keep the fields", Decree::KeepFields)] {
            desk.click(&mut p, name, 0.0);
            assert_eq!(p.county.decrees().last().map(|s| s.decree), Some(d));
        }
        desk.click(&mut p, "Full granaries", 0.0);
        assert_eq!(p.county.decrees().len(), 3, "no more than three");
        // One about the same thing takes the place of the other.
        desk.click(&mut p, "Light taxes", 0.0);
        assert_eq!(p.county.decrees()[1].decree, Decree::Tax(Permille::new(20)));
        assert!(read_ledger(&mut p).contains("0 of 10 built"));
        desk.click(&mut p, "Keep the fields", 0.0);
        assert_eq!(p.county.decrees().len(), 2);

        let seat = p.keepers_name(0);
        put_up_halls(&mut p);
        assert!(read_ledger(&mut p).contains("Governor\nNobody"), "{}", read_ledger(&mut p));
        p.county.give(2, 0).expect("given");
        pass(&mut p, 1);
        let text = read_ledger(&mut p);
        assert!(text.contains(&format!("Governor {seat}")) && text.contains(&format!("{seat} of {}", p.villages[0].name)), "{text}");
        assert!(p.log.iter().any(|l| l.text.contains("is governor")), "{:?}", p.log.last());
        p.go_to(2);
        p.page = Page::Hall;
        assert!(read_ledger(&mut p).contains("is governor here, and it is run their way"));
        p.go_to(0);
        assert!(read_ledger(&mut p).contains(&format!("They govern {} too.", p.villages[2].name)));
        pass(&mut p, sim::town::governor::WING_DAYS);
        let level = here(p.changes()).into_iter().find(|c| c.1.purpose == Purpose::Hall).map(|c| c.1.level);
        assert_eq!(level, Some(GOVERNORS_LEVEL));
    }

    /// A hall in every town that has none.
    fn put_up_halls(p: &mut TownPlay) {
        for k in p.our_numbers() {
            let t = &mut p.county.towns[k];
            if t.hall().is_none() {
                let kind = BuildingKind::GuildHall;
                let free = t.plots.iter().find(|(_, p)| p.ground == Ground::Village && t.building_on(p.id).is_none()).map(|(e, _)| e);
                let b = t.spawn();
                t.buildings.insert(b, Building { kind, plot: free.expect("room"), work: kind.labour() });
            }
        }
        pass(p, 1);
    }

    #[test]
    fn a_peasant_village_is_shown_as_it_was() {
        let mut p = play();
        let text = read_ledger(&mut p);
        assert!(text.contains("8 souls, 8 beds") && text.contains("8 peasants"), "{text}");
        for not in ["8 townsfolk", "Crafts\n", "Tools\n", "Diggers", "ready to become"] {
            assert!(!text.contains(not), "{not} in {text}");
        }
        assert_eq!(text.matches("Happiness").count(), 1);
    }

    #[test]
    fn the_panel_tells_of_money_and_salaries_are_the_same_everywhere() {
        let mut p = play_two();
        let text = read_ledger(&mut p);
        for what in ["In the treasury\ncoins\n500", "auto", "Savings tax", "they have 20.00 each", "Of goods", "4.00"] {
            assert!(text.contains(what), "{what} in {text}");
        }
        assert!(!text.contains("Of the townsfolk") && !text.contains("cannot pay"), "{text}");
        p.order(Command::SetSalary { job: Job::Builder, pay: 115 });
        assert_eq!([0, 1].map(|k| p.county.towns[k].salary(Job::Builder)), [115, 115]);
        assert_eq!([0, 1].map(|k| p.county.towns[k].is_auto_pay(Job::Builder)), [false, false]);
        p.order(Command::SetPosts { job: Job::Builder, count: 3 });
        let text = read_ledger(&mut p);
        assert!(text.contains("No more builders: they get 1.15, and want 1.25"), "{text}");
        p.order(Command::SetAutoSalary { job: Job::Builder });
        assert_eq!([0, 1].map(|k| p.county.towns[k].salary(Job::Builder)), [400, 400]);
        assert!(salary_hint(Job::Smith, [0; 2]).contains("Townsfolk do it for 2.75 or more, 3.25"));
    }

    /// A reason is given if and only if the rules refuse a building on every plot.
    #[test]
    fn there_is_a_reason_whenever_nothing_can_be_built() {
        let bare = |mut p: TownPlay| {
            p.county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 16, Stock::new(640, 0, 0));
            p
        };
        let full = |mut p: TownPlay| {
            for x in 1..10 {
                let kind = if x > 6 { BuildingKind::Farm } else { BuildingKind::House };
                p.order(Command::Build { plot: PlotId(x), kind });
            }
            p
        };
        let homeless = |mut p: TownPlay| {
            for x in 1..10 {
                p.order(Command::Demolish { plot: PlotId(x) });
            }
            p
        };
        let (mut refused, mut fine) = (0, 0);
        for p in [play(), play_hopeful(3), play_busy(), bare(play()), full(play()), full(play_hopeful(3)), homeless(play_hopeful(3)), bare(play_two())] {
            for kind in BuildingKind::ALL {
                let can = p.plots().iter().any(|q| p.town().can_build(q.id(), kind).is_ok());
                let why = p.why_not_build(kind);
                assert_eq!(can, why.is_empty(), "{kind:?}: {why:?}");
                assert!(why.iter().all(|r| r.short.len() <= 28 && !r.full.is_empty() && !r.fix.is_empty()), "{why:?}");
                if can { fine += 1 } else { refused += 1 }
            }
            assert_eq!(p.county.can_found(0).is_ok(), p.in_the_way(Tool::Found).is_empty());
        }
        assert!(refused > 20 && fine > 20, "{refused} {fine}");
    }

    #[test]
    fn the_reason_says_how_much_is_missing_and_what_would_help() {
        let mut p = play_hopeful(3);
        p.county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 16, Stock::new(640, 45, 0)).with_resources(Resources::default().and(Resource::Stone));
        let all = |p: &TownPlay, k| p.why_not_build(k).iter().map(|r| format!("{}. {}. {}.", r.short, r.full, r.fix)).collect::<Vec<_>>().join("\n");
        let church = all(&p, BuildingKind::Church);
        assert_eq!(church, "Needs 15 more wood. It takes 60 wood and there is 45: 15 more needed. Build a woodcutter's hut to make some.");
        let townhouse = all(&p, BuildingKind::Townhouse);
        for what in ["no peasant here can. Build a church", "It takes 4 stone and there is 0: 4 more needed. Build a quarry"] {
            assert!(townhouse.contains(what), "{what} in {townhouse}");
        }
        let kind = Kind { education: Education::Basic, ..Kind::default() };
        let e = p.county.towns[0].spawn();
        p.county.towns[0].groups.insert(e, Group::new(kind, 2, Permille::new(600)));
        let townhouse = all(&p, BuildingKind::Townhouse);
        assert!(townhouse.contains("2 peasants here can read, but even the happiest are only 60% happy. It takes 75%"), "{townhouse}");
        assert!(all(&p, BuildingKind::IronMine).starts_with("No iron in this parcel"));

        // Another village has some.
        let mut p = play_two();
        p.go_to(1);
        p.county.towns[1] = Town::with(1, plots_of(&villages().1, |_| 1.0), 8, Stock::new(640, 45, 0));
        assert!(all(&p, BuildingKind::Church).ends_with("could send it with a trading post."), "{}", all(&p, BuildingKind::Church));
    }

    /// On a phone nothing can be pointed at: a tap has to do.
    #[test]
    fn a_tap_on_a_phone_tells_why() {
        let mut p = play();
        p.page = Page::Building;
        let mut desk = Desk::new(390.0, 844.0);
        desk.click(&mut p, "Townhouse", 0.0);
        assert_eq!(p.tool, Some(Tool::Build(BuildingKind::Townhouse)));
        desk.frame(&mut p, Vec::new());
        let card = desk.frame(&mut p, Vec::new());
        let why = card.iter().find(|t| t.0.starts_with("It takes a happy peasant who can read")).unwrap_or_else(|| panic!("{card:?}"));
        assert!(egui::Rect::from_min_size(egui::Pos2::ZERO, desk.size).contains(why.1));
        desk.click(&mut p, "Tap here to put the order away", 0.0);
        assert_eq!(p.tool, None);
    }

    /// A neighbour next door, everybody dealt their ambitions, and the player looks at theirs.
    fn play_dealt(seed: u64) -> TownPlay {
        let mut p = play();
        p.add_neighbour(1, villages().1, vec![DVec2::ZERO, DVec2::new(1_000.0, 0.0)], Resources::default(), |_| 1.0);
        p.deal_ambitions(seed);
        p.turn_up_ambitions();
        p
    }

    fn says(all: &[(String, egui::Pos2)], what: &str) -> bool {
        all.iter().any(|t| t.0.contains(what))
    }

    /// Picks two of the cards, and keeps them.
    fn keep_two(desk: &mut Desk, p: &mut TownPlay) {
        for _ in 0..2 {
            desk.settle(p);
            desk.click(p, "Keep this", 0.0);
        }
        desk.click(p, "Keep these two", 0.0);
        assert!(!p.cards_wait());
    }

    /// Clicks a button of the World panel.
    fn try_it(p: &mut TownPlay, text: &str) {
        let ctx = egui::Context::default();
        let mut frame = |events| {
            let input = egui::RawInput { events, ..Default::default() };
            words(ctx.run_ui(input, |ui| p.try_ambitions(ui)))
        };
        frame(Vec::new());
        let all = frame(Vec::new());
        let at = all.iter().find(|t| t.0 == text).unwrap_or_else(|| panic!("{text} in {all:?}")).1;
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() };
        frame(vec![egui::Event::PointerMoved(at)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
    }

    #[test]
    fn the_ambitions_wait_until_they_are_asked_for() {
        for (width, height) in [(1_600.0, 900.0), (390.0, 844.0), (844.0, 390.0)] {
            let mut p = play_dealt(4);
            p.put_ambitions_down();
            let mut desk = Desk::new(width, height);
            desk.settle(&mut p);
            assert!(!says(&desk.frame(&mut p, Vec::new()), "Keep two"), "{width}");
            p.paused = false;
            p.advance(2.5 * REAL_DAY_S);
            let day = p.town().tick;
            assert!(day > 0, "nothing holds the game up");

            p.turn_up_ambitions();
            desk.settle(&mut p);
            p.advance(2.5 * REAL_DAY_S);
            assert_eq!(p.town().tick, day, "it waits while they choose");
            desk.click(&mut p, "×", 0.0);
            desk.settle(&mut p);
            assert!(!says(&desk.frame(&mut p, Vec::new()), "Keep two") && !p.cards_wait(), "{width}");

            p.turn_up_ambitions();
            keep_two(&mut desk, &mut p);
        }
    }

    #[test]
    fn the_game_waits_until_two_ambitions_are_kept() {
        for (width, height) in [(1_600.0, 900.0), (390.0, 844.0), (844.0, 390.0)] {
            let mut p = play_dealt(4);
            let mut desk = Desk::new(width, height);
            p.paused = false;
            p.advance(5.0);
            assert_eq!(p.town().tick, 0, "nobody has chosen yet");
            desk.click(&mut p, "Keep these two", 0.0);
            assert!(p.cards_wait(), "two have to be picked first");
            keep_two(&mut desk, &mut p);
            desk.frame(&mut p, Vec::new());
            let now = desk.frame(&mut p, Vec::new());
            assert!(says(&now, "Your ambitions"), "{now:?}");
            desk.click(&mut p, "Put them down", 0.0);
            assert!(!says(&desk.frame(&mut p, Vec::new()), "Your ambitions"), "{width}");
            p.advance(2.5 * REAL_DAY_S);
            assert_eq!(p.town().tick, 2);
        }
    }

    #[test]
    fn a_bell_tells_neither_who_nor_what_and_both_cards_end_the_game() {
        let mut p = play_dealt(4);
        let mut desk = Desk::new(1_600.0, 900.0);
        keep_two(&mut desk, &mut p);
        p.put_ambitions_down();
        try_it(&mut p, "Fulfil one of neighbour 1's");
        desk.frame(&mut p, Vec::new());
        let now = desk.frame(&mut p, Vec::new());
        assert!(says(&now, "A bell rings"), "{now:?}");
        assert_eq!(p.log.last().map(|l| l.text.as_str()), Some("A bell rings across the map: somebody has fulfilled an ambition"));
        assert!(!p.log.iter().any(|l| l.text.contains("You fulfilled")), "{:?}", p.log);

        try_it(&mut p, "Fulfil your first");
        assert!(p.log.iter().any(|l| l.text.starts_with("You fulfilled an ambition")), "{:?}", p.log);
        assert!(!p.cards_wait());
        try_it(&mut p, "Fulfil your second");
        assert!(p.cards_wait() && p.paused);
        desk.frame(&mut p, Vec::new());
        let end = desk.frame(&mut p, Vec::new());
        for what in ["You won", "What you were after", "What Millbrook was after", "Not fulfilled"] {
            assert!(says(&end, what), "{what} in {end:?}");
        }
        desk.click(&mut p, "Carry on in it", 0.0);
        assert!(!p.cards_wait());
        p.paused = false;
        p.advance(2.5 * REAL_DAY_S);
        assert!(p.town().tick > 0, "the world goes on");
    }

    #[test]
    fn at_the_latest_finish_the_cards_are_turned_over_too() {
        let mut p = play_dealt(4);
        keep_two(&mut Desk::new(1_600.0, 900.0), &mut p);
        try_it(&mut p, "Fulfil one of neighbour 1's");
        try_it(&mut p, "Call the latest finish");
        assert!(p.cards_wait());
        assert_eq!(p.log.last().map(|l| l.text.as_str()), Some("The game ended. Millbrook fulfilled the most."));
    }

    /// `cargo test --profile fast draws_the_ambitions -- --ignored`, then see `target/ledger`.
    #[test]
    #[ignore = "makes pictures"]
    fn draws_the_ambitions() {
        let dir = std::path::Path::new("target/ledger");
        std::fs::create_dir_all(dir).expect("a place for them");
        let sizes = [("desktop", [1600, 900]), ("phone", [390, 844]), ("sideways", [844, 390]), ("small", [1024, 640])];
        std::thread::scope(|s| {
            for (name, size) in sizes {
                s.spawn(move || {
                    let shoot = |p: &mut TownPlay, what: &str| {
                        let mut look = Look::default();
                        crate::style::shot::shoot(&dir.join(format!("ambitions-{name}-{what}.png")), size, look, |ctx, style| {
                            p.show(ctx, style, &mut look);
                        });
                    };
                    let mut p = play_dealt(4);
                    let mut desk = Desk::new(size[0] as f32, size[1] as f32);
                    desk.settle(&mut p);
                    shoot(&mut p, "1-deal");
                    for _ in 0..2 {
                        desk.settle(&mut p);
                        desk.click(&mut p, "Keep this", 0.0);
                    }
                    desk.settle(&mut p);
                    shoot(&mut p, "2-picked");
                    desk.click(&mut p, "Keep these two", 0.0);
                    for _ in 0..16 {
                        desk.frame(&mut p, Vec::new());
                    }
                    shoot(&mut p, "2-thrown");
                    desk.settle(&mut p);
                    shoot(&mut p, "3-own");
                    p.put_ambitions_down();
                    try_it(&mut p, "Fulfil your first");
                    shoot(&mut p, "4-bell");
                    try_it(&mut p, "Fulfil your second");
                    shoot(&mut p, "5-end");
                });
            }
        });
    }

    /// What the camera shows, `half_m` across to either side of a place.
    fn over(x: f64, y: f64, half_m: f64) -> View {
        let middle = DVec2::new(x, y);
        let corner = |sx: f64, sy: f64| middle + DVec2::new(sx, sy) * half_m;
        View { middle, half_m, corners: [corner(-1.0, -0.6), corner(1.0, -0.6), corner(1.0, 0.6), corner(-1.0, 0.6)] }
    }

    #[test]
    fn the_camera_decides_which_town_is_turned_to_and_how_everything_looks() {
        let mut p = play_two();
        p.set_climate(Climate::Boreal);
        let (one, two) = ((60.0, 0.0), (1_060.0, 500.0));
        p.villages[1].hearth = DVec2::new(1_000.0, 500.0);
        for site in &mut p.villages[1].plots {
            site.site.middle += DVec2::new(1_000.0, 500.0);
        }
        let mut desk = Desk::new(1_600.0, 900.0);
        let mut seen = |p: &mut TownPlay, at: (f64, f64), half: f64| {
            p.look_at(over(at.0, at.1, half));
            desk.frame(p, Vec::new());
            (p.here, p.desk.away, p.dress(&desk.ctx))
        };
        assert_eq!(seen(&mut p, one, 300.0), (0, false, Dress::Oceanic));
        assert_eq!(seen(&mut p, two, 300.0), (1, false, Dress::Boreal), "the camera went there");
        assert_eq!(seen(&mut p, two, 900.0), (1, true, Dress::Plain), "too far off");
        assert_eq!(seen(&mut p, one, 300.0), (0, false, Dress::Oceanic));
        assert_eq!(seen(&mut p, (5_000.0, 5_000.0), 300.0), (0, true, Dress::Plain), "nobody lives there");

        // While a place for a new town is looked for, the camera can go anywhere.
        seen(&mut p, one, 300.0);
        p.pick_up(Tool::Found);
        assert_eq!(seen(&mut p, two, 2_200.0), (0, false, Dress::Oceanic));
        assert_eq!(p.tool, Some(Tool::Found));
    }

    #[test]
    fn far_off_there_is_a_summary_and_a_click_on_a_town_goes_there() {
        let mut p = play_two();
        p.villages[1].hearth = DVec2::new(1_000.0, 500.0);
        let mut desk = Desk::new(1_600.0, 900.0);
        p.look_at(over(500.0, 250.0, 2_000.0));
        desk.frame(&mut p, Vec::new());
        let all = desk.frame(&mut p, Vec::new());
        let people = format!("{} people", p.county.towns.iter().map(Town::population).sum::<u32>());
        for what in ["Your confederation", "2 towns", people.as_str()] {
            assert!(all.iter().any(|t| t.0 == what), "{what} in {all:?}");
        }
        assert!(!all.iter().any(|t| ["Stores", "Buildings"].contains(&t.0.as_str())), "{all:?}");
        p.take_view();
        p.point_at(Some(DVec2::new(1_050.0, 480.0)));
        p.click();
        assert_eq!((p.here, p.desk.away, p.take_view()), (1, false, Some(DVec2::new(1_000.0, 500.0))));
        assert_eq!(p.take_view(), None, "once");
    }

    #[test]
    fn far_off_the_books_of_all_towns_are_laid_side_by_side() {
        let mut p = play_busy();
        // A town of the player's beside the neighbour, which has no line.
        p.county.towns.push(Town::with(1, plots_of(&villages().0, |_| 1.0), 4, Stock::new(640, 480, 160)));
        let mut v = Village::new(0, villages().0, None);
        (v.name, v.hearth) = ("Oakham".into(), DVec2::new(3_000.0, 0.0));
        p.villages.push(v);
        let mut desk = Desk::new(1_600.0, 900.0);
        p.look_at(over(500.0, 250.0, 2_000.0));
        desk.frame(&mut p, Vec::new());
        let has = |all: &[(String, egui::Pos2)], what: &str| all.iter().any(|t| t.0 == what);
        assert!(!has(&desk.frame(&mut p, Vec::new()), "All together"), "closed until it is asked for");
        desk.click(&mut p, "Balance sheet", 0.0);
        desk.frame(&mut p, Vec::new());
        let all = desk.frame(&mut p, Vec::new());
        let line = |name: &str| -> Vec<String> {
            let is_name = |t: &&(String, egui::Pos2)| t.0 == name && t.1.y > 110.0;
            let y = all.iter().find(is_name).unwrap_or_else(|| panic!("{name} in {all:?}")).1.y;
            let mut row: Vec<_> = all.iter().filter(|t| (t.1.y - y).abs() < 9.0 && t.1.x > 220.0).collect();
            row.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
            row.into_iter().map(|t| t.0.clone()).collect()
        };
        for (name, k) in [("Ashby", 0), ("Oakham", 2)] {
            let (t, b) = (&p.county.towns[k], p.county.towns[k].books());
            let [sales, tax, trade, paid] = [i64::from(b.sales), i64::from(b.tax), i64::from(b.sold) - i64::from(b.bought), -i64::from(b.paid)];
            let mut wants = vec![name.to_string(), t.population().to_string(), format!("{}%", t.educated() * 100 / t.population()), format!("{}%", t.happiness().get() / 10)];
            wants.extend([sales, tax, trade, paid, sales + tax + trade + paid].map(|n| if n == 0 { "0".to_string() } else { signed(n) }));
            assert_eq!(line(name), wants);
        }
        let (net, _) = p.yesterday();
        assert_eq!((line("All together")[1].clone(), line("All together").pop()), ((p.county.towns[0].population() + 4).to_string(), Some(signed(net))));
        assert!(!has(&all, "Millbrook") && !has(&all, "Stores"), "{all:?}");

        // It can be closed again, and a name goes there.
        desk.click(&mut p, "×", 0.0);
        desk.frame(&mut p, Vec::new());
        assert!(!has(&desk.frame(&mut p, Vec::new()), "All together"));
        desk.click(&mut p, "Balance sheet", 0.0);
        let now = desk.frame(&mut p, Vec::new());
        let oakham = now.iter().find(|t| t.0 == "Oakham" && t.1.y > 110.0).expect("its line").1;
        desk.click_at(&mut p, oakham);
        assert_eq!((p.here, p.desk.away), (2, false));
        desk.frame(&mut p, Vec::new());
        let now = desk.frame(&mut p, Vec::new());
        assert!(!has(&now, "Balance sheet") && has(&now, "Stores"), "{now:?}");
    }

    #[test]
    fn tabs_open_windows_and_the_drawer_has_the_buildings() {
        let mut p = play_busy();
        let mut desk = Desk::new(1_600.0, 900.0);
        desk.click(&mut p, "Stores", 0.0);
        desk.click(&mut p, "Merchants", 0.0);
        assert_eq!(p.desk.windows, [Page::Stores, Page::Merchants], "side by side");
        desk.frame(&mut p, Vec::new());
        let all = desk.frame(&mut p, Vec::new());
        for what in ["Grain", "Meat", "Game"] {
            assert!(all.iter().any(|t| t.0 == what), "{what} in {all:?}");
        }
        // The tab, and not the title of the window.
        let tab = all.iter().filter(|t| t.0 == "Stores").map(|t| t.1).min_by(|a, b| a.x.total_cmp(&b.x)).expect("a tab");
        desk.click_at(&mut p, tab);
        assert_eq!(p.desk.windows, [Page::Merchants]);
        desk.click(&mut p, "×", 0.0);
        assert!(p.desk.windows.is_empty());

        desk.click(&mut p, "House", 0.0);
        assert_eq!(p.tool, Some(Tool::Build(BuildingKind::House)));
        desk.click(&mut p, "Demolish", 0.0);
        assert_eq!(p.tool, Some(Tool::Demolish));
        desk.click(&mut p, "Demolish", 0.0);
        assert_eq!(p.tool, None);

        // Work has a button for the posts and one for the pay.
        desk.click(&mut p, "Work", 0.0);
        desk.frame(&mut p, Vec::new());
        let all = desk.frame(&mut p, Vec::new());
        assert!(all.iter().any(|t| t.0 == "Work and pay") && all.iter().any(|t| t.0 == "Farmers"), "{all:?}");

        // At the neighbour's there is nothing to build.
        p.go_to(1);
        desk.frame(&mut p, Vec::new());
        let all = desk.frame(&mut p, Vec::new());
        assert!(!all.iter().any(|t| ["Buildings", "Work"].contains(&t.0.as_str())), "{all:?}");
    }

    #[test]
    fn a_window_can_be_moved() {
        let mut p = play_busy();
        let mut desk = Desk::new(1_600.0, 900.0);
        p.open_page(Page::Stores);
        let title = |desk: &mut Desk, p: &mut TownPlay| {
            desk.frame(p, Vec::new());
            let all = desk.frame(p, Vec::new());
            all.iter().filter(|t| t.0 == "Stores").map(|t| t.1).max_by(|a, b| a.x.total_cmp(&b.x)).expect("its title")
        };
        let was = title(&mut desk, &mut p);
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() };
        let to = was + egui::vec2(300.0, 60.0);
        for event in [egui::Event::PointerMoved(was), button(was, true), egui::Event::PointerMoved(to), button(to, false)] {
            desk.frame(&mut p, vec![event]);
        }
        let now = title(&mut desk, &mut p);
        assert!((now - to).length() < 3.0, "from {was} to {now}, not {to}");
        assert_eq!(p.desk.windows, [Page::Stores]);
    }

    #[test]
    fn only_the_players_towns_have_banners_from_the_left() {
        let mut p = play_busy();
        let mut desk = Desk::new(1_600.0, 900.0);
        for here in [0, 1] {
            p.go_to(here);
            desk.frame(&mut p, Vec::new());
            let all = desk.frame(&mut p, Vec::new());
            // Between the panel and the clock.
            let mut row = all.iter().filter(|t| t.1.y < 100.0 && (530.0..1_200.0).contains(&t.1.x) && t.0 != "!");
            assert!(row.clone().next().is_some_and(|t| t.1.x < 650.0), "{all:?}");
            assert!(row.all(|t| t.0 == "Ashby"), "{all:?}");
        }
    }

    #[test]
    fn many_banners_fit_and_the_one_turned_to_is_among_those_seen() {
        let mut p = play_two();
        for k in 0..12 {
            p.county.towns.push(Town::with(1, plots_of(&villages().0, |_| 1.0), 4, Stock::default()));
            let mut v = Village::new(0, villages().0, None);
            v.name = format!("Town{k}");
            v.hearth = DVec2::new(5_000.0 + 1_000.0 * f64::from(k), 0.0);
            p.villages.push(v);
        }
        for size in [(1_600.0, 900.0), (1_024.0, 640.0)] {
            let mut desk = Desk::new(size.0, size.1);
            for to in [13, 0] {
                p.go_to(to);
                let mut all = Vec::new();
                for _ in 0..60 {
                    all = desk.frame(&mut p, Vec::new());
                }
                let name = p.villages[to].name.clone();
                // Under the banner, and not in the panel.
                let seen = |t: &&(String, egui::Pos2)| t.0 == name && t.1.x > 582.0 * size.0 / 1_600.0;
                let at = all.iter().find(seen).unwrap_or_else(|| panic!("{name} in {all:?}")).1;
                assert!(at.x < size.0 * 0.75 && at.y < size.1 * 0.12, "{name} at {at}");
            }
        }
    }

    #[test]
    fn free_land_tells_what_a_town_there_would_have() {
        let mut p = play_two();
        let mut desk = Desk::new(1_600.0, 900.0);
        p.look_at(over(9_000.0, 0.0, 300.0));
        assert_eq!(p.over_land(), Some(DVec2::new(9_000.0, 0.0)));
        let land = |town, beside| Land { parcel: 7, has: Resources::default().and(Resource::Stone), climate: Climate::Boreal, town, beside };
        p.set_land(Some(land(None, vec![0])));
        assert!(p.knows_land(7) && !p.knows_land(8));
        desk.frame(&mut p, Vec::new());
        let all = desk.frame(&mut p, Vec::new());
        for what in ["Free land", "Boreal climate", "Stone", "Ashby", "9.0 km"] {
            assert!(all.iter().any(|t| t.0 == what), "{what} in {all:?}");
        }
        desk.click(&mut p, "Found a town from Ashby", 0.0);
        assert_eq!((p.here, p.desk.away, p.tool), (0, false, Some(Tool::Found)));

        p.put_tool_away();
        p.look_at(over(9_000.0, 0.0, 300.0));
        p.set_land(Some(land(Some(4), Vec::new())));
        desk.frame(&mut p, Vec::new());
        let all = desk.frame(&mut p, Vec::new());
        assert!(all.iter().any(|t| t.0 == "Millbrook's land") && !all.iter().any(|t| t.0.starts_with("Found a town from")), "{all:?}");
    }

    #[test]
    fn the_size_changes_when_the_slider_is_let_go() {
        let mut p = play();
        let mut desk = Desk::new(1_600.0, 900.0);
        p.settings = true;
        desk.frame(&mut p, Vec::new());
        let find = |all: &[(String, egui::Pos2)], what: &str| all.iter().find(|t| t.0 == what).map(|t| t.1);
        let all = desk.frame(&mut p, Vec::new());
        // On the right: a church costs 90 days of work.
        let now = all.iter().find(|t| t.0 == "90" && t.1.x > 1_200.0).expect("how large it is now").1;
        let at = now - egui::vec2(45.0, 0.0);
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() };
        let title = find(&all, "Ashby");
        for event in [egui::Event::PointerMoved(at), button(true)] {
            desk.frame(&mut p, vec![event]);
        }
        let held = desk.frame(&mut p, Vec::new());
        assert_eq!((desk.look.size, find(&held, "Ashby")), (None, title), "not yet: {held:?}");
        desk.frame(&mut p, vec![button(false)]);
        assert!(desk.look.size > Some(150), "{:?}", desk.look.size);
        assert!(find(&desk.frame(&mut p, Vec::new()), "Ashby") != title);
    }

    #[test]
    fn the_clock_tells_the_time_of_year() {
        assert_eq!(time_of_year(0), "Year 1, early spring");
        assert_eq!(time_of_year(SEASON_DAYS + 5), "Year 1, high summer");
        assert_eq!(time_of_year(4 * SEASON_DAYS - 1), "Year 1, late winter");
        assert_eq!(time_of_year(4 * SEASON_DAYS), "Year 2, early spring");
        assert_eq!(date(4 * SEASON_DAYS + 14), "Year 2, summer 3");
    }

    /// A world of three parcels beside each other, 1 km each: the first town's, free land with
    /// stone, and the sea, with a river from the second into it.
    fn a_survey() -> Survey {
        Survey::plain([Resources::default().and(Resource::Fish), Resources::default().and(Resource::Stone).on(Soil::Rich)])
    }

    /// The colour of a view at a place, as it is drawn.
    fn seen_at(p: &mut TownPlay, desk: &Desk, x: f64) -> egui::Color32 {
        p.colour_view(&desk.ctx);
        p.view_colour(DVec2::new(x, 0.0)).expect("a view is open")
    }

    #[test]
    fn a_view_opens_from_its_button_and_with_a_key_and_asks_for_the_world_once() {
        for size in [(1_600.0, 900.0), (390.0, 844.0)] {
            let mut p = play();
            p.open = false;
            let mut desk = Desk::new(size.0, size.1);
            let shows = |desk: &mut Desk, p: &mut TownPlay, text: &str| {
                desk.frame(p, Vec::new());
                desk.frame(p, Vec::new()).iter().any(|t| t.0 == text)
            };
            assert!(!p.wants_survey() && !shows(&mut desk, &mut p, "Resources"));
            let press = |p: &mut TownPlay| {
                let mut i = egui::InputState::default();
                i.events.push(egui::Event::Key { key: egui::Key::M, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::default() });
                p.keys(&i);
            };
            press(&mut p);
            assert!(p.wants_survey() && p.take_view_opened() && !p.take_view_opened());
            p.set_survey(a_survey());
            assert!(!p.wants_survey() && shows(&mut desk, &mut p, "Resources") && shows(&mut desk, &mut p, "in none of your towns"));
            for name in ["Soil", "People", "Wants", "Waterways"] {
                press(&mut p);
                assert!(shows(&mut desk, &mut p, name), "{name} at {size:?}");
                assert!(!p.take_view_opened(), "it is far off already");
            }
            press(&mut p);
            p.colour_view(&desk.ctx);
            assert!(p.view_colour(DVec2::ZERO).is_none(), "after the last there is none");
        }
    }

    #[test]
    fn land_is_coloured_by_what_the_view_is_about() {
        let mut p = play_hopeful(5);
        let desk = Desk::new(1_600.0, 900.0);
        let (town, free, sea) = (100.0, 1_500.0, 2_500.0);
        p.villages[0].hearth = DVec2::new(town, 0.0);
        p.set_survey(a_survey());
        p.next_view();
        assert_eq!(seen_at(&mut p, &desk, town), seen_at(&mut p, &desk, free), "one resource each");
        assert_eq!(seen_at(&mut p, &desk, sea), egui::Color32::TRANSPARENT);
        p.pick_out(Some(Resource::Stone));
        assert_ne!(seen_at(&mut p, &desk, town), seen_at(&mut p, &desk, free));

        p.next_view();
        assert_ne!(seen_at(&mut p, &desk, town), seen_at(&mut p, &desk, free), "one is richer");
        assert_eq!(seen_at(&mut p, &desk, sea), egui::Color32::TRANSPARENT);

        p.next_view();
        let few = seen_at(&mut p, &desk, town);
        assert_ne!(few, seen_at(&mut p, &desk, free));
        p.county.towns[0] = play_hopeful(100).county.towns.remove(0);
        assert_ne!(seen_at(&mut p, &desk, town), few, "it follows the town");

        p.next_view();
        p.next_view();
        assert_ne!(seen_at(&mut p, &desk, sea), egui::Color32::TRANSPARENT);
        assert_ne!(seen_at(&mut p, &desk, sea), seen_at(&mut p, &desk, free));
    }

    #[test]
    fn what_a_town_asks_for_is_among_the_wants() {
        let mut p = play_trading();
        let mut desk = Desk::new(1_600.0, 900.0);
        p.set_survey(a_survey());
        for _ in 0..4 {
            p.next_view();
        }
        let mut told = |p: &mut TownPlay| {
            desk.frame(p, Vec::new());
            desk.frame(p, Vec::new()).into_iter().map(|t| t.0).collect::<Vec<_>>()
        };
        assert!(!told(&mut p).iter().any(|t| t == "Stone"));
        assert!(p.county.ask(0, Good::Stone, 60));
        assert!(told(&mut p).iter().any(|t| t == "Stone"));
    }

    /// The third of three towns has said that it will leave, or has left and would come back.
    fn play_loyalty(returns: bool) -> TownPlay {
        let mut p = play_towns();
        put_up_halls(&mut p);
        p.scout = None;
        for t in &mut p.county.towns {
            t.apply(&Command::SetTax { class: Class::Peasant, rate: Permille::new(200) }).expect("allowed");
        }
        p.go_to(0);
        p.county.stir(3, -500);
        pass(&mut p, 5);
        if returns {
            pass(&mut p, 60);
            p.county.stir(3, 1000);
            pass(&mut p, 1);
        }
        p.open = false;
        p
    }

    #[test]
    fn a_town_warns_and_leaves_and_is_welcomed_back() {
        let mut p = play_loyalty(false);
        let name = p.villages[3].name.clone();
        assert!(p.log.iter().any(|l| l.text == format!("{name}: They mean to leave you in 48 days")), "{:?}", p.log);
        let mut desk = Desk::new(1_600.0, 900.0);
        let mut told = |p: &mut TownPlay| {
            desk.frame(p, Vec::new());
            desk.frame(p, Vec::new()).into_iter().map(|t| t.0 + "\n").collect::<String>()
        };
        assert!(told(&mut p).contains("They leave in "));
        assert!(p.needs().iter().any(|(k, n)| *k == 3 && n.text.contains("means to leave")));
        let mut desk = Desk::new(1_600.0, 900.0);
        let mut later = play_loyalty(false);
        desk.click(&mut later, "Not now", 0.0);
        assert!(!told(&mut later).contains("They leave in "));
        desk.click(&mut p, "See to it", 0.0);
        assert_eq!(p.here, 3);
        let page = told(&mut p);
        for what in ["Of loyalty", "Means to leave", "Taxes are heavy", "What any town would think"] {
            assert!(page.contains(what), "{what} in {page}");
        }

        let mut p = play_loyalty(true);
        assert_eq!((p.villages[3].name.clone(), p.our_numbers().len()), (format!("{name}{NEIGHBOUR}"), 2));
        assert!(told(&mut p).contains("They would come back"));
        assert!(p.needs().iter().any(|(k, n)| *k == 3 && n.text.contains("would come back")));
        desk.click(&mut p, "Welcome them", 0.0);
        assert_eq!((p.villages[3].name.clone(), p.our_numbers().len()), (name, 3));
    }

    #[test]
    fn a_second_town_makes_a_confederation() {
        let mut p = play_towns();
        assert!(p.log.iter().any(|l| l.text == "Your towns are a confederation now"));
        for k in p.our_numbers().into_iter().skip(1) {
            assert!(p.county.let_go(k));
        }
        pass(&mut p, 1);
        assert!(p.log.iter().any(|l| l.text == "You are left with one town"));
    }

    /// Five towns, each with a hall, and mayors who speak for them in a council.
    pub(super) fn play_five() -> TownPlay {
        play_many(5)
    }

    /// As many towns of the player's, and the village that is not.
    fn play_many(towns: usize) -> TownPlay {
        let mut p = play_towns();
        for n in p.villages.len()..=towns {
            p.county.towns.push(Town::with(n as u64, plots_of(&villages().0, |_| 1.0), 12, Stock::new(900, 900, 0)));
            let new = PlayedVillage { settlement: 7 + n, ..villages().0 };
            p.villages.push(Village::new(n, new, None));
        }
        let tick = p.today();
        for t in &mut p.county.towns {
            t.tick = tick;
        }
        put_up_halls(&mut p);
        p.scout = None;
        for k in p.our_numbers().into_iter().skip(1) {
            p.county.give(k, 0).expect("a mayor");
        }
        p.go_to(0);
        p.open = false;
        p
    }

    /// The same, on the day that they hear of the crown.
    fn play_offered() -> TownPlay {
        let mut p = play_five();
        p.paused = false;
        p.court.crown_told = false;
        p.advance(REAL_DAY_S);
        p
    }

    fn told(desk: &mut Desk, p: &mut TownPlay) -> String {
        desk.frame(p, Vec::new());
        desk.frame(p, Vec::new()).into_iter().map(|t| t.0 + "\n").collect()
    }

    /// The window of a phone and of a computer.
    const WINDOWS: [(f32, f32); 2] = [(390.0, 844.0), (1_600.0, 900.0)];

    #[test]
    fn a_new_rank_fills_the_window_and_the_game_waits() {
        for (width, height) in WINDOWS {
            let mut p = play_towns();
            // As it is by default: on a phone the ledger lies over most cards.
            (p.open, p.paused, p.rank) = (true, false, Rank::Town);
            p.advance(REAL_DAY_S);
            let day = p.today();
            p.advance(REAL_DAY_S);
            assert_eq!(p.today(), day, "no day passes behind it");
            let mut desk = Desk::new(width, height);
            let screen = told(&mut desk, &mut p);
            for what in ["You lead a confederation", "Kingdom", "Dues", "Food in store", "A kingdom takes"] {
                assert!(screen.contains(what), "{what} in {screen}");
            }
            assert!(!screen.contains("Small matters"), "there is no council");
            desk.click(&mut p, "Heavy", 0.0);
            desk.click(&mut p, "Shared", 0.0);
            let agreed = p.county.charter();
            assert_eq!((agreed.dues, agreed.stores), (sim::town::charter::Dues::Heavy, sim::town::charter::Stores::Shared));
            desk.click(&mut p, "Carry on", 0.0);
            assert!(!told(&mut desk, &mut p).contains("You lead a confederation"));
            p.advance(REAL_DAY_S);
            assert!(p.today() > day && !p.has_moment(), "it is shown once");
        }
    }

    #[test]
    fn a_crown_is_offered_over_an_open_ledger() {
        for (width, height) in WINDOWS {
            let mut p = play_five();
            (p.open, p.paused, p.court.crown_told) = (true, false, false);
            p.advance(REAL_DAY_S);
            let mut desk = Desk::new(width, height);
            assert!(told(&mut desk, &mut p).contains("Will you wear a crown?"));
            desk.click(&mut p, "Raise the crown", 0.0);
            let screen = told(&mut desk, &mut p);
            for what in ["The kingdom of ", "Small matters", "The border"] {
                assert!(screen.contains(what), "{what} in {screen}");
            }
            desk.click(&mut p, "They decide", 0.0);
            assert!(p.county.charter().council_settles);
        }
    }

    #[test]
    fn settings_say_what_the_next_rank_takes_and_which_version_it_is() {
        for (width, height) in WINDOWS {
            let mut p = play_five();
            for t in p.county.towns.iter_mut() {
                t.halls = Default::default();
            }
            p.settings = true;
            let mut desk = Desk::new(width, height);
            let card = told(&mut desk, &mut p);
            for what in ["needs a finished guild", "Version ", "Choices for your confederation"] {
                assert!(card.contains(what), "{what} in {card}");
            }
            desk.click(&mut p, "Choices for your confederation", 0.0);
            assert!(p.has_moment() && !p.settings);
        }
        let mut one = play_busy();
        one.settings = true;
        assert!(told(&mut Desk::new(390.0, 844.0), &mut one).contains("With a second town"));
    }

    #[test]
    fn five_towns_can_raise_a_crown_and_fewer_hear_nothing_of_it() {
        let mut desk = Desk::new(1_600.0, 900.0);
        let mut few = play_loyalty(false);
        few.look_at(over(500.0, 250.0, 2_000.0));
        few.open_page(Page::Hall);
        let page = told(&mut desk, &mut few);
        assert!(page.contains("What you decree") && page.contains("A kingdom takes") && !page.contains("crown") && !page.contains("council"), "{page}");

        let mut desk = Desk::new(1_600.0, 900.0);
        let mut p = play_offered();
        assert!(told(&mut desk, &mut p).contains("Raise the crown"));
        let mut later = play_offered();
        desk.click(&mut later, "Not now", 0.0);
        assert!(!told(&mut desk, &mut later).contains("Raise the crown"));
        later.advance(REAL_DAY_S);
        assert!(!later.has_moment(), "it is offered once");

        desk.click(&mut p, "Raise the crown", 0.0);
        assert_eq!(p.county.rank(), Rank::Kingdom);
        assert_eq!(p.realm_name(), p.villages[0].name);
        assert!(p.log.iter().any(|l| l.text.starts_with("Your confederation is a kingdom now")));
        desk.click(&mut p, "Tolled", 0.0);
        assert_eq!(p.county.border(), sim::town::crown::Border::Toll);
    }

    /// The same five as a kingdom, with something before its council.
    fn play_kingdom() -> TownPlay {
        let mut p = play_five();
        p.county.raise_crown("Westmark", 1, 0).expect("towns enough");
        for _ in 0..60 {
            if !p.county.matters().is_empty() {
                break;
            }
            pass(&mut p, 1);
        }
        assert!(!p.county.matters().is_empty());
        p
    }

    /// The same, with each town founded from the first.
    pub(super) fn play_kingdom_with_roads() -> TownPlay {
        let mut p = play_kingdom();
        for v in p.villages.iter_mut().skip(1) {
            v.from.get_or_insert((0, vec![DVec2::ZERO, DVec2::X * 500.0]));
        }
        p
    }

    /// A kingdom on the day that it hears of regions.
    fn play_ten() -> TownPlay {
        let mut p = play_many(10);
        for k in p.our_numbers().into_iter().skip(1) {
            let t = &mut p.county.towns[k];
            t.step(&sim::town::hall::Duty::ALL.map(|duty| Command::HandOver { duty, on: true }));
            for _ in 0..=sim::town::hall::ROOM_DAYS {
                for (_, v) in t.village.iter_mut() {
                    v.stock = Stock::new(900, 900, 0);
                }
                t.step(&[]);
            }
        }
        let tick = p.county.towns[1].tick;
        for t in &mut p.county.towns {
            t.tick = tick;
        }
        p.county.raise_crown("Westmark", 1, 0).expect("towns enough");
        p.paused = false;
        p.advance(REAL_DAY_S);
        // The kingdom has its own screen first.
        p.end_moment();
        p.advance(REAL_DAY_S);
        p
    }

    #[test]
    fn regions_are_drawn_up_and_ruled_from_their_screen() {
        for (width, height) in WINDOWS {
            let mut p = play_ten();
            let mut desk = Desk::new(width, height);
            let screen = told(&mut desk, &mut p);
            assert!(screen.contains("Your kingdom has regions"), "{screen}");
            desk.click(&mut p, "Draw them up for me", 0.0);
            assert!(!p.county.regions().is_empty());
            p.show_moment(realm::Moment::Regions);
            let screen = told(&mut desk, &mut p);
            for what in ["The regions", "The lands of ", "How it is ruled", "a day"] {
                assert!(screen.contains(what), "{what} in {screen}");
            }
            desk.click(&mut p, "Forge", 0.0);
            assert_eq!(p.county.regions().iter().filter(|r| r.calling() == Some(sim::town::region::Calling::Forge)).count(), 1);
            assert!(told(&mut desk, &mut p).contains("The forge of your realm"));
            desk.click(&mut p, "Home rule", 0.0);
            assert_eq!(p.county.regions().iter().filter(|r| r.rule == sim::town::region::Rule::Home).count(), 1);
        }
    }

    #[test]
    fn a_region_that_rises_fills_the_window_and_its_towns_are_gone() {
        for (width, height) in WINDOWS {
            let mut p = play_ten();
            p.end_moment();
            p.county.draw_regions().expect("mayors enough");
            let seat = p.county.regions()[0].seat;
            p.county.name_region(seat, "Northfold");
            let ours = p.our_numbers().len();
            for _ in 0..200 {
                for k in p.county.region_towns(seat) {
                    p.county.stir(k, -1_000);
                }
                p.county.stir_region(seat, 20);
                if p.court.risen.is_some() {
                    break;
                }
                if p.county.region(seat).is_some_and(|r| r.is_stirring()) {
                    assert!(p.needs().iter().any(|(_, n)| n.text.contains("Northfold is restless")));
                }
                pass(&mut p, 1);
            }
            assert!(p.our_numbers().len() < ours);
            p.show_moment(realm::Moment::Rose);
            let screen = told(&mut Desk::new(width, height), &mut p);
            assert!(screen.contains("Northfold breaks away") && screen.contains("You have lost"), "{screen}");
        }
    }

    /// A kingdom with regions, where a governor's wish is the first thing before the council. Also
    /// returns their town.
    fn play_court() -> (TownPlay, usize) {
        use sim::town::council::{Answer, Matter};
        let mut p = play_ten();
        p.end_moment();
        p.county.draw_regions().expect("mayors enough");
        for _ in 0..200 {
            fill_stores(&mut p);
            pass(&mut p, 1);
            p.end_moment();
            match p.county.matters().first().map(|b| b.matter) {
                Some(Matter::Wish { seat, .. }) => return (p, seat),
                Some(m) => p.county.answer(m, Answer::No).expect("can be refused"),
                None => {}
            }
        }
        panic!("nobody wanted anything")
    }

    #[test]
    fn a_law_is_made_and_holds() {
        use sim::town::laws::Law;
        for (width, height) in WINDOWS {
            let mut p = play_kingdom_with_roads();
            p.show_moment(realm::Moment::Laws);
            let mut desk = Desk::new(width, height);
            let screen = told(&mut desk, &mut p);
            assert!(screen.contains("Free movement") && screen.contains("There is room for 2, and you have 0"), "{screen}");
            desk.click(&mut p, "Make it law", 0.0);
            let made: Vec<Law> = p.county.laws().iter().map(|m| m.law).collect();
            assert_eq!(made, [Law::FreeMovement]);
            let screen = told(&mut desk, &mut p);
            assert!(screen.contains("Take it back") && screen.contains("It holds for 240 days more"), "{screen}");
        }
    }

    #[test]
    fn a_governor_asks_and_is_refused() {
        use sim::town::council::Answer;
        for (width, height) in WINDOWS {
            let (mut p, seat) = play_court();
            let name = p.keepers_name(seat);
            let mut desk = Desk::new(width, height);
            let screen = told(&mut desk, &mut p);
            assert!(screen.contains(&format!("{name} wants")) && screen.contains("a grudge"), "{screen}");
            let m = p.county.matters()[0].matter;
            p.county.answer(m, Answer::No).expect("can be refused");
            assert_eq!(p.county.courtier(seat).map(|c| c.grudge), Some(1));
            p.court.region = Some(seat);
            p.show_moment(realm::Moment::Regions);
            let screen = told(&mut desk, &mut p);
            assert!(screen.contains("Slighted") && screen.contains("They are "), "{screen}");
        }
    }

    /// Gives every town of the player's enough for any great work.
    fn fill_stores(p: &mut TownPlay) {
        for k in p.our_numbers() {
            for (_, v) in p.county.towns[k].village.iter_mut() {
                v.stock = v.stock.with(Good::Grain, 2_000).with(Good::Wood, 2_000).with(Good::Stone, 1_000);
                v.treasury = 5_000 * COIN;
            }
        }
    }

    #[test]
    fn a_great_work_is_begun_carried_and_finished() {
        use sim::town::works::{Share, Work};
        for (width, height) in WINDOWS {
            let mut p = play_kingdom_with_roads();
            p.end_moment();
            fill_stores(&mut p);
            assert!(p.needs().iter().any(|(_, n)| n.text.starts_with("No great work")));
            p.show_moment(realm::Moment::Works);
            let mut desk = Desk::new(width, height);
            desk.click(&mut p, "Granary", 0.0);
            let screen = told(&mut desk, &mut p);
            for what in ["What to build", "400 wood", "coins now, and", "Who carries it", "your capital"] {
                assert!(screen.contains(what), "{what} in {screen}");
            }
            let begin = screen.lines().find(|l| l.starts_with("Begin the royal granary")).expect("a button").to_string();
            desk.click(&mut p, &begin, 0.0);
            let project = p.county.site().expect("begun").project;
            assert_eq!(project.work, Work::Granary);
            desk.click(&mut p, "Heavy", 0.0);
            assert!(p.our_numbers().into_iter().all(|k| p.county.share(k) == Share::Heavy), "the first row is for all");
            p.end_moment();
            for _ in 0..200 {
                fill_stores(&mut p);
                p.advance(REAL_DAY_S);
                if p.court.moment == Some(realm::Moment::Built(project)) {
                    break;
                }
                p.end_moment();
            }
            assert_eq!(p.court.moment, Some(realm::Moment::Built(project)));
            assert!(told(&mut desk, &mut p).contains("It is finished"));
            assert!(!p.log.iter().any(|l| l.text.contains("stone came from")), "loads for it are no news");
            p.show_moment(realm::Moment::Works);
            assert!(told(&mut desk, &mut p).contains("What stands"));
        }
    }

    #[test]
    fn great_works_are_seen_as_they_are_built() {
        let mut p = play_kingdom_with_roads();
        p.end_moment();
        assert!(!p.is_by_turns());
        let town = p.our_numbers().into_iter().find(|k| *k != p.county.seat()).expect("another town");
        let v = p.villages[town].settlement;
        p.changes();
        assert_eq!(p.great_roads(), []);
        let t = &mut p.county.towns[town];
        let (kind, free) = (BuildingKind::Church, |q: &sim::town::Plot| q.ground == Ground::Village && t.building_on(q.id).is_none());
        let (plot, id) = t.plots.iter().find(|(_, q)| free(q)).map(|(e, q)| (e, q.id)).expect("room");
        let church = t.spawn();
        t.buildings.insert(church, Building { kind, plot, work: kind.labour() });
        for work in [Work::Granary, Work::Cathedral, Work::GreatRoad] {
            fill_stores(&mut p);
            p.county.begin_work(Project { work, town }).expect("all it takes");
            let parcel = if work == Work::Granary { 0 } else { id.0 as usize };
            let (mut levels, mut laid) = (Vec::new(), Vec::new());
            for _ in 0..600 {
                fill_stores(&mut p);
                // Frame by frame, as in slow real time.
                (0..8).for_each(|_| p.advance(REAL_DAY_S / 8.0));
                p.end_moment();
                levels.extend(p.changes().into_iter().filter(|c| (c.0, c.1) == (v, parcel)).map(|c| f64::from(c.2.level)));
                laid.extend(p.great_roads().first().map(|r| r.1));
                if p.county.site().is_none() {
                    break;
                }
            }
            let (seen, last): (Vec<f64>, f64) = match work {
                Work::Granary => (levels, f64::from(GRANARY_LEVEL)),
                Work::Cathedral => (levels, f64::from(CATHEDRAL_LEVEL)),
                Work::GreatRoad => (laid, 1.0),
            };
            assert!(seen.len() > 3 && seen.is_sorted() && seen.last() == Some(&last), "{work:?}: {seen:?}");
        }
    }

    #[test]
    fn a_work_that_waits_says_for_what_and_can_be_given_up() {
        let mut p = play_kingdom_with_roads();
        fill_stores(&mut p);
        let project = sim::town::works::Project { work: sim::town::works::Work::Granary, town: p.our_numbers()[1] };
        p.county.begin_work(project).expect("all it takes");
        for _ in 0..60 {
            for k in p.our_numbers() {
                for (_, v) in p.county.towns[k].village.iter_mut() {
                    v.stock = v.stock.with(Good::Stone, 0);
                }
            }
            pass(&mut p, 1);
        }
        assert!(p.needs().iter().any(|(_, n)| n.text.ends_with("waits for stone")));
        p.show_moment(realm::Moment::Works);
        let mut desk = Desk::new(390.0, 844.0);
        assert!(told(&mut desk, &mut p).contains("It waits for stone"));
        desk.click(&mut p, "Give it up", 0.0);
        assert!(p.county.site().is_some(), "it asks first");
        desk.click(&mut p, "Give it up, and lose the coins", 0.0);
        assert!(p.county.site().is_none());
    }

    #[test]
    fn a_royal_hall_goes_up_and_then_a_palace() {
        let mut p = play_ten();
        p.end_moment();
        let seat = p.county.seat();
        let mut levels = Vec::new();
        for want in [ROYAL_LEVEL, PALACE_LEVEL] {
            for (_, v) in p.county.towns[seat].village.iter_mut() {
                v.stock = v.stock.with(Good::Wood, 500).with(Good::Stone, 500);
                v.treasury = 5_000 * COIN;
            }
            let grade = p.county.raise_hall().expect("a kingdom with regions");
            for _ in 0..=grade.days() {
                levels.push(hall_level(p.county.towns[seat].hall().expect("one")));
                p.county.step();
            }
            assert_eq!(hall_level(p.county.towns[seat].hall().expect("one")), u32::from(want));
        }
        assert!(levels.is_sorted(), "{levels:?}");
    }

    #[test]
    fn the_council_waits_for_an_answer() {
        let mut desk = Desk::new(1_600.0, 900.0);
        let mut p = play_kingdom();
        let waits = p.county.matters().len();
        assert!(p.needs().iter().any(|(_, n)| n.text.contains("The council waits for you")));
        let card = told(&mut desk, &mut p);
        assert!(card.contains("before the council"), "{card}");
        let refuses = ["Refuse", "The crown mends it"].into_iter().find(|t| card.contains(t)).expect("an answer");
        desk.click(&mut p, refuses, 0.0);
        assert_eq!(p.county.matters().len(), waits - 1);
        assert!(p.log.iter().any(|l| l.text.contains("You chose")));
    }

    /// Pictures of the interface, for judging it without a GPU:
    /// `cargo test --profile fast draws_the_interface -- --ignored`, then see `target/ledger`.
    /// `LEDGER_BACK` names a png to lay behind it.
    #[test]
    #[ignore = "makes pictures"]
    fn draws_the_interface() {
        let dir = std::path::Path::new("target/ledger");
        std::fs::create_dir_all(dir).expect("a place for them");
        const PC: [usize; 2] = [1600, 900];
        const PHONE: [usize; 2] = [390, 844];
        const MOST_VIEWS: usize = 6;
        let shoot = |p: &mut TownPlay, name: &str, look: Look, size: [usize; 2]| {
            let mut look = look;
            crate::style::shot::shoot(&dir.join(format!("{name}.png")), size, look, |ctx, style| {
                p.show(ctx, style, &mut look);
            });
        };
        let usual = Look::default();
        std::thread::scope(|s| {
            for dress in Dress::ALL {
                s.spawn(move || {
                    let mut p = play_busy();
                    p.open_page(Page::Work);
                    p.open_page(Page::Stores);
                    shoot(&mut p, &format!("dress-{dress:?}"), Look { dress: Some(dress), ..usual }, PC);
                });
            }
            for page in Page::TABS {
                s.spawn(move || {
                    let mut p = if page == Page::Hall { play_with_hall() } else { play_busy() };
                    p.open_page(page);
                    p.settings = page == Page::Chronicle;
                    shoot(&mut p, &format!("pc-{page:?}"), usual, PC);
                    if page != Page::Stores {
                        p.settings = false;
                        shoot(&mut p, &format!("phone-{page:?}"), usual, PHONE);
                    }
                });
            }
            s.spawn(move || {
                let mut p = play_busy();
                p.page = Page::Building;
                p.tool = Some(Tool::Build(BuildingKind::Townhouse));
                shoot(&mut p, "pc-why-not", usual, PC);
                shoot(&mut p, "phone-why-not", usual, PHONE);
                shoot(&mut p, "phone-sideways", usual, [844, 390]);
                p.put_tool_away();
                for (name, x, y) in [("farm", 140.0, 100.0), ("house", 20.0, 0.0)] {
                    p.point_at(Some(DVec2::new(x, y)));
                    p.click();
                    shoot(&mut p, &format!("pc-card-{name}"), usual, PC);
                }
                p.put_tool_away();
                p.go_to(1);
                shoot(&mut p, "pc-neighbour", usual, PC);
            });
            s.spawn(move || {
                let mut p = refugees::tests::play_asked_in();
                shoot(&mut p, "pc-refugees", usual, PC);
                p.open = false;
                shoot(&mut p, "phone-refugees", usual, PHONE);
                p.open_page(Page::People);
                shoot(&mut p, "pc-refugees-rule", usual, PC);
            });
            s.spawn(move || {
                let mut p = shares::tests::play_baking();
                p.open_page(Page::Stores);
                p.shares.turn_to(Good::Grain);
                shoot(&mut p, "pc-shares", usual, PC);
                shares::tests::drag_bakery(&mut p, 40);
                shoot(&mut p, "pc-shares-dragged", usual, PC);
                p.open_page(Page::Work);
                shoot(&mut p, "phone-shares", usual, PHONE);
            });
            s.spawn(move || {
                let mut p = play_on(3 * SEASON_DAYS - 13, 60);
                p.set_tempo(Tempo::STANDARD);
                p.go_on(0);
                (0..200).for_each(|_| p.advance(0.5));
                shoot(&mut p, "pc-winter-report", usual, PC);
                shoot(&mut p, "phone-winter-report", usual, PHONE);
                p.turn_report();
                shoot(&mut p, "pc-winter", usual, PC);
            });
            s.spawn(move || {
                let mut p = play_asked();
                for (_, b) in p.county.towns[0].buildings.iter_mut() {
                    b.work = b.kind.labour();
                }
                p.county.ask(0, Good::Meat, 60);
                p.open_page(Page::Merchants);
                shoot(&mut p, "pc-asking", usual, PC);
                shoot(&mut p, "phone-asking", usual, PHONE);
                p.go_to(1);
                shoot(&mut p, "pc-neighbour-asks", usual, PC);
                let mut p = play_with_hall();
                let name = p.town().hall().expect("a hall").candidates()[0].name;
                p.order(Command::Appoint { name });
                p.order(Command::Guide { aim: Some(sim::town::hall::Aim::Money) });
                p.open_page(Page::Hall);
                shoot(&mut p, "pc-hall-kept", usual, PC);
                let mut p = play_busy();
                p.point_at(Some(DVec2::new(20.0, 0.0)));
                p.click();
                shoot(&mut p, "pc-yard", usual, PC);
                for (_, b) in p.county.towns[0].buildings.iter_mut().filter(|(_, b)| b.beds() > 0) {
                    *b = Building { kind: BuildingKind::Townhouse, work: BuildingKind::Townhouse.labour(), ..*b };
                }
                for (_, v) in p.county.towns[0].village.iter_mut() {
                    v.stock = v.stock.with(Good::Stone, 40);
                }
                p.order(Command::SetYard { plot: PlotId(1), kind: Some(YardKind::Brewhouse) });
                for (_, y) in p.county.towns[0].yards.iter_mut() {
                    y.days = YARD_DAYS;
                }
                shoot(&mut p, "pc-workshop", usual, PC);
                shoot(&mut p, "small-workshop", usual, [1024, 640]);
            });
            s.spawn(move || {
                let (mut p, _) = play_by_turns();
                for (kind, plot) in [(BuildingKind::House, 3), (BuildingKind::WoodcuttersHut, 4)] {
                    p.order(Command::Build { plot: PlotId(plot), kind });
                }
                for size in [("pc", PC), ("phone", PHONE), ("small", [1280, 720])] {
                    p.open = size.0 != "phone";
                    shoot(&mut p, &format!("{}-turn-first", size.0), usual, size.1);
                }
                p.next();
                p.next();
                wait(&mut p, 2);
                for size in [("pc", PC), ("phone", PHONE), ("small", [1280, 720])] {
                    p.open = size.0 != "phone";
                    shoot(&mut p, &format!("{}-turn-report", size.0), usual, size.1);
                }
                p.next();
                wait(&mut p, 9);
                shoot(&mut p, "pc-turn-running", usual, PC);
            });
            for (name, size, look) in [("small", [1024, 640], 100), ("large", [2560, 1440], 100), ("half", PC, 50), ("half-again", PC, 150)] {
                s.spawn(move || {
                    let mut p = play_busy();
                    p.open_page(Page::Work);
                    shoot(&mut p, &format!("pc-{name}"), Look { size: Some(look), ..Look::default() }, size);
                });
            }
            s.spawn(move || {
                let mut p = play_two();
                for k in 0..10 {
                    p.county.towns.push(Town::with(1, plots_of(&villages().0, |_| 1.0), 4, Stock::new(if k % 3 == 0 { 0 } else { 900 }, 900, 0)));
                    let mut v = Village::new(0, villages().0, None);
                    v.name = ["Stonebridge", "Oakham", "Elmstead"][k % 3].into();
                    (v.dress, v.hearth) = (Dress::ALL[1 + k % 8], DVec2::new(5_000.0 + 1_500.0 * k as f64, 4_000.0));
                    p.villages.push(v);
                }
                p.open_page(Page::Merchants);
                shoot(&mut p, "pc-many-towns", usual, PC);
                p.look_at(over(500.0, 250.0, 2_000.0));
                p.county.step();
                p.county.step();
                p.open_page(Page::Realm);
                shoot(&mut p, "pc-realm", usual, PC);
                for page in Page::ALL {
                    let mut p = play_towns();
                    p.open_page(page);
                    p.page = page;
                    shoot(&mut p, &format!("phone-towns-{page:?}"), usual, PHONE);
                    p.look_at(over(500.0, 250.0, 2_000.0));
                    p.open_page(page);
                    shoot(&mut p, &format!("pc-towns-{page:?}"), usual, PC);
                }
                for (name, returns) in [("leaves", false), ("returns", true)] {
                    let mut p = play_loyalty(returns);
                    shoot(&mut p, &format!("pc-{name}"), usual, PC);
                    shoot(&mut p, &format!("phone-{name}"), usual, PHONE);
                    p.go_to(3);
                    p.open_page(Page::People);
                    shoot(&mut p, &format!("phone-{name}-page"), usual, PHONE);
                    p.heard.away_with(3);
                    shoot(&mut p, &format!("pc-{name}-page"), usual, PC);
                }
                let mut p = play_offered();
                shoot(&mut p, "pc-crown", usual, PC);
                shoot(&mut p, "phone-crown", usual, PHONE);
                shoot(&mut p, "phone-crown-sideways", usual, [844, 390]);
                p.wear_crown();
                shoot(&mut p, "pc-new-kingdom", usual, PC);
                shoot(&mut p, "phone-new-kingdom", usual, PHONE);
                let mut p = play_towns();
                p.show_moment(realm::Moment::Became(Rank::Confederation));
                shoot(&mut p, "pc-new-confederation", usual, PC);
                shoot(&mut p, "phone-new-confederation", usual, PHONE);
                p.end_moment();
                p.settings = true;
                shoot(&mut p, "phone-settings", usual, PHONE);
                shoot(&mut p, "pc-settings", usual, PC);
                let mut p = play_ten();
                for (size, on) in [(PC, "pc"), (PHONE, "phone")] {
                    p.show_moment(realm::Moment::NewRegions);
                    shoot(&mut p, &format!("{on}-new-regions"), usual, size);
                }
                p.county.draw_regions().expect("mayors enough");
                let seat = p.county.regions()[0].seat;
                p.county.stir_region(seat, 550);
                p.county.call_region(seat, Some(sim::town::region::Calling::Breadbasket));
                p.court.lost = Some(sim::town::region::Calling::Breadbasket);
                p.court.leader = Some("Ada".into());
                p.court.risen = Some(("Northfold".into(), p.county.region_towns(seat)));
                for (size, on) in [(PC, "pc"), (PHONE, "phone")] {
                    for (m, name) in [(realm::Moment::Regions, "regions"), (realm::Moment::Choices, "choices"), (realm::Moment::Rose, "rising")] {
                        p.show_moment(m);
                        shoot(&mut p, &format!("{on}-{name}"), usual, size);
                    }
                }
                let (mut p, seat) = play_court();
                for (size, on) in [(PC, "pc"), (PHONE, "phone")] {
                    shoot(&mut p, &format!("{on}-wish"), usual, size);
                }
                p.county.answer(p.county.matters()[0].matter, sim::town::council::Answer::No).expect("can be refused");
                p.court.region = Some(seat);
                for (size, on) in [(PC, "pc"), (PHONE, "phone")] {
                    p.show_moment(realm::Moment::Regions);
                    shoot(&mut p, &format!("{on}-slighted"), usual, size);
                }
                p.end_moment();
                p.turn_to_all();
                (p.page, p.open) = (Page::Hall, true);
                shoot(&mut p, "phone-courtiers", usual, PHONE);
                let mut p = play_kingdom_with_roads();
                p.end_moment();
                fill_stores(&mut p);
                for (size, on) in [(PC, "pc"), (PHONE, "phone")] {
                    p.show_moment(realm::Moment::Works);
                    shoot(&mut p, &format!("{on}-works-choose"), usual, size);
                }
                let project = sim::town::works::Project { work: sim::town::works::Work::Granary, town: p.our_numbers()[1] };
                p.county.set_share(p.our_numbers()[2], sim::town::works::Share::Heavy);
                p.county.begin_work(project).expect("all it takes");
                for _ in 0..45 {
                    fill_stores(&mut p);
                    p.county.step();
                }
                for (size, on) in [(PC, "pc"), (PHONE, "phone")] {
                    for (m, name) in [(realm::Moment::Works, "works"), (realm::Moment::Built(project), "built")] {
                        p.show_moment(m);
                        shoot(&mut p, &format!("{on}-{name}"), usual, size);
                    }
                }
                p.end_moment();
                p.county.make_law(sim::town::laws::Law::GrainReserve).expect("room for it");
                for _ in 0..30 {
                    fill_stores(&mut p);
                    p.county.step();
                }
                for (size, on) in [(PC, "pc"), (PHONE, "phone")] {
                    p.show_moment(realm::Moment::Laws);
                    shoot(&mut p, &format!("{on}-laws"), usual, size);
                }
                let mut p = play_kingdom();
                shoot(&mut p, "pc-council", usual, PC);
                shoot(&mut p, "phone-council", usual, PHONE);
                p.turn_to_all();
                (p.page, p.open) = (Page::Hall, true);
                shoot(&mut p, "phone-kingdom", usual, PHONE);
                p.look_at(over(500.0, 250.0, 2_000.0));
                p.open_page(Page::Hall);
                shoot(&mut p, "pc-kingdom", usual, PC);
                for _ in 0..MOST_VIEWS {
                    p.next_view();
                }
                shoot(&mut p, "pc-borders", usual, PC);
                (p.open, p.desk.far) = (false, Vec::new());
                shoot(&mut p, "phone-borders", usual, PHONE);
                let mut governed = play_towns();
                put_up_halls(&mut governed);
                for k in governed.our_numbers().into_iter().skip(1) {
                    governed.county.give(k, 0).expect("given");
                }
                for d in [sim::town::decrees::Decree::Food, sim::town::decrees::Decree::Houses(10)] {
                    governed.county.decree(d).expect("made");
                }
                governed.page = Page::Hall;
                governed.open_page(Page::Hall);
                shoot(&mut governed, "phone-governor", usual, PHONE);
                governed.look_at(over(500.0, 250.0, 2_000.0));
                governed.open_page(Page::Hall);
                shoot(&mut governed, "pc-governor", usual, PC);
                p.look_at(over(30_000.0, 0.0, 300.0));
                p.set_land(Some(Land { parcel: 7, has: Resources::default().and(Resource::Stone).and(Resource::Fish).on(Soil::Rich), climate: Climate::Boreal, town: None, beside: vec![0, 1] }));
                shoot(&mut p, "pc-land", usual, PC);
                p.set_survey(a_survey());
                for _ in 0..3 {
                    p.next_view();
                }
                shoot(&mut p, "pc-soil", usual, PC);
            });
        });
    }

    /// Clicks on the world, with no tool in hand, and reads the card that opens.
    fn read_card(p: &mut TownPlay, at: DVec2) -> String {
        p.point_at(Some(at));
        p.click();
        // The pointer goes away, as a finger does.
        p.point_at(None);
        p.open = false;
        let mut desk = Desk::new(1_600.0, 900.0);
        desk.frame(p, Vec::new());
        desk.frame(p, Vec::new()).into_iter().map(|t| t.0 + "\n").collect()
    }

    #[test]
    fn a_click_on_a_workplace_tells_how_it_is_doing() {
        let mut p = play_busy();
        let farm = DVec2::new(140.0, 100.0);
        let card = read_card(&mut p, farm);
        let t = p.town();
        let (made, stock) = (t.turns_out(Job::Farmer), t.stock().get(Good::Grain));
        for what in ["In Ashby\nFarm\n", &format!("Farmers\n{} of 4\n", t.workers(Job::Farmer)), &format!("Grain made\n{made} a day\n"), &format!("Grain in the village\n{stock}\n"), "Pay for each"] {
            assert!(card.contains(what), "{what} in {card}");
        }
        assert!(made > 0 && !card.contains("together"), "{card}");
        assert!(card.contains("Fair soil\nthe usual harvest\n"), "{card}");

        assert!(read_card(&mut p, DVec2::new(160.0, 100.0)).contains("Wood made"), "an orchard's second good");
        assert!(read_card(&mut p, DVec2::new(80.0, 0.0)).contains("How good the place is\n100%"));
        assert!(read_card(&mut p, DVec2::new(20.0, 0.0)).contains("Beds in the village\n8"), "a house has a card too");
        read_card(&mut p, DVec2::new(0.0, 5_000.0));
        assert_eq!(p.picked, None, "open ground closes it");

        // It goes with a click on its button, with Esc, and with the building.
        read_card(&mut p, farm);
        let mut desk = Desk::new(1_600.0, 900.0);
        desk.click(&mut p, "×", 0.0);
        assert_eq!(p.picked, None);
        read_card(&mut p, farm);
        p.put_tool_away();
        assert_eq!(p.picked, None);
        p.county.towns[0] = p.county.towns[0].clone().with_resources(Resources::default().on(Soil::Poor));
        p.put_tool_away();
        assert!(read_card(&mut p, farm).contains("Poor soil\n40% less grain\n"));
        p.order(Command::Demolish { plot: PlotId(7) });
        let left = desk.frame(&mut p, Vec::new());
        assert!(!left.iter().any(|t| t.0 == "In Ashby"), "{left:?}");
    }

    #[test]
    fn a_house_with_land_to_spare_has_a_yard_and_the_card_changes_it() {
        let mut p = play_hopeful(8);
        let (large, small) = (DVec2::new(20.0, 0.0), DVec2::new(40.0, 0.0));
        let card = read_card(&mut p, small);
        assert!(card.contains("60 m² to spare") && !card.contains("Choose"), "{card}");
        let card = read_card(&mut p, large);
        assert!(card.contains("Vegetables\n1.5 a day\n") && card.contains("Animals\n0.6 a day\n"), "{card}");
        assert!(!card.contains("Fruit trees"), "nothing for them here: {card}");
        let mut desk = Desk::new(1_600.0, 900.0);
        desk.click(&mut p, "Choose", 0.0);
        let yard = |p: &TownPlay| p.town().yard_on(PlotId(1)).and_then(|y| y.kind);
        assert_eq!(yard(&p), Some(YardKind::Garden));
        assert!(here(p.changes()).iter().any(|c| c.0 == 1 && c.1.yard == Some((Behind::Garden, 1))));
        p.order(Command::Demolish { plot: PlotId(1) });
        assert!(here(p.changes()).iter().any(|c| c.0 == 1 && c.1.level == 0 && c.1.yard.is_none()));
    }

    #[test]
    fn a_townhouse_can_have_a_workshop_and_its_card_tells_who_is_there() {
        let mut p = play_hopeful(8);
        let large = DVec2::new(20.0, 0.0);
        assert!(!read_card(&mut p, large).contains("Brewhouse"), "not behind a cottage");
        for (_, b) in p.county.towns[0].buildings.iter_mut() {
            b.kind = BuildingKind::Townhouse;
            b.work = b.kind.labour();
        }
        let card = read_card(&mut p, large);
        for what in ["Brewhouse\n20 a day\n", "Smithy\n5 a day\n", "Craft shop\n15 a day\n", "Workshops: 20 wood, 20 stone, one worker"] {
            assert!(card.contains(what), "{what} in {card}");
        }
        for (_, v) in p.county.towns[0].village.iter_mut() {
            v.stock = v.stock.with(Good::Stone, 100).with(Good::Wood, 100);
        }
        p.order(Command::SetYard { plot: PlotId(1), kind: Some(YardKind::Brewhouse) });
        assert!(here(p.changes()).iter().any(|c| c.0 == 1 && c.1.yard == Some((Behind::Brewhouse, 1))));
        assert!(read_card(&mut p, large).contains("The workshop is ready in 30 days"));
        for (_, y) in p.county.towns[0].yards.iter_mut() {
            y.days = YARD_DAYS;
        }
        let card = read_card(&mut p, large);
        assert!(card.contains("All brewers in the village") && card.contains("Brewers\n0 of 1\n"), "{card}");
    }

    #[test]
    fn a_card_tells_what_is_known_only_of_all_of_a_kind_and_what_is_amiss() {
        let mut p = play_hopeful(8);
        for x in [60.0, 80.0] {
            p.tool = Some(Tool::Build(BuildingKind::Church));
            p.point_at(Some(DVec2::new(x, 0.0)));
            p.click();
        }
        p.put_tool_away();
        let church = DVec2::new(60.0, 0.0);
        let card = read_card(&mut p, church);
        assert!(card.contains("Built so far\n0%\n") && card.contains("Work left for one\n90 days\n") && !card.contains("Priests"), "{card}");
        for (_, b) in p.county.towns[0].buildings.iter_mut() {
            b.work = b.kind.labour();
        }
        p.order(Command::SetPosts { job: Job::Priest, count: 1 });
        let card = read_card(&mut p, church);
        for what in ["All 2 of this kind together", "Priests\n1 of 4\n", "Can serve\n25 of 100\n", "You pay for 1 post and there is room for 4"] {
            assert!(card.contains(what), "{what} in {card}");
        }
    }

    /// A village some way on, with a neighbour.
    pub(super) fn play_busy() -> TownPlay {
        play_busy_with(74)
    }

    fn play_busy_with(wood: u32) -> TownPlay {
        let mut p = play_with_neighbour();
        let has = Resources::default().and(Resource::Hunt).and(Resource::Fruit).and(Resource::Stone);
        let stock = Stock::new(212, wood, 34).with(Good::Fruit, 58);
        p.county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 26, stock).with_resources(has);
        for (x, y, kind) in [(60.0, 0.0, BuildingKind::HuntsmansCabin), (80.0, 0.0, BuildingKind::WoodcuttersHut), (140.0, 100.0, BuildingKind::Farm), (160.0, 100.0, BuildingKind::Orchard)] {
            p.tool = Some(Tool::Build(kind));
            p.point_at(Some(DVec2::new(x, y)));
            p.click();
        }
        for (_, b) in p.county.towns[0].buildings.iter_mut() {
            b.work = b.kind.labour();
        }
        p.put_tool_away();
        for (job, count) in [(Job::Farmer, 4), (Job::TreeKeeper, 3), (Job::Woodcutter, 2), (Job::Hunter, 3), (Job::Builder, 2)] {
            p.order(Command::SetPosts { job, count });
        }
        p.paused = false;
        (0..20).for_each(|_| p.advance(REAL_DAY_S));
        p
    }

    #[test]
    fn people_stand_still_while_the_game_is_paused() {
        let mut p = play();
        p.advance(0.1);
        assert_eq!(p.people_s(), 0.0);
        p.paused = false;
        p.advance(0.1);
        let slow = p.people_s();
        p.speed = 2;
        p.advance(0.1);
        assert!(slow > 0.0 && p.people_s() > slow * 3.0);
    }

    #[test]
    fn where_plots_overlap_the_tool_picks_the_one_it_can_use() {
        let mut p = play();
        // The first field reaches in under plot 3.
        let place = p.plots()[2].site.middle;
        let plots = &mut p.villages[0].plots;
        plots[6].site.outline = plots[2].site.outline.clone();
        let mut over = |tool| {
            p.tool = tool;
            p.point_at(Some(place));
            p.hover.map(|k| p.plots()[k].site.parcel)
        };
        assert_eq!(over(Some(Tool::Build(BuildingKind::Farm))), Some(7));
        assert_eq!(over(Some(Tool::Build(BuildingKind::House))), Some(3));
        assert_eq!(over(None), Some(3));
    }

    #[test]
    fn each_village_has_its_own_orders_and_its_own_picture() {
        let mut p = play_two();
        let first = p.changes();
        assert_eq!(first.iter().filter(|c| c.0 == 4).count(), 2, "two houses there too");
        let bodies = p.new_folk();
        assert_eq!(bodies.iter().map(|f| (f.0, f.1.len())).collect::<Vec<_>>(), [(0, 8), (4, 8)]);
        assert!(bodies[0].1.iter().all(|a| bodies[1].1.iter().all(|b| a.id != b.id)), "nobody is in both");
        p.go_to(1);
        p.order(Command::SetPosts { job: Job::Builder, count: 3 });
        assert_eq!([0, 1].map(|k| p.county.towns[k].workers(Job::Builder)), [0, 3]);
        assert_eq!(p.new_folk().iter().map(|f| f.0).collect::<Vec<_>>(), [4]);
    }

    #[test]
    fn goods_go_along_the_road_either_way() {
        let p = play_two();
        assert_eq!(p.county.days(0, 1), Some(8), "1500 m at 200 a day");
        let way = p.line(&p.legs_now(0, 1)[0]);
        assert_eq!(along(&way, 0.0), DVec2::ZERO);
        assert_eq!(along(&way, 0.5), DVec2::new(750.0, 0.0));
        assert_eq!(along(&way, 1.0), DVec2::new(1_000.0, 500.0));
        assert_eq!(p.place(&p.legs_now(1, 0), 0.0), DVec2::new(1_000.0, 500.0));
    }

    #[test]
    fn a_merchant_comes_with_a_new_village_and_goes_about() {
        assert!(play().merchants().is_empty());
        let mut p = play_two();
        let m = p.merchants();
        assert_eq!((m.len(), m[0].share, m[0].laden), (1, 1.0, false));
        assert_eq!(m[0].towns.len(), 2);
        p.paused = false;
        let mut shares = Vec::new();
        for _ in 0..1_000 {
            p.advance(0.1);
            p.end_moment();
            shares.push(p.merchants()[0].share);
        }
        assert!(shares.iter().any(|s| *s > 0.0 && *s < 1.0), "it never left");
        // Never back along a way, but for the start of the next.
        assert!(shares.windows(2).all(|s| s[1] >= s[0] || s[0] == 1.0), "{shares:?}");
        assert_eq!(list(&Stock::new(3, 40, 0)), "40 wood, 3 grain");
    }

    #[test]
    fn water_to_fish_is_chosen_from_far_off() {
        let mut v = villages().0;
        v.sites[5].kind = SiteKind::Shore;
        v.grounds = vec![Fishing { parcel: 3, at: DVec2::new(0.0, 700.0), metres: 700.0 }, Fishing { parcel: 4, at: DVec2::new(-2_000.0, 0.0), metres: 2_100.0 }];
        let dock = v.sites[5].middle;
        let mut p = TownPlay::new(1, v, Resources::default(), |_| 1.0);
        p.set_tempo(Tempo::RealTime);
        p.order(Command::Build { plot: PlotId(6), kind: BuildingKind::Dock });
        assert_eq!(p.refusal, None);
        p.county.towns[0].buildings.iter_mut().for_each(|(_, b)| b.work = b.kind.labour());
        p.picked = Some(PlotId(6));
        p.choose_water();
        let (middle, half_m) = p.take_wide_view().expect("a view of them all");
        assert!(p.take_wide_view().is_none(), "once is enough");
        assert!(half_m > FAR_M && p.villages[0].grounds.iter().all(|g| (g.at - middle).abs().max_element() < half_m), "{middle} {half_m}");
        p.look_at(View { middle, half_m, corners: [middle; 4] });
        assert_eq!(p.tool, Some(Tool::Fish), "it is still in hand");
        p.point_at(Some(DVec2::new(-1_900.0, 0.0)));
        p.click();
        assert_eq!(p.town().fishes().map(|w| w.id), Some(WaterId(4)));
        assert_eq!((p.tool, p.take_view()), (None, Some(dock)), "and back at the dock");
    }

    #[test]
    fn a_place_for_a_new_village_is_looked_for_and_chosen() {
        let mut p = play();
        assert_eq!(p.wants_parcels(), None);
        p.tool = Some(Tool::Found);
        assert_eq!(p.wants_parcels(), None, "all eight would go");
        let with = |people| Town::with(1, plots_of(&villages().0, |_| 1.0), people, Stock::new(320, 240, 0));
        p.county.towns[0] = with(9);
        assert_eq!(p.wants_parcels(), Some(0));
        p.look_in(vec![(5, DVec2::ZERO), (6, DVec2::ONE)], vec![(DVec2::new(1_050.0, 0.0), Lies::Well), (DVec2::new(1_950.0, 0.0), Lies::Badly)]);
        assert_eq!(p.wants_parcels(), None, "once is enough");
        assert_eq!(p.next_parcel().map(|n| n.1.0), Some(6));
        let place = VillagePlace {
            hearth: DVec2::new(1_000.0, 0.0),
            parcel: Some(6),
            plan: Plan { green: Vec::new(), streets: Vec::new(), plots: Vec::new(), docks: Vec::new(), fields: Vec::new() },
            road_m: Some(900.0),
            passage: None,
            by_stream: false,
        };
        let mut spot = Spot { place, has: Resources::default().and(Resource::Fish), wooded: 0.9 };
        assert_eq!(spot.name(), "In the woods · fair soil", "with nowhere for a dock, the fish are out of reach");
        spot.place.plan.docks.push((Vec::new(), Vec::new()));
        assert_eq!(spot.name(), "In the woods · fair soil, fish");
        p.add_spot(spot);
        assert_eq!(p.next_parcel().map(|n| n.1.0), Some(6), "there may be more in it");
        p.parcel_done();
        assert_eq!(p.next_parcel().map(|n| n.1.0), Some(5));
        p.point_at(Some(DVec2::new(1_050.0, 0.0)));
        p.county.towns[0] = with(8);
        p.click();
        assert_eq!(p.chosen_place(), None);
        assert!(p.refusal.is_some(), "somebody has left meanwhile");
        p.county.towns[0] = with(9);
        p.click();
        assert_eq!(p.chosen_place(), Some(Chosen::Found(0)));
        assert_eq!(p.chosen_place(), None, "founded once");
        p.put_tool_away();
        assert!(p.search.places.is_empty() && p.next_parcel().is_none());
    }

    /// Any place next door may be tried, and is founded once all is known of it.
    #[test]
    fn a_village_can_be_tried_anywhere_next_door() {
        let mut p = play();
        p.county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 9, Stock::new(320, 240, 0));
        p.tool = Some(Tool::Found);
        let at = DVec2::new(1_950.0, 10.0);
        p.look_in(vec![(5, DVec2::ZERO)], vec![(DVec2::new(1_950.0, 0.0), Lies::Well)]);
        p.point_at(Some(DVec2::new(5_000.0, 0.0)));
        p.click();
        assert_eq!((p.wants_trial(), p.search.wanted), (None, false), "not next door");
        p.point_at(Some(at));
        assert_eq!(p.wants_trial(), None, "it has not come to rest");
        for _ in 0..RESTS {
            p.point_at(Some(at));
        }
        assert_eq!(p.wants_trial(), Some(at));
        let spot = |road_m| {
            let plan = Plan { green: Vec::new(), streets: Vec::new(), plots: Vec::new(), docks: Vec::new(), fields: Vec::new() };
            let place = VillagePlace { hearth: at, parcel: Some(5), plan, road_m, passage: None, by_stream: false };
            Some(Spot { place, has: Resources::default(), wooded: 0.0 })
        };
        p.tried(at, spot(None), Some(NoRoom::Cramped(3, 9)));
        assert_eq!((p.wants_trial(), p.wants_road()), (None, None));
        p.click();
        assert!(p.chosen_place().is_none() && p.refusal.is_some());
        // Clicked before the road is known: founded when it is.
        p.tried(at, spot(None), None);
        assert_eq!(p.wants_road(), Some(0));
        p.click();
        assert_eq!((p.chosen_place(), &p.refusal), (None, &None));
        p.road_tried(Some(1_200.0));
        assert_eq!((p.wants_road(), p.chosen_place(), p.chosen_place()), (None, Some(Chosen::Tried), None));
        p.tried(at, spot(None), None);
        p.click();
        p.road_tried(None);
        assert!(p.chosen_place().is_none() && p.refusal.is_some(), "no road, no village");
    }

    /// One village, and a neighbour 1500 m from it.
    fn play_with_neighbour() -> TownPlay {
        let mut p = play();
        let road = vec![DVec2::ZERO, DVec2::new(1_000.0, 0.0), DVec2::new(1_000.0, 500.0)];
        p.add_neighbour(1, villages().1, road, Resources::default(), |_| 1.0);
        p
    }

    #[test]
    fn a_neighbour_can_only_be_looked_at() {
        let mut p = play_with_neighbour();
        assert_eq!((p.here, p.villages.len(), p.merchants().len()), (0, 2, 1));
        assert_eq!(p.merchants()[0].market, Some(DVec2::ZERO), "its merchant is here from the start");
        assert!(read_ledger(&mut p).contains("In the treasury"));
        let pay = [0, 1].map(|k| p.county.towns[k].salary(Job::Builder));
        p.order(Command::SetSalary { job: Job::Builder, pay: 400 });
        assert_eq!([0, 1].map(|k| p.county.towns[k].salary(Job::Builder)), [400, pay[1]]);
        p.go_to(1);
        let posts = p.town().posts(Job::Farmer);
        p.order(Command::SetPosts { job: Job::Farmer, count: posts + 1 });
        assert_eq!(p.town().posts(Job::Farmer), posts);
        let text = read_ledger(&mut p);
        assert!(text.starts_with("Millbrook\n") && text.contains("Millbrook (NPC)") && text.contains("Your neighbour") && text.contains("Happiness") && text.contains("Grain"), "{text}");
        for ours in ["In the treasury", "Of work", "Found a new village", "Send to"] {
            assert!(!text.contains(ours), "{ours}");
        }
        p.order(Command::SetSubsidy { job: Job::Priest, on: true });
        assert_eq!([0, 1].map(|k| p.county.towns[k].is_subsidised(Job::Priest)), [true, false]);
        // Nor is there word of it when only the neighbour is left.
        for (_, g) in p.county.towns[0].groups.iter_mut() {
            g.amount = 0;
        }
        assert!(read_ledger(&mut p).contains("Everybody has left. Start a new game"));
    }

    #[test]
    fn with_nowhere_to_go_a_village_is_founded_beyond_the_neighbour() {
        let mut p = play_with_neighbour();
        let v = Town::with(1, plots_of(&villages().0, |_| 1.0), 9, Stock::new(320, 240, 0));
        p.county.towns[0] = v;
        p.tool = Some(Tool::Found);
        assert_eq!(p.wants_parcels(), Some(0));
        p.look_in(vec![(5, DVec2::ZERO)], Vec::new());
        p.parcel_done();
        assert_eq!(p.wants_parcels(), Some(4), "the settlement of the neighbour");
        p.look_in(vec![(6, DVec2::ZERO)], Vec::new());
        assert_eq!(p.next_parcel().map(|n| (n.0, n.1.0)), Some((4, 6)));
        p.parcel_done();
        assert_eq!(p.wants_parcels(), None, "no further than that");
        let road = vec![DVec2::new(1_000.0, 500.0), DVec2::new(1_000.0, 900.0)];
        p.founded(1, PlayedVillage { settlement: 7, ..villages().1 }, road, Resources::default(), Climate::default(), |_| 1.0);
        assert_eq!((p.here, p.villages.len(), p.refusal.as_deref()), (2, 3, None));
        assert_eq!(p.county.way(0, 2), Some((vec![0, 1, 2], 1_900)));
        assert_eq!(p.legs_now(0, 2).iter().map(|l| p.line(l).len()).sum::<usize>(), 5);
        assert_eq!(p.town().population(), FIRST_PEOPLE);
    }
}
