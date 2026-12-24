//! The village demo (ADR 0032): `sim::town` played on the first settlement of the world, and on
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
use sim::town::market::{Books, COIN, FAIR_DAYS, MOST_PAY, POCKET, expects};
use sim::town::merchants::{CARRIES, MERCHANTS_PURSE, Merchant};
use sim::town::{
    ALEHOUSE_SEATS, BEDS, BEER_PER_GRAIN, Building, BuildingKind, CIDER_PER_FRUIT, CRAFTS_PER_LOT, Class, Command, CommandError, Education, Event, FIRST_PEOPLE, GRAIN_PER_MEAT, Good, Ground, Group, HUNT_FULL, Job, KEPT_DAYS, Kind,
    LEARNING_DAYS, LEAVES_AFTER, Mood, Need, PLEASURE, PUPILS, PlotId, Resource, Resources, SCARCE, SEATS, Stage, Stock, TOWNHOUSE_BEDS, Town,
};

use crate::cdlod::settlement::{ParcelState, Purpose, Site};
use crate::cdlod::{Caravan, Consignment, Folk, Freight, LEAST_FIELDS, LEAST_PLOTS, Lies, NoRoom, PlayedVillage, Trade, VillagePlace};
use crate::world::Terrain;

/// How long a day lasts at normal speed.
const DAY_S: f32 = 2.0;
const SPEEDS: [f32; 3] = [1.0, 3.0, 10.0];
/// How much faster people on screen go at each: at ten times they would be a blur.
const PACES: [f32; 3] = [1.0, 2.0, 4.0];
/// No more days than this in one frame, however long it took.
const MOST_DAYS: u32 = 5;
const LOG_LINES: usize = 6;

const GOOD: egui::Color32 = egui::Color32::from_rgb(120, 200, 110);
/// Plots that can be built on: light, to show on grass.
/// Plots by water.
const WATER: egui::Color32 = egui::Color32::from_rgb(110, 190, 240);
const FREE: egui::Color32 = egui::Color32::from_rgb(225, 250, 170);
const FAIR: egui::Color32 = egui::Color32::from_rgb(225, 180, 80);
const POOR: egui::Color32 = egui::Color32::from_rgb(225, 95, 75);
/// Villages that are not the player's, on the map.
const NOT_OURS: egui::Color32 = egui::Color32::from_rgb(165, 165, 165);

/// What a click on a plot does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Build(BuildingKind),
    Demolish,
    /// Found a new village.
    Found,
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
    /// In a word or two.
    fn name(&self) -> String {
        let lies = match self.wooded {
            _ if self.place.by_stream => "By a stream",
            0.75.. => "In the woods",
            0.5.. => "Thin woods",
            _ => "Open land",
        };
        // Fish are no use without a place for a fishery.
        let has = if self.place.by_water > 0 { self.has } else { self.has.without(Resource::Fish) };
        let has = resource_names(has);
        if has.is_empty() { lies.to_string() } else { format!("{lies} · {has}") }
    }

    fn details(&self) -> String {
        let (p, trees) = (&self.place, (self.wooded * 100.0).round());
        let by_water = if p.by_water > 0 { format!(", {} by water", p.by_water) } else { String::new() };
        let road = p.road_m.map_or_else(|| "Looking for a road…".into(), |m| format!("{:.1} km by road", m / 1000.0));
        format!("{}\n{} plots{by_water} · {} fields\n{trees}% wooded · {road}", self.name(), p.plan.plots.len(), p.plan.fields.len())
    }
}

/// Boats at sea for each fishery.
const BOATS: usize = 2;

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
const NAMES: [&str; 8] =
    ["Ashby", "Millbrook", "Thornwick", "Elmsford", "Hartwell", "Oakhollow", "Wrenfield", "Stonebridge"];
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
    /// Who lives there, as last shown to the renderer: as many as there are, at the same jobs.
    folk: Vec<Folk>,
    /// How many there have ever been.
    names: u32,
}

impl Village {
    fn new(number: usize, v: PlayedVillage, from: Option<(usize, Vec<DVec2>)>) -> Self {
        let bare = |site: Site| {
            let purpose = if site.is_field { Purpose::Farmland } else { Purpose::Residential };
            Plot { shown: ParcelState::sound(purpose, 0), site }
        };
        let name = NAMES[number % NAMES.len()];
        Self {
            name: if number < NAMES.len() { name.into() } else { format!("{name} {}", number / NAMES.len() + 1) },
            from,
            settlement: v.settlement,
            hearth: v.hearth,
            plots: v.sites.into_iter().map(bare).collect(),
            folk: Vec::new(),
            names: 0,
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
    tool: Option<Tool>,
    /// The plot under the pointer.
    hover: Option<usize>,
    /// Every building has its name on it, not only the one under the pointer.
    labels: bool,
    /// Why the last order was refused.
    refusal: Option<String>,
    /// What has happened, the latest last.
    log: Vec<(u64, String, egui::Color32)>,
}

impl TownPlay {
    /// Founds the first village on what `CdlodRenderer::first_village` says can be built on.
    /// It starts paused, so there is time to look round. `trees` says how much of the land round
    /// a place is wooded, from 0 to 1 (`trees_round`).
    pub fn new(seed: u64, first: PlayedVillage, has: Resources, trees: impl Fn(DVec2) -> f64) -> Self {
        Self {
            county: County::new(Town::found(seed, plots_of(&first, trees)).with_resources(has)),
            villages: vec![Village::new(0, first, None)],
            here: 0,
            send_to: 1,
            search: Search::default(),
            paused: true,
            speed: 0,
            owed: 0.0,
            people_s: 0.0,
            tool: None,
            hover: None,
            labels: true,
            refusal: None,
            log: Vec::new(),
        }
    }

    /// The settlement whose neighbouring parcels should be looked at for a new village, once.
    /// Answer with `look_in`.
    pub fn wants_parcels(&self) -> Option<usize> {
        let asks = self.tool == Some(Tool::Found) && self.search.left.is_none();
        asks.then(|| self.villages[self.looks_from()].settlement)
    }

    pub fn look_in(&mut self, parcels: Vec<(u32, DVec2)>, ratings: Vec<(DVec2, Lies)>) {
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
            let next_to = |k: &usize| !self.county.is_players(*k) && self.county.way(self.here, *k).is_some_and(|w| w.0.len() == 2);
            self.search.past = (0..self.villages.len()).find(next_to);
            if self.search.past.is_some() {
                self.search.left = None;
            }
        }
    }

    /// The parcel to look at now, and the settlement to found from. Answer with `add_spot`
    /// for each place in it, and `parcel_done`.
    pub fn next_parcel(&self) -> Option<(usize, (u32, DVec2))> {
        let parcel = self.search.left.as_ref()?.last()?;
        Some((self.villages[self.looks_from()].settlement, *parcel))
    }

    /// A place has been found in that parcel. There may be more.
    pub fn add_spot(&mut self, spot: Spot) {
        self.search.places.push(spot);
    }

    /// There are no more places in that parcel.
    pub fn parcel_done(&mut self) {
        if let Some(left) = &mut self.search.left {
            left.pop();
        }
        self.look_past();
    }

    /// The number of the place where the player has just chosen to found a village. Answer with
    /// `founded`.
    pub fn chosen_place(&mut self) -> Option<Chosen> {
        self.search.chosen.take()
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

    /// The settlement from which a road is wanted to the village tried. Answer with `road_tried`.
    pub fn wants_road(&self) -> Option<usize> {
        let t = self.search.trial.as_ref()?;
        let laid = t.why_not.is_none() && t.spot.as_ref().is_some_and(|s| s.place.road_m.is_none());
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
        }
    }

    /// A village has been laid out where the player chose, at the end of `road`.
    pub fn founded(&mut self, seed: u64, v: PlayedVillage, road: Vec<DVec2>, has: Resources, trees: impl Fn(DVec2) -> f64) {
        let number = self.villages.len();
        let (metres, past) = (length_m(&road), self.search.past);
        let seed = seed.wrapping_add(number as u64);
        let from = self.here;
        if let Err(why) = self.county.found(from, past, seed, plots_of(&v, trees), has, metres) {
            self.refusal = Some(cannot_found(why));
            return;
        }
        self.villages.push(Village::new(number, v, Some((past.unwrap_or(from), road))));
        self.write(number, format!("Founded from {}", self.villages[from].name), GOOD);
        self.go_to(number);
    }

    /// There is a village at the end of `road` from the first that is not the player's.
    pub fn add_neighbour(&mut self, seed: u64, v: PlayedVillage, road: Vec<DVec2>, has: Resources, trees: impl Fn(DVec2) -> f64) {
        let number = self.villages.len();
        let town = Town::settled(seed.wrapping_add(number as u64), plots_of(&v, trees), has);
        self.county.add_neighbour(town, length_m(&road));
        let mut village = Village::new(number, v, Some((0, road)));
        village.name += " (NPC)";
        self.villages.push(village);
        self.write(0, format!("{} is your neighbour, and a merchant from there is here", self.villages[number].name), GOOD);
    }

    /// Whether the village turned to is one of the player's.
    fn is_ours(&self) -> bool {
        self.county.is_players(self.here)
    }

    /// The villages of the player.
    fn ours(&self) -> impl Iterator<Item = &Town> {
        self.county.towns.iter().enumerate().filter(|(k, _)| self.county.is_players(*k)).map(|(_, t)| t)
    }

    /// The way that goods go from one village to another, along the roads.
    fn way(&self, from: usize, to: usize) -> Vec<DVec2> {
        let through = self.county.way(from, to).map_or(Vec::new(), |w| w.0);
        let mut out = Vec::new();
        for leg in through.windows(2) {
            match (&self.villages[leg[0]].from, &self.villages[leg[1]].from) {
                (_, Some((a, road))) if *a == leg[0] => out.extend(road),
                (Some((b, road)), _) if *b == leg[1] => out.extend(road.iter().rev()),
                _ => {}
            }
        }
        out
    }

    /// How much of its way a load has come, from 0 to 1.
    fn come(&self, s: &Shipment) -> f64 {
        let days = f64::from(s.days - s.left) + f64::from(self.owed.clamp(0.0, 1.0));
        (days / f64::from(s.days)).min(1.0)
    }

    /// The goods on the road, for the people who carry them.
    pub fn goods(&self) -> Vec<Consignment> {
        let goods = self.county.shipments().iter().map(|s| {
            let through = self.county.way(s.from, s.to).map_or(Vec::new(), |w| w.0);
            Consignment {
                towns: through.into_iter().map(|k| self.villages[k].settlement).collect(),
                share: self.come(s),
                freight: match s.good {
                    Good::Grain => Freight::Grain,
                    Good::Wood => Freight::Wood,
                    Good::Meat => Freight::Meat,
                    Good::Fruit => Freight::Fruit,
                    // PLACEHOLDER: in the same baskets and sacks.
                    Good::Beer | Good::Cider | Good::Tools | Good::Crafts => Freight::Fruit,
                    Good::Stone | Good::Iron => Freight::Grain,
                },
            }
        });
        goods.collect()
    }

    /// How much of their way a merchant has come. Those in a village are at its end.
    fn merchant_come(&self, m: &Merchant) -> f64 {
        if m.left == 0 {
            return 1.0;
        }
        let days = f64::from(m.days - m.left) + f64::from(self.owed.clamp(0.0, 1.0));
        (days / f64::from(m.days)).min(1.0)
    }

    /// The merchants, for the map.
    pub fn merchants(&self) -> Vec<Caravan> {
        let all = self.county.merchants().iter().zip(0..);
        let caravan = |(m, id): (&Merchant, u32)| Caravan {
            id,
            towns: self.county.way(m.from, m.to).map_or(Vec::new(), |w| w.0).into_iter().map(|k| self.villages[k].settlement).collect(),
            share: self.merchant_come(m),
            market: m.is_in().map(|k| self.villages[k].hearth),
            laden: m.load() > 0,
        };
        all.map(caravan).collect()
    }

    /// The village the player is looking after now.
    fn town(&self) -> &Town {
        &self.county.towns[self.here]
    }

    fn plots(&self) -> &[Plot] {
        &self.villages[self.here].plots
    }

    /// Turns to another village.
    fn go_to(&mut self, village: usize) {
        if village != self.here && village < self.villages.len() {
            self.here = village;
            self.hover = None;
            self.put_tool_away();
        }
    }

    /// The number of the village turned to, and where it is.
    pub fn place(&self) -> (usize, DVec2) {
        (self.here, self.villages[self.here].hearth)
    }

    /// Lets `dt` seconds pass.
    pub fn advance(&mut self, dt: f32) {
        if self.paused {
            return;
        }
        self.people_s += f64::from(dt.min(0.25) * PACES[self.speed]);
        self.owed += dt * SPEEDS[self.speed] / DAY_S;
        for _ in 0..MOST_DAYS {
            if self.owed < 1.0 {
                break;
            }
            self.owed -= 1.0;
            let news = self.county.step();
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
                self.write(d.village, text, FREE);
            }
            for d in news.delivered {
                let what = format!("{} {} came from {}", d.amount, good_name(d.good).to_lowercase(), self.villages[d.from].name);
                self.write(d.to, what, GOOD);
            }
        }
        // What could not be caught up with is let go.
        self.owed = self.owed.min(1.0);
    }

