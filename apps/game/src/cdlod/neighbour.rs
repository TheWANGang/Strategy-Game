//! New villages for the game (town.rs), one to a parcel, in the parcels next to one there is, and
//! the roads between them. The world's own villages lie a region apart, too far to look after
//! more than one.

use glam::DVec2;

use crate::world::World;

use super::ScaleConfig;
use super::river_sdf::RiverSegment;
use super::roads::{self, Road};
use super::settlement::{self, Settlement};
use super::hearth_site;

/// How far from other villages to look (m): nearer by than the first of these they would run into
/// each other. Where that finds no room, further off may.
const APART_M: [f64; 3] = [900.0, 1_250.0, 1_600.0];
/// Not to run into a village that is still to come (m).
pub(super) const CLEAR_M: f64 = APART_M[1];
/// How many places are tried for each of those: some have no room for a village on their slopes.
const TRIES: usize = 3;
/// No longer a road than this (m).
pub const MOST_ROAD_M: f64 = 9_000.0;
/// Places for new villages are at least this far apart (m).
const SPOTS_M: f64 = 350.0;

/// The sorts of place looked for in each parcel.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Stream,
    Open,
    Woods,
}

const SORTS: [Sort; 3] = [Sort::Stream, Sort::Open, Sort::Woods];

impl Sort {
    /// The pulls to water and to woods of people who settle there.
    fn pulls(self) -> (f64, f32) {
        match self {
            Self::Stream => (1.0, 0.0),
            Self::Open => (0.0, -8.0),
            Self::Woods => (0.0, 4.0),
        }
    }

    /// Whether a place is of this sort. The best there is in a parcel may not be.
    fn is_at(self, on: &Ground, at: DVec2) -> bool {
        let (stream, trees) = (by_stream(on.rivers, at), wooded(on.world, on.scale.cell_m, at));
        match self {
            Self::Stream => stream,
            // Few places are bare: this is where the woods are thin.
            Self::Open => !stream && trees <= 0.65,
            Self::Woods => !stream && trees >= 0.75,
        }
    }
}

/// How much of the land within a few cells is under trees, 0 to 1.
fn wooded(world: &World, cell_m: f64, at: DVec2) -> f64 {
    let t = &world.terrain;
    let c = (at / cell_m).floor();
    let cells = (-2..=2).flat_map(|y| (-2..=2).map(move |x| (x, y)));
    let near = cells.filter_map(|(x, y)| t.index(c.x as i64 + x, c.y as i64 + y));
    let (sum, n) = near.fold((0.0, 0.0), |(sum, n), i| (sum + f64::from(t.canopy[i]) / 255.0, n + 1.0));
    sum / f64::max(n, 1.0)
}

/// A hearth no further than this (m) from a stream's middle is by it.
const BY_STREAM_M: f64 = 80.0;
/// Fewer plots or fields than these are no village to play.
pub const LEAST_PLOTS: usize = 14;
pub const LEAST_FIELDS: usize = 6;

/// The parcel a place lies in.
pub fn parcel_at(world: &World, cell_m: f64, at: DVec2) -> Option<u32> {
    let c = (at / cell_m).floor();
    world.terrain.index(c.x as i64, c.y as i64).map(|i| world.terrain.parcel_id[i])
}

