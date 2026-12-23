//! New villages for the demo (town.rs), one to a parcel, in the parcels next to one there is, and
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
/// No longer a road than this (m).
const MOST_ROAD_M: f64 = 9_000.0;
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
const LEAST_PLOTS: usize = 14;
const LEAST_FIELDS: usize = 6;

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
            && on.found.iter().all(|f| f.distance(at) >= SPOTS_M)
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
    /// Which of `SORTS` is looked for, and how many of `APART_M` have been tried for it.
    sort: usize,
    tried: usize,
    /// There is a place here already.
    has_one: bool,
    /// The last place that was looked at, and what was laid out there.
    at: Option<DVec2>,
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
        Self { parcel, sort: 0, tried: 0, has_one: false, at: None, next: Next::Site }
    }

    pub fn parcel(&self) -> u32 {
        self.parcel.0
    }

    /// On to the next sort of place.
    fn next_sort(&mut self) {
        (self.sort, self.tried, self.at, self.next) = (self.sort + 1, 0, None, Next::Site);
    }

    /// Goes on looking for the villages that could be founded in the parcel from `from`, clear of
    /// all others, with a road between the two. `towns` is left as it was.
    pub fn step(&mut self, on: &Ground, towns: &mut Vec<Settlement>, from: usize) -> Step {
        let Ground { world, scale, rivers, kept, .. } = *on;
        match std::mem::replace(&mut self.next, Next::Site) {
            Next::Site => {
                if self.sort >= SORTS.len() {
                    return Step::Done;
                }
                let site = APART_M.get(self.tried).and_then(|apart_m| site(on, towns, self, *apart_m));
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
                // The same place as before fails for the same reason.
                if self.at.replace(hearth) != Some(hearth) {
                    self.next = Next::Layout(hearth);
                }
            }
            Next::Layout(hearth) => {
                let st = settlement::layout(world, scale.cell_m, rivers, hearth, settlement::hash_at(hearth));
                let (plots, fields) = st.room();
                let in_the_way = kept.iter().any(|r| r.points.iter().any(|p| st.covers(*p)));
                if plots >= LEAST_PLOTS && fields >= LEAST_FIELDS && !in_the_way && !towns.iter().any(|t| t.meets(&st)) {
                    self.next = Next::Road(Box::new(st));
                }
            }
            Next::Road(st) => {
                let map = roads::Map::new(world, scale.cell_m, rivers);
                // It is there only while the road is looked for.
                towns.push(*st);
                let road = map.road(rivers, towns, [from, towns.len() - 1]);
                let settlement = towns.pop();
                let road = road.filter(|(r, _)| r.length() <= MOST_ROAD_M);
                if let (Some(settlement), Some((road, streets))) = (settlement, road) {
                    self.has_one = true;
                    self.next_sort();
                    return Step::Found(Box::new(Offer { settlement, road, streets }));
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