    /// The parcels that should look different from last time, for `CdlodRenderer::set_parcel`:
    /// the settlement, the parcel and how it is.
    pub fn changes(&mut self) -> Vec<(usize, usize, ParcelState)> {
        let mut out = Vec::new();
        for (v, town) in self.villages.iter_mut().zip(&self.county.towns) {
            for p in &mut v.plots {
                let now = match town.building_on(p.id()) {
                    Some((_, b)) => look(&b, town.is_ruin(&b)),
                    None => ParcelState { level: 0, ..p.shown },
                };
                if now != p.shown {
                    p.shown = now;
                    out.push((v.settlement, p.site.parcel, now));
                }
            }
        }
        out
    }

    /// How many fishing boats are out off each settlement: some for each fishery.
    pub fn boats(&self) -> Vec<(usize, usize)> {
        let of = |t: &Town| t.finished(BuildingKind::Fishery).count() * BOATS;
        self.villages.iter().zip(&self.county.towns).map(|(v, t)| (v.settlement, of(t))).collect()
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
        let (text, colour) = match e {
            Event::Finished { kind, .. } => (format!("{} finished", building_name(kind)), GOOD),
            Event::RanOut { good } => (format!("The village ran out of {}", good_name(good).to_lowercase()), POOR),
            Event::CouldNotPay => ("The treasury could not pay everybody in full".to_string(), POOR),
            Event::HuntedOut => ("The last of the game was killed: the cabins are left to ruin".to_string(), POOR),
            Event::Learnt => ("Somebody learnt to read and write".to_string(), GOOD),
            Event::Rose { count: 1 } => ("Somebody became a townsperson".to_string(), GOOD),
            Event::Rose { count } => (format!("{count} peasants became townsfolk"), GOOD),
            Event::Arrived => ("Somebody moved in".to_string(), GOOD),
            Event::Left => ("Somebody left: life here was too hard".to_string(), POOR),
            Event::Refused { why, .. } => (refusal(why), FAIR),
        };
        self.write(village, text, colour);
    }

    /// Puts a line in the log, with the village's name if there are more.
    fn write(&mut self, village: usize, text: String, colour: egui::Color32) {
        let text = if self.villages.len() > 1 { format!("{}: {text}", self.villages[village].name) } else { text };
        self.log.push((self.county.towns[village].tick, text, colour));
        if self.log.len() > LOG_LINES {
            self.log.remove(0);
        }
    }

    fn order(&mut self, c: Command) {
        // What jobs pay and what is taxed is the same in all villages.
        let everywhere = matches!(c, Command::SetSalary { .. } | Command::SetAutoSalary { .. } | Command::SetSubsidy { .. } | Command::SetTax { .. });
        let ours = (0..self.villages.len()).filter(|k| self.county.is_players(*k) && (everywhere || *k == self.here));
        let refused = ours.collect::<Vec<_>>().into_iter().find_map(|k| self.county.towns[k].apply(&c).err());
        self.refusal = refused.map(refusal);
    }