/// The land parcels that border on `parcel`, in id order.
fn round_about(world: &World, parcel: u32) -> Vec<u32> {
    let beside = world.manifest.parcel_edges.iter().filter_map(|e| match (e.a == parcel, e.b == parcel) {
        (true, false) => Some(e.b),
        (false, true) => Some(e.a),
        _ => None,
    });
    let land = |id: &u32| world.manifest.parcels.iter().any(|p| p.id == *id && !p.water);
    let mut out: Vec<u32> = beside.filter(land).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Each of `parcels` (in id order) with its middle, in cells.
fn middles(world: &World, parcels: &[u32]) -> Vec<(u32, DVec2)> {
    let mut sums = vec![(DVec2::ZERO, 0.0); parcels.len()];
    let t = &world.terrain;
    for (i, id) in t.parcel_id.iter().enumerate() {
        if let Ok(k) = parcels.binary_search(id) {
            sums[k].0 += DVec2::new((i % t.width) as f64 + 0.5, (i / t.width) as f64 + 0.5);
            sums[k].1 += 1.0;
        }
    }
    parcels.iter().zip(sums).filter(|(_, s)| s.1 > 0.0).map(|(id, s)| (*id, s.0 / s.1)).collect()
}

/// A village that could be founded, laid out and with its road, but not there yet.
pub struct Offer {
    pub settlement: Settlement,
    /// From the village it would be founded from, to it.
    pub road: Road,
    /// The streets of the two that the road joins.
    pub streets: [usize; 2],
}

/// Whether a place lies by a stream.
pub fn by_stream(rivers: &[RiverSegment], at: DVec2) -> bool {
    settlement::nearest_stream_m(rivers, at) <= BY_STREAM_M
}

/// The best place of one sort (`SORTS`) in a parcel that is far enough from other villages and
/// from the places found so far.
fn site(on: &Ground, towns: &[Settlement], look: &Look, apart_m: f64) -> Option<DVec2> {
    let cell_m = on.scale.cell_m;
    let (parcel, middle) = look.parcel;
    let (pull, woods) = SORTS.get(look.sort)?.pulls();
    let good = |at: DVec2| {
        parcel_at(on.world, cell_m, at) == Some(parcel)
            && towns.iter().all(|t| t.hearth.distance(at) >= apart_m)
            && on.found.iter().chain(&look.vain).all(|f| f.distance(at) >= SPOTS_M)
    };
    let cell = |x: i64, y: i64| good(DVec2::new(x as f64 + 0.5, y as f64 + 0.5) * cell_m);
    let at = hearth_site(on.world, on.scale, on.rivers, middle.x as i64, middle.y as i64, pull, woods, cell);
    Some(DVec2::new(at.x, at.z)).filter(|at| good(*at))
}

/// The parcels that a village could be founded in from `from`: those that border on its own and
/// have no village yet. Each comes with its middle, in cells.
pub fn next_door(world: &World, cell_m: f64, towns: &[Settlement], from: usize) -> Vec<(u32, DVec2)> {
    let parcel = |t: &Settlement| parcel_at(world, cell_m, t.hearth);
    let Some(own) = towns.get(from).and_then(parcel) else { return Vec::new() };
    let mut free = round_about(world, own);
    free.retain(|p| !towns.iter().any(|t| parcel(t) == Some(*p)));
    middles(world, &free)
}

/// The settlement that lies in a parcel, and those in the parcels that border on it.
pub fn settlements_by(world: &World, cell_m: f64, towns: &[Settlement], parcel: u32) -> (Option<usize>, Vec<usize>) {
    let about = round_about(world, parcel);
    let lies = |t: &Settlement| parcel_at(world, cell_m, t.hearth);
    let own = towns.iter().position(|t| lies(t) == Some(parcel));
    let beside = towns.iter().enumerate().filter(|(_, t)| lies(t).is_some_and(|p| about.contains(&p)));
    (own, beside.map(|b| b.0).collect())
}

/// How well a village would lie at a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lies {
    /// There is hardly room, on steep or wet ground, or another village is too near.
    Badly,
    /// It would be a small one, or its fields may run into another's.
    Tightly,
    Well,
}

/// How a village would lie at each cell of some parcels: a guess from how much of the ground round
/// about is dry and level, for the player to see where to try.
pub fn ratings(world: &World, cell_m: f64, towns: &[Settlement], parcels: &[(u32, DVec2)]) -> Vec<(DVec2, Lies)> {
    const EASY: f32 = 0.15;
    let t = &world.terrain;
    let step = cell_m as f32 * 2.0;
    let least = t.sea_level_m + settlement::BUILD_M as f32;
    let height = |x: i64, y: i64| t.index(x, y).filter(|i| !settlement::open_water(t, *i) && t.elevation_m[*i] > least).map(|i| t.elevation_m[i]);
    let easy = |x: i64, y: i64| {
        let (Some(a), Some(b), Some(c), Some(d)) = (height(x - 1, y), height(x + 1, y), height(x, y - 1), height(x, y + 1)) else { return false };
        height(x, y).is_some() && ((b - a) / step).hypot((d - c) / step) < EASY
    };
    let share = |x: i64, y: i64, r: i64| {
        let near = (-r..=r).flat_map(|b| (-r..=r).map(move |a| (x + a, y + b)));
        near.filter(|(x, y)| easy(*x, *y)).count() as f64 / ((2 * r + 1) * (2 * r + 1)) as f64
    };
    let cell = |i: usize| ((i % t.width) as i64, (i / t.width) as i64);
    let ours = (0..t.parcel_id.len()).filter(|i| parcels.iter().any(|p| p.0 == t.parcel_id[*i]) && !settlement::open_water(t, *i));
    ours.map(|i| {
        let (x, y) = cell(i);
        let at = DVec2::new(x as f64 + 0.5, y as f64 + 0.5) * cell_m;
        let near = towns.iter().map(|t| t.hearth.distance(at)).fold(f64::INFINITY, f64::min);
        let room = (share(x, y, 3) + share(x, y, 1)) * 0.5;
        // From trying 170 places: 9 in 10 have room for a village where it is over 0.6, and
        // 1 in 15 where it is under 0.35.
        (at, if near < APART_M[0] || room < 0.35 { Lies::Badly } else if near < APART_M[1] || room < 0.6 { Lies::Tightly } else { Lies::Well })
    })
    .collect()
}

/// Why there can be no village at a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "ui"), allow(dead_code))]
pub enum NoRoom {
    /// It is in none of the parcels next door that are free.
    Elsewhere,
    Water,
    /// There is another village too near.
    Near,
    /// There would be only so many plots and fields.
    Cramped(usize, usize),
    /// The land of the village would lie over a road.
    Road,
    /// No road can get there, nor a boat from the dock, if there is one.
    Unreached,
}

/// The village there would be with its hearth at `at`, in one of `parcels`, whatever sort of place
/// it is. What there is of it comes with why it cannot be founded.
pub fn lay_at(on: &Ground, towns: &[Settlement], parcels: &[u32], at: DVec2) -> (Option<Box<Settlement>>, Option<NoRoom>) {
    let cell_m = on.scale.cell_m;
    let free = |at: DVec2| parcel_at(on.world, cell_m, at).is_some_and(|p| parcels.contains(&p));
    if !free(at) {
        return (None, Some(NoRoom::Elsewhere));
    }
    let Some(hearth) = settlement::stand_back(on.world, cell_m, on.rivers, at).filter(|h| free(*h)) else {
        return (None, Some(NoRoom::Water));
    };
    if towns.iter().any(|t| t.hearth.distance(hearth) < APART_M[0]) {
        return (None, Some(NoRoom::Near));
    }
    let st = settlement::layout(on.world, cell_m, on.rivers, hearth, settlement::hash_at(hearth));
    let why = no_room(on, towns, &st);
    (Some(Box::new(st)), why)
}

/// Whether anything is in the way of a village as it is laid out.
fn no_room(on: &Ground, towns: &[Settlement], st: &Settlement) -> Option<NoRoom> {
    let (plots, fields) = st.room();
    if plots < LEAST_PLOTS || fields < LEAST_FIELDS {
        Some(NoRoom::Cramped(plots, fields))
    } else if on.kept.iter().any(|r| r.points.iter().any(|p| st.covers(*p))) {
        Some(NoRoom::Road)
    } else if towns.iter().any(|t| t.meets(st)) {
        Some(NoRoom::Near)
    } else {
        None
    }
}

/// With the road to it from the village `from`, if there can be one. `towns` is left as it was.
pub fn with_road(on: &Ground, towns: &mut Vec<Settlement>, from: usize, st: Settlement) -> Result<Offer, Box<Settlement>> {
    let map = roads::Map::new(on.world, on.scale.cell_m, on.rivers);
    // It is there only while the road is looked for.
    towns.push(st);
    let road = map.road(towns, [from, towns.len() - 1]);
    let settlement = towns.pop().expect("just put there");
    match road.filter(|(r, _)| r.length() <= MOST_ROAD_M) {
        Some((road, streets)) => Ok(Offer { settlement, road, streets }),
        None => Err(Box::new(settlement)),
    }
}

/// How far round the villages and parcels to look for streams (m): a road may go some way about.
const STREAMS_M: f64 = 4_000.0;

/// The rivers that matter to villages founded from `home` in these parcels. There are far more in
/// the world, and every step of the search goes through all it is given.
pub fn rivers_near(rivers: &[RiverSegment], cell_m: f64, home: DVec2, parcels: &[(u32, DVec2)]) -> Vec<RiverSegment> {
    let middles = || parcels.iter().map(|p| p.1 * cell_m);
    let lo = middles().fold(home, DVec2::min) - STREAMS_M;
    let hi = middles().fold(home, DVec2::max) + STREAMS_M;
    let near = |p: [f32; 2]| {
        let p = DVec2::new(f64::from(p[0]), f64::from(p[1]));
        p.cmpge(lo).all() && p.cmple(hi).all()
    };
    rivers.iter().filter(|r| near(r.p0) || near(r.p1)).copied().collect()
}