    /// The pointer is over this place on the ground, or not over the world at all.
    pub fn point_at(&mut self, at: Option<DVec2>) {
        // The nearest, as places can lie over each other.
        let away = |s: &Spot| at.map(|at| s.place.hearth.distance(at)).filter(|d| *d < MARK_M);
        let under = self.search.places.iter().enumerate().filter_map(|(k, p)| Some((k, away(p)?)));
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
        // A new village is no matter of plots.
        let Some(p) = at.filter(|_| self.tool != Some(Tool::Found)) else {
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
            (self.is_usable(plot), built, !plot.site.is_field, std::cmp::Reverse(*k))
        });
    }

    /// Whether the tool in hand can be used on a plot.
    fn is_usable(&self, p: &Plot) -> bool {
        match self.tool {
            Some(Tool::Build(kind)) => self.town().can_build(p.id(), kind).is_ok(),
            Some(Tool::Demolish) => self.town().can_demolish(p.id()).is_ok(),
            Some(Tool::Found) | None => false,
        }
    }

    /// A click on the world: whatever the tool in hand does to the plot under the pointer.
    pub fn click(&mut self) {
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
        let (Some(tool), Some(at)) = (self.tool, self.hover) else { return };
        let plot = self.plots()[at].id();
        self.order(match tool {
            Tool::Build(kind) => Command::Build { plot, kind },
            Tool::Demolish => Command::Demolish { plot },
            Tool::Found => return,
        });
    }

    pub fn put_tool_away(&mut self) {
        self.tool = None;
        self.refusal = None;
        self.search = Search::default();
    }

    pub fn keys(&mut self, i: &egui::InputState) {
        if i.key_pressed(egui::Key::Space) {
            self.paused = !self.paused;
        }
        for (n, key) in [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3].into_iter().enumerate() {
            if i.key_pressed(key) {
                (self.speed, self.paused) = (n, false);
            }
        }
        if i.key_pressed(egui::Key::V) {
            self.go_to((self.here + 1) % self.villages.len());
        }
        if i.key_pressed(egui::Key::Escape) {
            self.put_tool_away();
        }
    }

    /// Plots the tool in hand can be used on, names of what stands there, and what is under
    /// the pointer. `to_screen` says where a place on the ground is drawn. From `far` off, only
    /// what the tool in hand needs.
    pub fn overlay(&self, painter: &egui::Painter, far: bool, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        let outline = |p: &Plot| p.site.outline.iter().map(|c| to_screen(*c)).collect::<Vec<_>>();
        for (k, p) in self.plots().iter().enumerate() {
            let on = self.town().building_on(p.id()).map(|(_, b)| b);
            let usable = self.is_usable(p);
            let hovered = self.hover == Some(k);
            if usable || (hovered && (on.is_some() || self.tool.is_some())) {
                let colour = match (usable, self.tool) {
                    (true, Some(Tool::Demolish)) => POOR,
                    (true, _) => FREE,
                    (false, Some(_)) => POOR,
                    (false, None) => egui::Color32::WHITE,
                };
                let (width, fill) = if hovered { (3.0, 0.3) } else { (1.5, 0.12) };
                let stroke = egui::Stroke::new(width, colour);
                painter.add(egui::Shape::convex_polygon(outline(p), colour.gamma_multiply(fill), stroke));
            }
            // How good a place it would be, where that differs.
            if let (true, true, Some(Tool::Build(kind))) = (usable, hovered, self.tool)
                && let Some(good) = kind.makes().filter(|_| kind.ground() == Ground::Village && kind.uses().is_empty())
            {
                let suits = self.town().suits(p.id(), kind);
                let makes = suits.of(kind.output());
                label(painter, to_screen(p.site.middle), format!("{makes} {} a day here", good_name(good).to_lowercase()), FREE);
            }
            if let Some(b) = on.filter(|_| !far && (self.labels || hovered)) {
                let ruin = self.town().is_ruin(&b);
                let text = if b.kind == BuildingKind::Urban && b.is_finished() {
                    if !hovered {
                        continue; // what stands in it has names of its own
                    }
                    building_name(b.kind).to_string()
                } else if ruin {
                    format!("Ruined {}", building_name(b.kind).to_lowercase())
                } else if b.is_finished() {
                    building_name(b.kind).to_string()
                } else {
                    format!("{} {}%", building_name(b.kind), b.progress().get() / 10)
                };
                let colour = if b.is_finished() && !ruin { egui::Color32::WHITE } else { FAIR };
                label(painter, to_screen(p.site.middle), text, colour);
            }
        }
    }

    /// The other villages, the places for new ones, and how far goods on the road have come. From
    /// `far` off every village has its name with how many live there and how happy they are, and
    /// goods are left out.
    pub fn far_overlay(&self, painter: &egui::Painter, far: bool, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        // The parcels next door, by how a village would lie there.
        let mut ground = egui::Mesh::default();
        for (at, lies) in &self.search.ratings {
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
        for (k, (v, t)) in self.villages.iter().zip(&self.county.towns).enumerate() {
            let grey = (!self.county.is_players(k)).then_some(NOT_OURS);
            if far {
                village_label(painter, to_screen(v.hearth), &v.name, t, grey);
            } else if k != self.here {
                label(painter, to_screen(v.hearth), v.name.clone(), grey.unwrap_or(egui::Color32::WHITE));
            }
        }
        let ring = |at: DVec2, r: f64| {
            let to = |i: u32| at + DVec2::from_angle(f64::from(i) * std::f64::consts::TAU / 48.0) * r;
            (0..48).map(|i| to_screen(to(i))).collect::<Vec<_>>()
        };
        let mark = |s: &Spot, width: f32, fill: f32| {
            let stroke = egui::Stroke::new(width, FREE);
            painter.add(egui::Shape::convex_polygon(ring(s.place.hearth, MARK_M), FREE.gamma_multiply(fill), stroke));
        };
        for (k, s) in self.search.places.iter().enumerate() {
            if self.search.hover != Some(k) {
                mark(s, 1.5, 0.15);
                label(painter, to_screen(s.place.hearth), s.name(), FREE);
            }
        }
        // Last, to lie over the others: the village there would be, and more about it.
        let over = |at: DVec2| to_screen(at) - egui::vec2(0.0, 46.0);
        if let Some(s) = self.search.hover.and_then(|k| self.search.places.get(k)) {
            plan(painter, s, true, &to_screen);
            label(painter, over(s.place.hearth), s.details(), FREE);
        } else if let Some(t) = self.search.trial.as_ref().filter(|_| self.search.pointer.is_some()) {
            if let Some(s) = &t.spot {
                plan(painter, s, t.why_not.is_none(), &to_screen);
            }
            let at = t.spot.as_ref().map_or(t.at, |s| s.place.hearth);
            match (t.why_not, &t.spot) {
                (Some(why), _) => label(painter, over(at), no_room(why), POOR),
                (None, Some(s)) => label(painter, over(at), s.details(), FREE),
                _ => {}
            }
        }
        if far {
            return;
        }
        for (k, s) in self.county.shipments().iter().enumerate() {
            let at = along(&self.way(s.from, s.to), self.come(s));
            // Loads sent together would lie on each other.
            let same = |o: &&Shipment| (o.from, o.to, o.left) == (s.from, s.to, s.left);
            let row = self.county.shipments()[..k].iter().filter(same).count();
            let text = format!("{} {} to {}", s.amount, good_name(s.good).to_lowercase(), self.villages[s.to].name);
            label(painter, to_screen(at) + egui::vec2(0.0, row as f32 * 20.0), text, FREE);
        }
        for (k, m) in self.county.merchants().iter().enumerate() {
            let on_road = || along(&self.way(m.from, m.to), self.merchant_come(m));
            let at = m.is_in().map_or_else(on_road, |k| self.villages[k].hearth);
            // Several may be in a village: over its name, and clear of the people at the fire.
            let same = |o: &&Merchant| m.left == 0 && (o.to, o.left) == (m.to, 0);
            let row = self.county.merchants()[..k].iter().filter(same).count();
            let up = if m.left == 0 { -45.0 - row as f32 * 20.0 } else { 0.0 };
            let text = if m.left == 0 { "Merchant".to_string() } else { format!("Merchant to {}", self.villages[m.to].name) };
            label(painter, to_screen(at) + egui::vec2(0.0, up), text, FAIR);
        }
    }

    /// The villages, one of which is turned to. Those in trouble show in red.
    fn choose_village(&mut self, ui: &mut egui::Ui) {
        if self.villages.len() < 2 {
            return;
        }
        let mut to = self.here;
        ui.horizontal_wrapped(|ui| {
            for (k, (v, t)) in self.villages.iter().zip(&self.county.towns).enumerate() {
                let hard = t.population() == 0 || t.groups.iter().any(|(_, g)| g.lacks(SCARCE));
                let mut text = egui::RichText::new(format!("{} · {}", v.name, t.population())).strong();
                if hard {
                    text = text.color(POOR);
                }
                let hint = if hard { "Life is too hard there. V: the next village" } else { "V: the next village" };
                let whose = if self.county.is_players(k) { "" } else { "Your neighbour. " };
                if ui.selectable_label(k == self.here, text).on_hover_text(format!("{whose}{hint}")).clicked() {
                    to = k;
                }
            }
        });
        self.go_to(to);
        ui.separator();
    }

    /// The village's panel. True when the player wants to end the demo.
    pub fn panel(&mut self, ui: &mut egui::Ui) -> bool {
        let mut end = false;
        ui.horizontal(|ui| {
            ui.heading(format!("Day {}", self.town().tick + 1));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                end = ui.small_button("End demo").clicked();
            });
        });
        ui.horizontal(|ui| {
            if ui.selectable_label(self.paused, "Pause").on_hover_text("Space").clicked() {
                self.paused = !self.paused;
            }
            for (k, speed) in SPEEDS.into_iter().enumerate() {
                let on = !self.paused && self.speed == k;
                if ui.selectable_label(on, format!("{speed:.0}×")).on_hover_text(format!("{}", k + 1)).clicked() {
                    (self.speed, self.paused) = (k, false);
                }
            }
        });
        ui.separator();
        self.choose_village(ui);
        if self.ours().all(|t| t.population() == 0) {
            ui.colored_label(POOR, "Everybody has left. End the demo to start again.");
        } else if self.town().population() == 0 {
            ui.colored_label(POOR, "Everybody has left this village.");
        }
        if self.is_ours() {
            self.money(ui);
        } else {
            ui.label(egui::RichText::new("Your neighbour").strong());
            ui.label(egui::RichText::new("They look after themselves, with a treasury of their own. Merchants trade between you").weak().small());
        }
        ui.separator();
        self.people(ui);
        ui.separator();
        self.stock(ui);
        if self.is_ours() {
            ui.separator();
            self.jobs(ui);
            ui.separator();
            self.buildings(ui);
            self.warnings(ui);
        }
        if let Some(why) = &self.refusal {
            ui.colored_label(FAIR, why);
        }
        if !self.log.is_empty() {
            ui.separator();
            for (day, text, colour) in self.log.iter().rev() {
                ui.label(egui::RichText::new(format!("Day {day}: {text}")).small().color(*colour));
            }
        }
        end
    }

    /// The player's treasury, what came in and went out yesterday in all their villages, and taxes.
    fn money(&mut self, ui: &mut egui::Ui) {
        let sum = |of: fn(&Books) -> u32| self.ours().map(|t| of(&t.books())).sum::<u32>();
        let (sales, tax, paid) = (sum(|b| b.sales), sum(|b| b.tax), sum(|b| b.paid));
        let trade = i64::from(sum(|b| b.sold)) - i64::from(sum(|b| b.bought));
        let treasury = self.town().treasury();
        let net = i64::from(sales) + i64::from(tax) + trade - i64::from(paid);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(format!("Treasury · {} coins", treasury / COIN)).strong())
                .on_hover_text("Yours, for all villages. It gets what people spend at the market and the tax on what they save, and pays everybody who works. While it holds less than 20 days of salaries, those on auto come down");
            ui.colored_label(if net < 0 { POOR } else { GOOD }, format!("{} a day", signed(net)));
        });
        let small = |text: String| egui::RichText::new(text).weak().small();
        let merchants = if trade == 0 { String::new() } else { format!(" · merchants {}", signed(trade)) };
        ui.label(small(format!("Yesterday: sales {} · savings {} · salaries {}{merchants}", signed(sales.into()), signed(tax.into()), signed(-i64::from(paid)))))
            .on_hover_text("What people spent at the market, what you took of their savings, what you paid them, and what merchants paid you less what you paid them");
        let mut order = None;
        for class in Class::ALL.into_iter().filter(|c| self.town().of_class(*c) > 0) {
            let each = self.town().purses_of(class) / self.town().of_class(class).max(1);
            ui.horizontal(|ui| {
                let mut rate = u32::from(self.town().tax(class).get()) / 10;
                ui.label(format!("Savings tax, {}", class_name(class).to_lowercase()));
                let hint = "The share of the money they have left in the evening that goes back to the treasury each day. Drag, or click to type";
                if ui.add(egui::DragValue::new(&mut rate).range(0..=100).speed(0.2).suffix("%")).on_hover_text(hint).changed() {
                    order = Some(Command::SetTax { class, rate: Permille::new(rate as u16 * 10) });
                }
                ui.label(small(format!("they have {} each", coins(each))));
            });
        }
        if self.town().is_broke() {
            let hint = "Everybody got a part of their pay, and one in ten quits a day until all are paid in full. Lower salaries, pay for fewer jobs, raise taxes, or have more for people to buy";
            ui.colored_label(POOR, "The treasury cannot pay everybody").on_hover_text(hint);
        }
        if let Some(c) = order {
            self.order(c);
        }
    }

    fn people(&self, ui: &mut egui::Ui) {
        let t = self.town();
        let folk = t.of_class(Class::Townsfolk);
        let townsfolk = if folk > 0 { format!("{folk} townsfolk · ") } else { String::new() };
        let text = format!("{} peasants · {townsfolk}{} beds · {} can read", t.of_class(Class::Peasant), t.beds(), t.educated());
        ui.label(egui::RichText::new(text).strong())
            .on_hover_text("Those who can read work 10% faster. Priests need it, and teach themselves if they must. A church teaches one in ten of the happy, a schoolhouse half");
        let bar = |ui: &mut egui::Ui, name: &str, v: Permille, hint: String| {
            let v = f32::from(v.get()) / 1000.0;
            let colour = if v >= 0.6 { GOOD } else if v >= 0.3 { FAIR } else { POOR };
            ui.label(name);
            ui.add(egui::ProgressBar::new(v).desired_width(150.0).desired_height(12.0).fill(colour)).on_hover_text(hint);
            ui.end_row();
        };
        // Each class by itself, with its name over it once there are townsfolk.
        for class in Class::ALL.into_iter().filter(|c| folk == 0 && *c == Class::Peasant || t.of_class(*c) > 0) {
            if folk > 0 {
                ui.label(egui::RichText::new(class_name(class)).strong());
            }
            egui::Grid::new(("needs", class)).num_columns(2).show(ui, |ui| {
                let happiness = t.happiness_of(class);
                let mood = mood_name(Mood::at(happiness)).0;
                let hint = format!("Needs make 35% of it, wants the rest. While everybody is at 50% on average, newcomers come if there is a free bed, each with {} coins", POCKET / COIN);
                bar(ui, "Happiness", happiness, format!("{mood}. {hint}"));
                // Needs first, then wants.
                let (needs, wants): (Vec<Need>, Vec<Need>) = Need::ALL.iter().filter(|n| class.asks(**n) > 0).partition(|n| n.is_basic());
                for n in needs.into_iter().chain(wants) {
                    let kind = if n.is_basic() { "" } else { " (want)" };
                    bar(ui, &format!("{}{kind}", need_name(n)), t.need_of(class, n), need_hint(class, n));
                }
                // What they only enjoy is shown while there is any.
                for n in Need::ALL.into_iter().filter(|n| class.enjoys(*n)) {
                    let has = t.need_of(class, n);
                    if has > Permille::ZERO || t.stock().get(Good::Crafts) > 0 {
                        let hint = format!("They do not ask for crafts, and are up to {}% happier with one a day each. They spend up to a tenth of the money they have left on them, so more buy when crafts are cheap. Townsfolk get theirs first", PLEASURE.get() / 10);
                        bar(ui, &format!("{} (extra)", need_name(n)), has, hint);
                    }
                }
            });
        }
        let rising = t.rising();
        if rising > 0 && self.is_ours() {
            let who = if rising == 1 { "1 peasant is".to_string() } else { format!("{rising} peasants are") };
            ui.colored_label(GOOD, format!("{who} ready to become townsfolk"))
                .on_hover_text("They can read and are happy. Turn a house into a townhouse for them. That takes stone, from a quarry");
        }
        egui::CollapsingHeader::new(format!("Groups · {}", t.groups.len())).id_salt("groups").show(ui, |ui| {
            egui::Grid::new("groups").num_columns(4).show(ui, |ui| {
                let mut groups: Vec<&Group> = t.groups.iter().map(|(_, g)| g).collect();
                groups.sort_by_key(|g| g.kind);
                for g in groups {
                    let does = g.kind.job.map_or("Idle", job_name);
                    let reads = match g.kind.class {
                        Class::Townsfolk if g.kind.education == Education::High => ", townsfolk, high education",
                        Class::Townsfolk => ", townsfolk",
                        Class::Peasant if g.kind.is_educated() => ", can read",
                        Class::Peasant => "",
                    };
                    ui.label(g.amount.to_string());
                    ui.label(format!("{does}{reads}"));
                    let (name, colour) = mood_name(g.mood());
                    ui.colored_label(colour, format!("{name} {}%", g.happiness().get() / 10))
                        .on_hover_text(format!("Works at {}% speed: slower if unhappy, 10% faster if they can read, 20% with a high education", g.speed() / 10));
                    ui.label(format!("{} each", coins(g.purse / g.amount.max(1)))).on_hover_text("Coins they have");
                    ui.end_row();
                }
            });
        });
    }

    /// Who goes short of what they need. The bars are averages, in which the well fed hide the
    /// hungry. Shown at the bottom, so that no button moves when it comes.
    fn warnings(&self, ui: &mut egui::Ui) {
        let t = self.town();
        for (_, g) in t.groups.iter() {
            let short = Permille::new(500);
            if !g.lacks(short) {
                continue;
            }
            let who = g.kind.job.map_or("People without work", job_name);
            let who = if g.kind.class == Class::Townsfolk { format!("Townsfolk ({})", who.to_lowercase()) } else { who.to_string() };
            let lacking = Need::ALL.iter().filter(|n| n.is_basic() && g.need(**n) < short);
            let what: Vec<String> = lacking.map(|n| need_name(*n).to_lowercase()).collect();
            let mut text = format!("{who} go short of {}", what.join(" and "));
            if g.lacks(SCARCE) {
                text += &format!(" and leave in {} days", LEAVES_AFTER.saturating_sub(g.misery));
            }
            ui.colored_label(POOR, text).on_hover_text("People without work gather their own food and wood");
        }
    }

    /// What the village holds. With a trading post each good can be sent to another village.
    fn stock(&mut self, ui: &mut egui::Ui) {
        let others: Vec<usize> = (0..self.villages.len()).filter(|k| *k != self.here && self.is_ours() && self.county.is_players(*k)).collect();
        if !others.contains(&self.send_to) {
            self.send_to = others.first().copied().unwrap_or(1);
        }
        let to = others.contains(&self.send_to).then_some(self.send_to);
        let open = to.is_some() && self.county.trades(self.here);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Market").strong())
                .on_hover_text(format!("The village's stock, and what each good costs here: wood for a home for a day, or one of anything else. A price rises when what is there would last less than {FAIR_DAYS} days, and falls when it would last longer. People buy what they need first and then what they want. What is short goes to townsfolk first"));
            let Some(to) = to else { return };
            let small = |text: &str| egui::RichText::new(text).weak().small();
            let days = self.county.days(self.here, to).unwrap_or(0);
            let hint = format!("It leaves your stock at once and is {days} days on the road");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !open {
                    ui.label(small("A trading post can send goods to other villages"));
                } else if let [only] = others[..] {
                    ui.label(small(&format!("Send to {}:", self.villages[only].name))).on_hover_text(hint);
                } else {
                    let villages = &self.villages;
                    let choice = egui::ComboBox::from_id_salt("send to").selected_text(small(&villages[to].name));
                    let choice = choice.show_ui(ui, |ui| {
                        for k in &others {
                            ui.selectable_value(&mut self.send_to, *k, villages[*k].name.as_str());
                        }
                    });
                    choice.response.on_hover_text(hint);
                    ui.label(small("Send to"));
                }
            });
        });
        let mut send = None;
        egui::Grid::new("stock").num_columns(5).show(ui, |ui| {
            let known = |g: &Good| {
                let made = BuildingKind::ALL.into_iter().any(|k| k.makes() == Some(*g) && self.has_use_for(k));
                made || self.town().stock().get(*g) > 0
            };
            for g in Good::ALL.into_iter().filter(known) {
                let (made, used) = self.town().flow(g);
                let net = i64::from(made) - i64::from(used);
                let has = self.town().stock().get(g);
                let rots = match g.spoils() {
                    0 => String::new(),
                    n => format!(", of which {} went bad: {}.{}% of the stock does each day", self.town().spoils(g) / 1000, n / 10, n % 10),
                };
                ui.label(good_name(g));
                ui.label(has.to_string());
                ui.colored_label(if net < 0 { POOR } else { GOOD }, format!("{net:+} a day"))
                    .on_hover_text(format!("{made} made, {used} used{rots}. People eat more of the food that is cheap"));
                let price = self.town().price(g);
                let color = if price > COIN * 3 / 2 { POOR } else if price > COIN { FAIR } else { GOOD };
                ui.colored_label(color, coins(price)).on_hover_text("What it costs here, in coins. Have more of it made to bring this down");
                if open {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        let loads = LOADS.map(|n| (n.to_string(), n)).into_iter().chain([("All".to_string(), has)]);
                        for (text, n) in loads {
                            let b = ui.add_enabled(n > 0 && n <= has, egui::Button::new(text).small());
                            if b.on_disabled_hover_text("There is not that much").clicked() {
                                send = Some((g, n));
                            }
                        }
                    });
                }
                ui.end_row();
            }
            if self.town().has(Resource::Hunt) {
                let net = self.town().hunt_flow();
                ui.label("Hunt").on_hover_text("The meat still running about in the woods of this parcel");
                ui.label(self.town().hunt().to_string()).on_hover_text(format!("{HUNT_FULL} at most"));
                ui.colored_label(if net < 0 { POOR } else { GOOD }, format!("{net:+} a day"))
                    .on_hover_text(match self.town().hunt_lasts() {
                        None if net < 0 => "What grows back, less what the hunters kill. It will level off: this many hunters can go on for ever",
                        _ => "What grows back, less what the hunters kill",
                    });
                ui.end_row();
            }
        });
        let loads = self.county.shipments();
        if !loads.is_empty() {
            egui::CollapsingHeader::new(format!("On the road · {}", loads.len())).id_salt("loads").show(ui, |ui| {
                for s in loads {
                    let days = if s.left == 1 { "1 day".to_string() } else { format!("{} days", s.left) };
                    let (what, to) = (good_name(s.good).to_lowercase(), &self.villages[s.to].name);
                    ui.label(egui::RichText::new(format!("{} {what} to {to}: {days}", s.amount)).small());
                }
            });
        }
        let merchants = self.county.merchants();
        if !merchants.is_empty() {
            let hint = format!("One comes with every village you found, and one is from your neighbour. They buy what a village can do without where it is cheap, up to {CARRIES} goods at a time, and sell it to you where it is dear. They keep {} coins to trade with and spend the rest", MERCHANTS_PURSE / COIN);
            egui::CollapsingHeader::new(format!("Merchants · {}", merchants.len())).id_salt("merchants").default_open(true).show(ui, |ui| {
                for m in merchants {
                    let to = &self.villages[m.to].name;
                    let where_to = match (m.is_in(), m.left) {
                        (Some(_), _) => format!("In {to}"),
                        (None, 1) => format!("To {to}, 1 day"),
                        (None, n) => format!("To {to}, {n} days"),
                    };
                    let has = if m.load() > 0 { list(&m.cargo) } else { "nothing".into() };
                    ui.label(egui::RichText::new(format!("{where_to}, with {has}")).small()).on_hover_text(&hint);
                }
            }).header_response.on_hover_text(&hint);
        }
        if let (Some((good, amount)), Some(to)) = (send, to) {
            let sent = self.county.send(self.here, to, good, amount);
            self.refusal = sent.err().map(|e| match e {
                SendError::NoTradingPost => "That needs a finished trading post".into(),
                SendError::NotEnough { has } => format!("There is only {has}"),
                SendError::NowhereToSend => "There is nowhere to send it".into(),
            });
        }
    }

    fn jobs(&mut self, ui: &mut egui::Ui) {
        let idle = self.town().idle();
        ui.label(egui::RichText::new(format!("Jobs · {idle} idle")).strong())
            .on_hover_text("You pay everybody who works. People take the best paid job that is open to them. You say how many posts there are. Salaries follow the prices of what people make, unless you set them. The idle gather food and wood, just enough for themselves. So does anybody who goes hungry or cold in a job");
        let mut order = None;
        let living = self.town().living();
        let mut unwanted = Vec::new();
        egui::Grid::new("jobs").num_columns(7).show(ui, |ui| {
            let small = |text: &str| egui::RichText::new(text).weak().small();
            ui.label("");
            ui.label("");
            ui.label(small("at work")).on_hover_text("How many do it, of the posts there are");
            ui.label("");
            ui.label(small("you pay")).on_hover_text("Coins a day for each, out of the treasury");
            ui.label(small("auto")).on_hover_text("Whether a salary follows the price of what they make, by itself. It then changes once a week");
            ui.label(small("subsidy")).on_hover_text("Whether a job is subsidised: you pay whatever it takes to have all its posts filled");
            ui.end_row();
            // Jobs that need what the parcel does not have are left out.
            // So are those the player has not come to yet.
            let can = |j: &Job| j.workplace().is_none_or(|k| self.has_use_for(k));
            for job in Job::ALL.into_iter().filter(can) {
                let (now, posts, places) = (self.town().workers(job), self.town().posts(job), self.town().places(job));
                let set = |count| Some(Command::SetPosts { job, count });
                ui.label(job_name(job)).on_hover_text(job_hint(job));
                let fewer = ui.add_enabled(posts > 0, egui::Button::new("−").min_size([22.0, 0.0].into()));
                if fewer.on_hover_text("One post fewer").clicked() {
                    order = set(posts - 1);
                }
                let text = egui::RichText::new(format!("{now} / {posts}"));
                let text = if now < posts { text.color(FAIR) } else { text };
                let there = places.map_or("They need no workplace".into(), |p| format!("There are places for {p}"));
                ui.label(text).on_hover_text(format!("{now} at work in {posts} posts. {there}"));
                let starts_farm = job.builds_own() && self.town().builds_farms();
                let more = starts_farm || places.is_none_or(|p| posts < p);
                let more = ui.add_enabled(more, egui::Button::new("+").min_size([22.0, 0.0].into()));
                let more = more.on_hover_text("One post more").on_disabled_hover_text("No free places: build another workplace");
                if more.clicked() {
                    order = set(posts + 1);
                }
                let mut pay = f64::from(self.town().salary(job)) / f64::from(COIN);
                let most = f64::from(MOST_PAY / COIN);
                let drag = egui::DragValue::new(&mut pay).range(0.0..=most).speed(0.02).fixed_decimals(2);
                if ui.add(drag).on_hover_text(salary_hint(job, living)).changed() {
                    order = Some(Command::SetSalary { job, pay: (pay * f64::from(COIN)).round() as u32 });
                }
                let mut auto = self.town().is_auto_pay(job);
                let hint = "On: more when what they make is dear and less when it is cheap, but always enough to live on. Off: it stays as it is until you change it";
                if ui.checkbox(&mut auto, "").on_hover_text(hint).changed() {
                    let pay = self.town().salary(job);
                    order = Some(if auto { Command::SetAutoSalary { job } } else { Command::SetSalary { job, pay } });
                }
                let mut fill = self.town().is_subsidised(job);
                let hint = "Subsidise it: the automatic salary rises as far as it takes to fill all the posts, a little above what other jobs pay. Good for priests and teachers. Nobody comes if nobody can do the job, or if there is no food or firewood to buy";
                if ui.checkbox(&mut fill, "").on_hover_text(hint).changed() {
                    order = Some(Command::SetSubsidy { job, on: fill });
                }
                if posts > now && self.town().salary(job) < least_for(job, living) {
                    unwanted.push(job);
                }
                ui.end_row();
            }
        });
        let peasant = Class::Peasant as usize;
        if expects(&Kind::default(), living) > expects(&Kind::default(), [0; Class::ALL.len()]) {
            let hint = "Food for a day and a share of a fire, at today's prices. People take no job that pays less. Have more food and wood made, and it gets cheaper";
            ui.colored_label(FAIR, format!("Living costs {} a day, so people ask for more", coins(living[peasant]))).on_hover_text(hint);
        }
        for job in unwanted {
            let (least, pay) = (least_for(job, living), self.town().salary(job));
            let text = format!("No more {}: they get {}, and want {}", job_name(job).to_lowercase(), coins(pay), coins(least));
            ui.colored_label(FAIR, text).on_hover_text(salary_hint(job, living));
        }
        let mut farms = self.town().builds_farms();
        let hint = "A farm, orchard or animal farm is started by itself when you ask for more farmers, tree keepers or herders than there are places";
        if ui.checkbox(&mut farms, "Start farms for new farmers, keepers and herders").on_hover_text(hint).changed() {
            order = Some(Command::SetBuildsFarms { on: farms });
        }
        for job in Job::ALL.into_iter().filter(|j| j.builds_own()) {
            let waiting = self.town().workers(job).saturating_sub(self.town().places(job).unwrap_or(0));
            if waiting > 0 {
                ui.colored_label(FAIR, format!("{} still building their farm: {waiting}", job_name(job)));
            }
        }
        let (raised, most) = (self.town().raised(), self.town().makes(Job::Herder));
        if raised < most {
            let hint = format!("Animals get only the grain that is left when {KEPT_DAYS} days' worth is put by for people");
            ui.colored_label(FAIR, format!("Too little grain to spare for the animals: {raised} meat a day, not {most}")).on_hover_text(hint);
        }
        for job in [Job::CiderMaker, Job::Brewer, Job::Crafter, Job::Smith] {
            let (made, most) = (self.town().turns_out(job), self.town().makes(job));
            let Some(kind) = job.workplace().filter(|_| made < most) else { continue };
            let takes: Vec<String> = kind.uses().iter().map(|(g, _)| good_name(*g).to_lowercase()).collect();
            let hint = format!("They get only what is left when {KEPT_DAYS} days' worth of grain and firewood is put by for people, and fruit only if there would be too little to eat without it");
            ui.colored_label(FAIR, format!("Too little {} for the {}: {made} a day, not {most}", takes.join(" or "), job_name(job).to_lowercase()))
                .on_hover_text(hint);
        }
        if self.town().alehouse_seats() > 0 && self.town().alehouse_guests() == 0 {
            ui.colored_label(FAIR, "The alehouse has nothing to pour").on_hover_text("It needs beer or cider in stock");
        }
        if let Some(days) = self.town().hunt_lasts() {
            let hint = "With fewer hunters the game grows back, fastest when half of it is left. Once it is gone it never does";
            ui.colored_label(POOR, format!("Overhunting: the game is gone in {days} days")).on_hover_text(hint);
        }
        if self.town().workers(Job::Priest) > 0 && self.town().seats() == 0 {
            ui.colored_label(FAIR, "The priest is still learning to read");
        }
        if self.town().workers(Job::Teacher) > 0 && self.town().teachers() == 0 {
            ui.colored_label(FAIR, "The teacher is still getting a high education").on_hover_text(format!("That takes {LEARNING_DAYS} days, one teacher at a time"));
        }
        if let Some(c) = order {
            self.order(c);
        }
    }

    /// Whether a kind of building is any good to this village: the player has come to it, the parcel
    /// has what it needs, and for a cider press there is fruit, from here or elsewhere.
    fn has_use_for(&self, k: BuildingKind) -> bool {
        let t = self.town();
        let fruit = || t.has(Resource::Fruit) || t.stock().get(Good::Fruit) > 0 || t.places(Job::CiderMaker) > Some(0);
        k.stage() <= t.stage() && k.needs().is_none_or(|r| t.has(r)) && (k != BuildingKind::CiderPress || fruit())
    }

    /// Why a kind of building could not be built anywhere in this village, apart from its cost.
    fn cannot_build(&self, kind: BuildingKind) -> Option<String> {
        let t = self.town();
        if kind == BuildingKind::Townhouse {
            return (t.rising() == 0).then(|| refusal(CommandError::NobodyRises));
        }
        if t.stage() < kind.stage() {
            return Some(refusal(CommandError::NotYet(kind.stage())));
        }
        if let Some(r) = kind.needs().filter(|r| !t.has(*r)) {
            return Some(refusal(CommandError::NoResource(r)));
        }
        let shore = !kind.by_water() || self.plots().iter().any(|p| p.site.by_water);
        (!shore).then(|| "No plot in this village is by water".into())
    }

    fn buildings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Build").strong());
            let has = Resource::ALL.into_iter().filter(|r| self.town().has(*r));
            let has = resource_names(has.fold(Resources::default(), Resources::and));
            let text = if has.is_empty() { "This parcel has no resources".into() } else { format!("This parcel has {has}") };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(text).weak().small())
                    .on_hover_text("Some buildings need a resource. Fish: any parcel by the sea has it. Hunt: any parcel with a large forest, until it is hunted out. Fruit: any parcel with warm summers. Stone: any parcel with hills. Iron: some parcels in the mountains");
            });
        });
        let mut pick = None;
        for tier in [false, true] {
            if tier {
                ui.label(egui::RichText::new("For townsfolk").weak().small());
            }
            ui.horizontal_wrapped(|ui| {
                for kind in BuildingKind::ALL.into_iter().filter(|k| (k.stage() > Stage::Peasants) == tier) {
                    let tool = Tool::Build(kind);
                    let why = self.cannot_build(kind);
                    let name = if kind == BuildingKind::Urban { "Urbanise" } else { building_name(kind) };
                    let b = egui::Button::selectable(self.tool == Some(tool), name);
                    let b = ui.add_enabled(why.is_none(), b).on_hover_text(building_hint(kind));
                    let why = format!("{}\n\n{}", why.unwrap_or_default(), building_hint(kind));
                    if b.on_disabled_hover_text(why).clicked() {
                        pick = Some(tool);
                    }
                }
            });
        }
        let why_not = self.county.can_found(self.here).err();
        let on = self.tool == Some(Tool::Found);
        let b = ui.horizontal(|ui| {
            let b = ui.add_enabled(on || why_not.is_none(), egui::Button::new("Found a new village").selected(on));
            if ui.selectable_label(self.tool == Some(Tool::Demolish), "Demolish").clicked() {
                pick = Some(Tool::Demolish);
            }
            b
        });
        let b = b.inner;
        let cost = founding_cost();
        let hint = format!("In a parcel next to this one. {cost} go there, and build a new life with 2 houses and no meat");
        let missing = why_not.map(cannot_found).unwrap_or_default();
        if b.on_hover_text(hint).on_disabled_hover_text(format!("{missing}.\nIt takes {cost}")).clicked() {
            pick = Some(Tool::Found);
        }
        if let Some(tool) = pick {
            let was = self.tool;
            self.put_tool_away();
            self.tool = (was != Some(tool)).then_some(tool);
        }
        let small = |ui: &mut egui::Ui, text: &str| ui.label(egui::RichText::new(text).weak().small());
        match self.tool {
            Some(Tool::Build(kind)) if kind.ground() == Ground::Field => small(ui, "Click a marked field. Esc: stop"),
            Some(Tool::Build(BuildingKind::Townhouse)) => small(ui, "Click a marked house to make it a townhouse. Esc: stop"),
            Some(Tool::Build(kind)) if kind.by_water() => small(ui, "Click a marked plot by water. Esc: stop"),
            Some(Tool::Build(_)) => small(ui, "Click a marked plot by a street. Esc: stop"),
            Some(Tool::Demolish) => small(ui, "Click a building to take it down. Esc: stop"),
            Some(Tool::Found) => match (&self.search.left, self.search.places.len()) {
                (Some(left), 0) if left.is_empty() && self.search.ratings.is_empty() => small(ui, "There is no free parcel next to this one. Esc: stop"),
                (Some(_), _) => small(ui, "Point at a place to see the village there would be, and click to found it. Green: room for one. Yellow: a tight fit. Red: hardly any. The rings are good places. Esc: stop"),
                _ => small(ui, "Looking round…"),
            },
            None => small(ui, "Pick a building, then a plot"),
        };
        ui.horizontal(|ui| {
            small(ui, "Building graphics are placeholders");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.checkbox(&mut self.labels, "Labels").on_hover_text("Names on the buildings. Without them, point at a building to see its name");
            });
        });
        let sites = self.town().buildings.iter().filter(|(_, b)| self.town().is_going_up(b)).count();
        if sites > 0 && self.town().workers(Job::Builder) == 0 {
            ui.colored_label(FAIR, "Nobody is building: pay for a builder, or pay them more");
        }
    }
}