/// The search for places in one parcel, in steps short enough for one to a frame.
pub struct Look {
    parcel: (u32, DVec2),
    /// Which of `SORTS` is looked for, and how many tries have been made for it.
    sort: usize,
    tried: usize,
    /// There is a place here already.
    has_one: bool,
    /// The places looked at in vain.
    vain: Vec<DVec2>,
    next: Next,
}

enum Next {
    Site,
    Layout(DVec2),
    Road(Box<Settlement>),
}

/// What a step of the search came to.
pub enum Step {
    More,
    /// A place; there may be more.
    Found(Box<Offer>),
    /// There is no other.
    Done,
}

/// What the search needs to know of the world.
pub struct Ground<'a> {
    pub world: &'a World,
    pub scale: &'a ScaleConfig,
    /// As from `rivers_near`.
    pub rivers: &'a [RiverSegment],
    /// Roads that a new village must keep clear of.
    pub kept: &'a [&'a Road],
    /// The places found so far, in any parcel.
    pub found: &'a [DVec2],
}

impl Look {
    pub fn new(parcel: (u32, DVec2)) -> Self {
        Self { parcel, sort: 0, tried: 0, has_one: false, vain: Vec::new(), next: Next::Site }
    }

    pub fn parcel(&self) -> u32 {
        self.parcel.0
    }

    /// On to the next sort of place.
    fn next_sort(&mut self) {
        (self.sort, self.tried, self.next) = (self.sort + 1, 0, Next::Site);
        self.vain.clear();
    }

    /// Goes on looking for the villages that could be founded in the parcel from `from`, clear of
    /// all others, with a road between the two. `towns` is left as it was.
    pub fn step(&mut self, on: &Ground, towns: &mut Vec<Settlement>, from: usize) -> Step {
        let Ground { world, scale, rivers, .. } = *on;
        match std::mem::replace(&mut self.next, Next::Site) {
            Next::Site => {
                if self.sort >= SORTS.len() {
                    return Step::Done;
                }
                let site = APART_M.get(self.tried / TRIES).and_then(|apart_m| site(on, towns, self, *apart_m));
                self.tried += 1;
                let Some(hearth) = site else {
                    self.next_sort();
                    return Step::More;
                };
                // Better any place than none, but no two that are alike.
                let any_does = self.sort + 1 == SORTS.len() && !self.has_one;
                if !any_does && !SORTS[self.sort].is_at(on, hearth) {
                    self.next_sort();
                    return Step::More;
                }
                // It is in vain unless something comes of it.
                self.vain.push(hearth);
                self.next = Next::Layout(hearth);
            }
            Next::Layout(hearth) => {
                let st = settlement::layout(world, scale.cell_m, rivers, hearth, settlement::hash_at(hearth));
                if no_room(on, towns, &st).is_none() {
                    self.next = Next::Road(Box::new(st));
                }
            }
            Next::Road(st) => {
                if let Ok(offer) = with_road(on, towns, from, *st) {
                    self.has_one = true;
                    self.next_sort();
                    return Step::Found(Box::new(offer));
                }
            }
        }
        Step::More
    }
}

#[cfg(test)]
mod tests {
    use super::super::river_sdf::extract_river_network;
    use super::super::settlement::tests::towns_of;
    use super::*;

    #[test]
    fn villages_can_be_founded_next_door_in_world_42() {
        found_three(42);
    }

    #[test]
    fn villages_can_be_founded_next_door_in_world_7() {
        found_three(7);
    }

    #[test]
    fn villages_can_be_founded_next_door_in_world_1() {
        found_three(1);
    }

    /// Founds one from the first village, then one from that, and so on.
    fn found_three(seed: u64) {
        let scale = ScaleConfig::default();
        let world = crate::world::generate("continents", seed, 6, 1, &crate::world::Shape::default()).unwrap();
        let (rivers, ..) = extract_river_network(&world, &scale, 65_536);
        let mut towns = towns_of(&world, &scale, &rivers);
        let mut roads: Vec<Road> = Vec::new();
        let mut from = 0;
        for step in 0..3 {
            let n = towns.len();
            let kept: Vec<&Road> = roads.iter().collect();
            let parcels = next_door(&world, scale.cell_m, &towns, from);
            let near = rivers_near(&rivers, scale.cell_m, towns[from].hearth, &parcels);
            assert!(near.len() < rivers.len());
            let mut look = |rivers: &[RiverSegment]| -> Vec<Offer> {
                let mut all: Vec<Offer> = Vec::new();
                for p in &parcels {
                    let mut look = Look::new(*p);
                    loop {
                        let found: Vec<DVec2> = all.iter().map(|o| o.settlement.hearth).collect();
                        let ground = Ground { world: &world, scale: &scale, rivers, kept: &kept, found: &found };
                        match look.step(&ground, &mut towns, from) {
                            Step::More => {}
                            Step::Done => break,
                            Step::Found(o) => all.push(*o),
                        }
                    }
                }
                all
            };
            let places = |all: &[Offer]| all.iter().map(|o| (o.settlement.hearth, o.road.points.clone())).collect::<Vec<_>>();
            let mut all = look(&near);
            if step == 0 {
                assert!(places(&all) == places(&look(&rivers)), "{seed}: rivers further off matter");
            }
            assert_eq!(towns.len(), n, "offers leave the villages as they were");
            assert!(step > 0 || !all.is_empty(), "{seed}: nowhere to go from the first");
            if all.is_empty() {
                break;
            }
            // The player may try the same places, or any other.
            let on = Ground { world: &world, scale: &scale, rivers: &near, kept: &kept, found: &[] };
            let ids: Vec<u32> = parcels.iter().map(|p| p.0).collect();
            let hearth = all[0].settlement.hearth;
            let (st, why) = lay_at(&on, &towns, &ids, hearth);
            assert_eq!(why, None, "{seed}: a place that was found");
            assert!(st.is_some_and(|st| with_road(&on, &mut towns, from, *st).is_ok()), "{seed}: no road to it");
            assert_eq!(lay_at(&on, &towns, &ids, towns[from].hearth).1, Some(NoRoom::Elsewhere));
            assert_eq!(towns.len(), n);
            let rated = ratings(&world, scale.cell_m, &towns, &parcels);
            let good = rated.iter().filter(|r| r.1 == Lies::Well).count();
            assert!(good > 0 && good < rated.len(), "{seed}: {good} of {} cells are good", rated.len());
            let parcel = |t: &Settlement| parcel_at(&world, scale.cell_m, t.hearth).unwrap();
            let beside = round_about(&world, parcel(&towns[from]));
            for (k, o) in all.iter().enumerate() {
                let near = |other: &Offer| other.settlement.hearth.distance(o.settlement.hearth) < SPOTS_M;
                assert!(!all[..k].iter().any(near), "{seed}: two places in one");
                let p = parcel(&o.settlement);
                assert!(beside.contains(&p), "{seed}: not next door");
                assert!(towns.iter().all(|t| parcel(t) != p), "{seed}: that parcel has a village");
                assert_eq!(o.road.towns, [from, n]);
            }
            let o = all.swap_remove(0);
            // A saved game has only the hearth and this, and knows nothing of which rivers are near.
            let again = settlement::layout(&world, scale.cell_m, &rivers, hearth, settlement::hash_at(hearth));
            assert!(again == o.settlement, "{seed}: laid out differently a second time");
            let plan = serde_json::to_string(&o.road.plan(o.streets)).unwrap();
            let plan: roads::RoadPlan = serde_json::from_str(&plan).unwrap();
            assert!(plan.joins([&towns[from], &again]) && !plan.joins([&again, &towns[from]]));
            assert!(Road::again(&plan, [from, n]) == o.road, "{seed}: another road");
            let ends = [o.road.points[0], o.road.points[o.road.points.len() - 1]];
            towns.push(o.settlement);
            for (k, street) in [from, n].into_iter().zip(o.streets) {
                towns[k].open_street(street);
            }
            for (k, end) in [from, n].into_iter().zip(ends) {
                towns[k].clear_for_game();
                towns[k].show_ways_out(true);
                towns[k].settle();
                let worn = towns[k].streets().iter().any(|s| s.points[s.walked()].distance(end) < 1.0);
                assert!(worn, "{seed}: the road ends at no street");
            }
            roads.push(o.road);
            from = n;
        }
    }
}