/// The plots of a village, as the rules know them.
fn plots_of(v: &PlayedVillage, trees: impl Fn(DVec2) -> f64) -> Vec<sim::town::Plot> {
    // The sim has no fractions of a metre, and only distances matter to it.
    let plot = |s: &Site| {
        let at = (s.middle - v.hearth).round();
        sim::town::Plot {
            id: PlotId(s.parcel as u32),
            ground: if s.is_field { Ground::Field } else { Ground::Village },
            at: (at.x as i32, at.y as i32),
            trees: Permille::new((trees(s.middle).clamp(0.0, 1.0) * 1000.0).round() as u16),
            by_water: s.by_water,
            within: s.within.map(|f| PlotId(f as u32)),
        }
    };
    v.sites.iter().map(plot).collect()
}

/// What it takes to found a village, in words.
fn founding_cost() -> String {
    let goods = FOUNDING_GOODS.map(|(g, n)| format!("{n} {}", good_name(g).to_lowercase()));
    format!("{} and {FIRST_PEOPLE} idle people", goods.join(", "))
}

/// The names of resources, or nothing if there are none.
fn resource_names(has: Resources) -> String {
    let names = Resource::ALL.into_iter().filter(|r| has.has(*r)).map(|r| match r {
        Resource::Fish => "fish",
        Resource::Hunt => "hunt",
        Resource::Fruit => "fruit",
        Resource::Stone => "stone",
        Resource::Iron => "iron",
    });
    names.collect::<Vec<_>>().join(", ")
}

/// Draws a village that could be founded, or could not.
fn plan(painter: &egui::Painter, s: &Spot, can_be: bool, to_screen: impl Fn(DVec2) -> egui::Pos2) {
    let p = &s.place.plan;
    let on_screen = |line: &[DVec2]| line.iter().map(|q| to_screen(*q)).collect::<Vec<_>>();
    let of = |colour| if can_be { colour } else { POOR };
    for f in &p.fields {
        painter.add(egui::Shape::closed_line(on_screen(f), egui::Stroke::new(1.0, of(GOOD).gamma_multiply(0.7))));
    }
    for s in &p.streets {
        painter.add(egui::Shape::line(on_screen(s), egui::Stroke::new(3.0, egui::Color32::from_rgb(235, 220, 190))));
    }
    for (plot, by_water) in &p.plots {
        let colour = of(if *by_water { WATER } else { FREE });
        painter.add(egui::Shape::convex_polygon(on_screen(plot), colour.gamma_multiply(0.45), egui::Stroke::new(1.0, colour)));
    }
    painter.add(egui::Shape::convex_polygon(on_screen(&p.green), of(FAIR).gamma_multiply(0.7), egui::Stroke::new(1.5, of(FAIR))));
}

fn no_room(why: NoRoom) -> String {
    match why {
        NoRoom::Elsewhere => "Not in a parcel next door".into(),
        NoRoom::Water => "Too wet here".into(),
        NoRoom::Near => "Too near another village".into(),
        NoRoom::Cramped(plots, fields) => format!("Too cramped: {plots} of the {LEAST_PLOTS} plots and {fields} of the {LEAST_FIELDS} fields it takes"),
        NoRoom::Road => "There is a road in the way".into(),
        NoRoom::Unreached => "No road can get here".into(),
    }
}

fn cannot_found(why: FoundError) -> String {
    match why {
        FoundError::UnknownVillage => "There is no village to found it from".into(),
        FoundError::NotYours => "This village is not yours".into(),
        FoundError::TooFewIdle { needs } => format!("That takes {needs} idle people"),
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

/// A few words on the ground, dark behind so that they can be read on anything.
fn label(painter: &egui::Painter, at: egui::Pos2, text: String, colour: egui::Color32) {
    let galley = painter.layout_no_wrap(text, egui::FontId::proportional(12.0), colour);
    let at = egui::Align2::CENTER_CENTER.anchor_size(at, galley.size());
    painter.rect_filled(at.expand(3.0), 3.0, egui::Color32::from_black_alpha(150));
    painter.galley(at.min, galley, colour);
}

/// A village seen from far off: its name, and under it how many live there and how happy they are.
/// All of it is in `only` that colour, if there is one.
fn village_label(painter: &egui::Painter, at: egui::Pos2, name: &str, t: &Town, only: Option<egui::Color32>) {
    let title = only.unwrap_or(egui::Color32::WHITE);
    let name = painter.layout_no_wrap(name.to_string(), egui::FontId::proportional(18.0), title);
    let (text, colour) = if t.population() == 0 {
        ("Nobody lives here".to_string(), POOR)
    } else {
        let happy = t.happiness();
        (format!("{} people · {}% happy", t.population(), happy.get() / 10), mood_name(Mood::at(happy)).1)
    };
    let colour = only.unwrap_or(colour);
    let under = painter.layout_no_wrap(text, egui::FontId::proportional(13.0), colour);
    let size = egui::vec2(name.size().x.max(under.size().x), name.size().y + under.size().y);
    let all = egui::Align2::CENTER_CENTER.anchor_size(at, size);
    painter.rect_filled(all.expand2(egui::vec2(7.0, 4.0)), 4.0, egui::Color32::from_black_alpha(170));
    let left = |w: f32| all.center().x - w * 0.5;
    let below = all.top() + name.size().y;
    painter.galley(egui::pos2(left(name.size().x), all.top()), name, title);
    painter.galley(egui::pos2(left(under.size().x), below), under, colour);
}

/// How a building looks: what stands on its parcel, and how far it is built up.
/// PLACEHOLDER: all of these are what the renderer happens to have; the art comes later.
fn look(b: &Building, ruin: bool) -> ParcelState {
    let (purpose, full) = match b.kind {
        // Further on a cottage makes way for a tall tiled house, which is no peasant's.
        BuildingKind::House => (Purpose::Residential, 45),
        BuildingKind::Farm => (Purpose::Farmland, 100),
        BuildingKind::Orchard => (Purpose::Orchard, 100),
        BuildingKind::AnimalFarm => (Purpose::Pasture, 100),
        BuildingKind::WoodcuttersHut => (Purpose::Woodcutter, 100),
        BuildingKind::HuntsmansCabin => (Purpose::Huntsman, 100),
        BuildingKind::Fishery => (Purpose::Fishery, 100),
        BuildingKind::Church => (Purpose::Church, 100),
        BuildingKind::TradingPost => (Purpose::Market, 100),
        // At its lowest it is the cottage that it is made out of.
        BuildingKind::Townhouse => (Purpose::Townhouse, 100),
        BuildingKind::Quarry => (Purpose::Quarry, 100),
        BuildingKind::Brewery => (Purpose::Brewery, 100),
        BuildingKind::Alehouse => (Purpose::Alehouse, 100),
        BuildingKind::Workshop => (Purpose::Workshop, 100),
        BuildingKind::IronMine => (Purpose::Mine, 100),
        BuildingKind::Blacksmith => (Purpose::Blacksmith, 100),
        BuildingKind::Schoolhouse => (Purpose::Schoolhouse, 100),
        BuildingKind::CiderPress => (Purpose::CiderPress, 100),
        BuildingKind::Urban => (Purpose::Urban, 100),
    };
    // A plot is pegged out as soon as it is taken.
    let level = 1 + b.progress().of(full - 1);
    ParcelState { condition: if ruin { RUIN } else { 100 }, ..ParcelState::sound(purpose, level as u8) }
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
        BuildingKind::Fishery => "Fishery",
        BuildingKind::Church => "Church",
        BuildingKind::TradingPost => "Trading post",
        BuildingKind::Townhouse => "Townhouse",
        BuildingKind::Quarry => "Quarry",
        BuildingKind::Brewery => "Brewery",
        BuildingKind::Alehouse => "Alehouse",
        BuildingKind::Workshop => "Workshop",
        BuildingKind::IronMine => "Iron mine",
        BuildingKind::Blacksmith => "Blacksmith",
        BuildingKind::Schoolhouse => "Schoolhouse",
        BuildingKind::CiderPress => "Cider press",
        BuildingKind::Urban => "Urbanised field",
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
        BuildingKind::TradingPost => "One serves the whole village, and can send goods to others; needs no staff".to_string(),
        _ => {
            let (job, n) = k.places().map_or(("", 0), |(job, n)| (job_name(job), n));
            let most = match k {
                BuildingKind::WoodcuttersHut => ", less where there are fewer trees".to_string(),
                BuildingKind::HuntsmansCabin => ", a tenth less for each building near it. Hunted too hard, the game is gone for good".to_string(),
                BuildingKind::Fishery => ". Only in parcels by the sea, on a plot by a river or the shore".to_string(),
                BuildingKind::Orchard => {
                    let too = k.makes_too().map_or(String::new(), |(g, n)| format!(", and {n} {}", good_name(g).to_lowercase()));
                    format!("{too}. Only in parcels with warm summers")
                }
                BuildingKind::Farm => ". Twice that with tools, of which it wears out one a day".to_string(),
                BuildingKind::Quarry => ". Twice that with tools, of which it wears out one a day. Only in parcels with hills".to_string(),
                BuildingKind::IronMine => ". Only in some parcels in the mountains".to_string(),
                BuildingKind::CiderPress => format!(". {CIDER_PER_FRUIT} take a fruit"),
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
        Good::Beer => "Beer",
        Good::Cider => "Cider",
        Good::Stone => "Stone",
        Good::Iron => "Iron",
        Good::Tools => "Tools",
        Good::Crafts => "Crafts",
    }
}

fn mood_name(m: Mood) -> (&'static str, egui::Color32) {
    match m {
        Mood::Happy => ("Happy", GOOD),
        Mood::Content => ("Content", GOOD),
        Mood::Unhappy => ("Unhappy", FAIR),
        Mood::Rebellious => ("Rebellious", POOR),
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
        Need::Warmth => format!("One wood a day for every home of {}; people without work gather their own. If there is too little, townsfolk get theirs first", class.share_a_home()),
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

fn refusal(why: CommandError) -> String {
    match why {
        CommandError::UnknownPlot(_) => "Nothing can be built there".into(),
        CommandError::PlotTaken(_) => "Something already stands there".into(),
        CommandError::WrongGround(Ground::Field) => "That needs a field outside the village".into(),
        CommandError::WrongGround(Ground::Village) => "That needs a plot by a street".into(),
        CommandError::NoResource(Resource::Fish) => "That needs fish: only parcels by the sea have it".into(),
        CommandError::NoResource(Resource::Hunt) => "There is nothing to hunt here: only parcels with a large forest have game, until it is hunted out".into(),
        CommandError::NoResource(Resource::Fruit) => "Fruit trees do not do well here: only parcels with warm summers have them".into(),
        CommandError::NoResource(Resource::Stone) => "There is no stone here: only parcels with hills have it".into(),
        CommandError::NoResource(Resource::Iron) => "There is no iron here: only some parcels in the mountains have it".into(),
        CommandError::NotEnoughStone { needs } => format!("That takes {needs} stone"),
        CommandError::NotYet(_) => "That takes townsfolk: turn a house into a townhouse first".into(),
        CommandError::NoHouse(_) => "A townhouse is made out of a finished house".into(),
        CommandError::NobodyRises => "No peasant here is happy and can read, to live in it. Churches and schoolhouses teach".into(),
        CommandError::NotByWater => "That needs a plot by water: a river, a lake or the sea".into(),
        CommandError::NotUrban(_) => "That takes an urbanised field".into(),
        CommandError::NoSmallPlots(_) => "There is no room for a lane with plots in that field".into(),
        CommandError::SmallPlotsTaken(_) => "Take down everything on its small plots first".into(),
        CommandError::NothingThere(_) => "There is nothing there to take down".into(),
        CommandError::NoPlaces { job, places } => {
            format!("There are only {places} places for {}", job_name(job).to_lowercase())
        }
        CommandError::NotEnoughWood { needs } => format!("That takes {needs} wood"),
        CommandError::NoFieldLeft => "There is no field left for another farm".into(),
    }
}

#[cfg(test)]
mod tests {

    use crate::cdlod::settlement::Plan;
    use super::*;

    /// Six plots in a row, then three fields behind them.
    fn villages() -> (PlayedVillage, PlayedVillage) {
        let site = |parcel: usize| {
            let is_field = parcel > 6;
            let c = DVec2::new(parcel as f64 * 20.0, if is_field { 100.0 } else { 0.0 });
            let corners = [(-8.0, -8.0), (8.0, -8.0), (8.0, 8.0), (-8.0, 8.0)];
            Site { parcel, is_field, within: None, middle: c, by_water: false, outline: corners.map(|(x, y)| c + DVec2::new(x, y)).to_vec() }
        };
        let village = |settlement| PlayedVillage { settlement, hearth: DVec2::ZERO, parcel: None, sites: (1..10).map(site).collect() };
        (village(0), village(4))
    }

    fn play() -> TownPlay {
        TownPlay::new(1, villages().0, Resources::default(), |_| 1.0)
    }

    /// Two villages: the second founded from the first, 1500 m from it.
    fn play_two() -> TownPlay {
        let mut p = play();
        p.county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 16, Stock::new(640, 480, 160));
        let road = vec![DVec2::ZERO, DVec2::new(1_000.0, 0.0), DVec2::new(1_000.0, 500.0)];
        p.founded(1, villages().1, road, Resources::default(), |_| 1.0);
        assert_eq!((p.here, p.villages.len()), (1, 2), "it goes to the new one");
        p.go_to(0);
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
        (0..100).for_each(|_| p.advance(0.1));
        assert!((4..=5).contains(&p.town().tick), "{} days in 10 s", p.town().tick);
        let was = p.town().tick;
        p.speed = 1;
        (0..100).for_each(|_| p.advance(0.1));
        assert!((14..=15).contains(&(p.town().tick - was)));
        let was = p.town().tick;
        p.advance(1000.0);
        assert!(p.town().tick - was <= u64::from(MOST_DAYS) + 1, "a long stall is not made up for");
    }

    #[test]
    fn a_click_builds_and_the_picture_follows() {
        let mut p = play();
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

    /// Everything the panel says.
    fn read_panel(p: &mut TownPlay) -> String {
        fn words(s: &egui::Shape, out: &mut String) {
            match s {
                egui::Shape::Text(t) => {
                    out.push_str(t.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(all) => all.iter().for_each(|s| words(s, out)),
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 3_000.0));
        let input = || egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        // A grid does not show until it has been measured.
        let _ = ctx.run_ui(input(), |ui| _ = p.panel(ui));
        let shown = ctx.run_ui(input(), |ui| _ = p.panel(ui));
        let mut out = String::new();
        shown.shapes.iter().for_each(|s| words(&s.shape, &mut out));
        out
    }

    #[test]
    fn a_click_makes_a_house_a_townhouse_and_opens_the_tier() {
        let mut p = play_hopeful(3);
        p.changes();
        let shut = read_panel(&mut p);
        assert!(shut.contains("3 peasants are ready to become townsfolk"), "{shut}");
        assert!(!shut.contains("Brewers") && !shut.contains("Smiths"), "{shut}");
        assert!(p.cannot_build(BuildingKind::Brewery).is_some());
        assert_eq!(p.cannot_build(BuildingKind::Townhouse), None);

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
        let open = read_panel(&mut p);
        for what in ["3 townsfolk", "Brewers", "Bartenders", "Smiths", "Teachers", "Schoolhouse", "Crafts (want)", "Tools", "Iron mine"] {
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

    #[test]
    fn a_peasant_village_is_shown_as_it_was() {
        let mut p = play();
        let text = read_panel(&mut p);
        assert!(text.contains("8 peasants · 8 beds"), "{text}");
        for not in ["8 townsfolk", "Crafts", "Tools", "Diggers", "ready to become"] {
            assert!(!text.contains(not), "{not} in {text}");
        }
        assert_eq!(text.matches("Happiness").count(), 1);
    }

    #[test]
    fn the_panel_tells_of_money_and_salaries_are_the_same_everywhere() {
        let mut p = play_two();
        let text = read_panel(&mut p);
        for what in ["Treasury · 500 coins", "auto", "Savings tax, peasants", "they have 20.00 each", "Market", "4.00"] {
            assert!(text.contains(what), "{what} in {text}");
        }
        assert!(!text.contains("Savings tax, townsfolk") && !text.contains("cannot pay"), "{text}");
        p.order(Command::SetSalary { job: Job::Builder, pay: 115 });
        assert_eq!([0, 1].map(|k| p.county.towns[k].salary(Job::Builder)), [115, 115]);
        assert_eq!([0, 1].map(|k| p.county.towns[k].is_auto_pay(Job::Builder)), [false, false]);
        p.order(Command::SetPosts { job: Job::Builder, count: 3 });
        let text = read_panel(&mut p);
        assert!(text.contains("No more builders: they get 1.15, and want 1.25"), "{text}");
        p.order(Command::SetAutoSalary { job: Job::Builder });
        assert_eq!([0, 1].map(|k| p.county.towns[k].salary(Job::Builder)), [400, 400]);
        assert!(salary_hint(Job::Smith, [0; 2]).contains("Townsfolk do it for 2.75 or more, 3.25"));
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
        let way = p.way(0, 1);
        assert_eq!(along(&way, 0.0), DVec2::ZERO);
        assert_eq!(along(&way, 0.5), DVec2::new(750.0, 0.0));
        assert_eq!(along(&way, 1.0), DVec2::new(1_000.0, 500.0));
        assert_eq!(along(&p.way(1, 0), 0.0), DVec2::new(1_000.0, 500.0));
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
        for _ in 0..200 {
            p.advance(0.1);
            shares.push(p.merchants()[0].share);
        }
        assert!(shares.iter().any(|s| *s > 0.0 && *s < 1.0), "it never left");
        // Never back along a way, but for the start of the next.
        assert!(shares.windows(2).all(|s| s[1] >= s[0] || s[0] == 1.0), "{shares:?}");
        assert_eq!(list(&Stock::new(3, 40, 0)), "40 wood, 3 grain");
    }

    #[test]
    fn a_place_for_a_new_village_is_looked_for_and_chosen() {
        let mut p = play();
        assert_eq!(p.wants_parcels(), None);
        p.tool = Some(Tool::Found);
        assert_eq!(p.wants_parcels(), Some(0));
        p.look_in(vec![(5, DVec2::ZERO), (6, DVec2::ONE)], vec![(DVec2::new(1_050.0, 0.0), Lies::Well), (DVec2::new(1_950.0, 0.0), Lies::Badly)]);
        assert_eq!(p.wants_parcels(), None, "once is enough");
        assert_eq!(p.next_parcel().map(|n| n.1.0), Some(6));
        let place = VillagePlace {
            hearth: DVec2::new(1_000.0, 0.0),
            parcel: Some(6),
            plan: Plan { green: Vec::new(), streets: Vec::new(), plots: Vec::new(), fields: Vec::new() },
            road_m: Some(900.0),
            by_stream: false,
            by_water: 1,
        };
        let spot = Spot { place, has: Resources::default().and(Resource::Fish), wooded: 0.9 };
        assert_eq!(spot.name(), "In the woods · fish");
        p.add_spot(spot);
        assert_eq!(p.next_parcel().map(|n| n.1.0), Some(6), "there may be more in it");
        p.parcel_done();
        assert_eq!(p.next_parcel().map(|n| n.1.0), Some(5));
        p.point_at(Some(DVec2::new(1_050.0, 0.0)));
        p.click();
        assert_eq!(p.chosen_place(), None);
        assert!(p.refusal.is_some(), "all eight would go");
        p.county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 9, Stock::new(320, 240, 0));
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
            let plan = Plan { green: Vec::new(), streets: Vec::new(), plots: Vec::new(), fields: Vec::new() };
            let place = VillagePlace { hearth: at, parcel: Some(5), plan, road_m, by_stream: false, by_water: 0 };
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
        assert!(read_panel(&mut p).contains("Treasury"));
        let pay = [0, 1].map(|k| p.county.towns[k].salary(Job::Builder));
        p.order(Command::SetSalary { job: Job::Builder, pay: 400 });
        assert_eq!([0, 1].map(|k| p.county.towns[k].salary(Job::Builder)), [400, pay[1]]);
        p.go_to(1);
        let posts = p.town().posts(Job::Farmer);
        p.order(Command::SetPosts { job: Job::Farmer, count: posts + 1 });
        assert_eq!(p.town().posts(Job::Farmer), posts);
        let text = read_panel(&mut p);
        assert!(text.contains("Millbrook (NPC)") && text.contains("Your neighbour") && text.contains("Happiness") && text.contains("Grain"), "{text}");
        for ours in ["Treasury", "Jobs", "Found a new village", "Send to"] {
            assert!(!text.contains(ours), "{ours}");
        }
        p.order(Command::SetSubsidy { job: Job::Priest, on: true });
        assert_eq!([0, 1].map(|k| p.county.towns[k].is_subsidised(Job::Priest)), [true, false]);
        // Nor is there word of it when only the neighbour is left.
        for (_, g) in p.county.towns[0].groups.iter_mut() {
            g.amount = 0;
        }
        assert!(read_panel(&mut p).contains("Everybody has left. End the demo"));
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
        p.founded(1, PlayedVillage { settlement: 7, ..villages().1 }, road, Resources::default(), |_| 1.0);
        assert_eq!((p.here, p.villages.len(), p.refusal.as_deref()), (2, 3, None));
        assert_eq!(p.county.way(0, 2), Some((vec![0, 1, 2], 1_900)));
        assert_eq!(p.way(0, 2).len(), 5);
        assert_eq!(p.town().population(), FIRST_PEOPLE);
    }
}
