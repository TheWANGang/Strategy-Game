//! The people of a village: who lives in which house, and where they go (citizens.rs).
//!
//! Everybody has a few errands, each a way over the streets to a place and something to do
//! there: water from the well, the market, a field, the fire on the green, a neighbour, the
//! bridge. Their day is cut into rounds of the same length: out, busy, back, and a while
//! indoors. Which errand a round is comes from who they are and which round it is, so where
//! anybody is at any time is worked out from nothing but the clock.
//!
//! None of this is the game's: it is what a settlement looks like when nobody has asked about
//! anyone in it. The day is the ambient one (ADR 0026 §4), not the sim's.

use std::collections::{BinaryHeap, HashMap};
use std::cmp::Reverse;

use glam::DVec2;

use super::citizens_flock::{flocks, Flock};
use super::citizens::{Act, Citizen, Crowd, Deck, Dress, Footing, Load, Route, mix, own_side, settled, share, stroll, turn, walk_s};
use super::settlement::{Grown, hash_at, House, Kind, Parcel, Purpose, Settlement};

/// The hearth keeps the middle of the green clear.
const GREEN_RING_M: f64 = 12.0;
const RING: usize = 10;
/// Room people keep from a wall (m).
const ELBOW_M: f64 = 0.9;
/// The longest errand (m), one way.
const FAR_M: f64 = 330.0;

/// How far a cat strays from where it sleeps (m).
const CAT_FAR_M: f64 = 140.0;
/// Cats of no house, that live off the market and the green.
const GREEN_CATS: u32 = 5;

/// What somebody the game knows of does for a living.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(not(feature = "ui"), allow(dead_code))]
pub enum Trade {
    None,
    Farmer,
    TreeKeeper,
    Herder,
    Woodcutter,
    Hunter,
    Fisher,
    Priest,
    Builder,
    Digger,
    Miner,
    Baker,
    Brewer,
    Bartender,
    Crafter,
    Smith,
    Teacher,
    CiderMaker,
}

/// Somebody who lives here because the game says so (`Settlement::folk`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Folk {
    pub id: u32,
    pub trade: Trade,
    /// The parcel their house is on, if they have one.
    pub home: Option<usize>,
}

/// What is done at the end of a way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Task {
    /// Something done on the spot, facing a point.
    At(Act, DVec2),
    /// Running round after each other: round this point.
    Chase(DVec2),
}

#[derive(Debug, Clone, PartialEq)]
struct Errand {
    way: Route,
    task: Task,
    out: Load,
    back: Load,
}

#[derive(Debug, Clone, PartialEq)]
struct Resident {
    id: u32,
    dress: Dress,
    child: bool,
    speed: f64,
    aside: f64,
    /// One round: there, busy, back and indoors (s).
    round_s: f64,
    errands: Vec<Errand>,
}

/// Where a road leaves the village, and the ways between it and the places in it.
pub struct Gate {
    road: usize,
    /// From doors to here.
    pub homes: Vec<Route>,
    /// From here to where a visitor stops.
    pub stops: Vec<(Route, Task)>,
    /// From here to each gate.
    through: Vec<(usize, Vec<DVec2>)>,
}

pub struct Life {
    /// The settlement's `ways_key` it was made for.
    pub key: u64,
    /// When.
    pub made_s: f32,
    pub middle: DVec2,
    pub radius_m: f64,
    residents: Vec<Resident>,
    /// Who stays at their post: behind a stall.
    keepers: Vec<Citizen>,
    flocks: Vec<Flock>,
    pub decks: Vec<Deck>,
    gates: Vec<Gate>,
}

/// How long somebody stands at the fire before what they brought is on it (s).
const FEED_S: f64 = 1.6;
/// Logs to sit on round the hearth, and how far from it. Keep in step with `HEARTH_SEATS` and
/// `HEARTH_SEAT_M` in prop_fields.wgsl.
const SEATS: u32 = 3;
const SEAT_M: f64 = 5.6;

/// How well a fire burns, given how long ago (s) each log went on: 1 as it mostly does, sinking
/// a little when nobody feeds it, and flaring up when somebody does.
pub fn burning(fed_s: impl Iterator<Item = f64>) -> f64 {
    let flare: f64 = fed_s.map(|s| (1.0 - (-s / 0.5).exp()) * (-s / 14.0).exp()).sum();
    0.82 + 0.95 * (1.0 - (-flare).exp())
}

impl Life {
    /// How well the hearth burns.
    pub fn fire_heat(&self, time_s: f64) -> f64 {
        burning(self.residents.iter().filter_map(|r| r.fed_since(time_s)))
    }

    /// `roads`: those that come in, and where.
    pub fn new(st: &Settlement, roads: &[(usize, DVec2)]) -> Self {
        let houses: Vec<House> = st.houses().collect();
        let houses: Vec<&House> = houses.iter().collect();
        let decks: Vec<Deck> = houses.iter().filter(|h| h.kind == Kind::Bridge && h.is_up()).map(|h| deck(h)).collect();
        let town = Town::new(st, &houses, &decks);
        let mut residents = Vec::new();
        let mut cats: Vec<Resident> = Vec::new();
        let mut homes = HashMap::new();
        for (home, door) in town.homes(st) {
            let Some(from) = town.reach(door) else { continue };
            let ways = town.ways_from(&from);
            let people = if st.folk.is_some() { 0 } else { 2 + home.seed % 3 };
            for k in 0..people {
                let id = mix(home.seed, k);
                let child = k >= 2 && share(id, 3) < 0.6;
                if let Some(r) = town.resident(id, child, door, &ways) {
                    residents.push(r);
                }
            }
            if share(home.seed, 71) < 0.55 {
                cats.extend(town.cat(mix(home.seed, 72), door, &ways));
            }
            homes.insert(home.seed, (door, ways));
        }
        if let Some(folk) = &st.folk {
            // Who has no house, or none they can get out of, stays by the fire.
            let by_fire = town.spots.iter().filter(|s| s.kind == SpotKind::Fire).find_map(|s| {
                let bed = (s.pos, (s.pos - st.hearth).normalize_or(DVec2::X));
                town.reach(bed).map(|from| (bed, town.ways_from(&from)))
            });
            for f in folk {
                let home = f.home.and_then(|k| st.parcels().get(k)).and_then(|p| homes.get(&p.seed));
                if let Some((door, ways)) = home.or(by_fire.as_ref()) {
                    residents.extend(town.worker(f, *door, ways));
                }
            }
        }
        for k in 0..GREEN_CATS {
            let id = mix(hash_at(st.hearth), 90 + k);
            let free = |s: &&Spot| matches!(s.kind, SpotKind::Market | SpotKind::Fire | SpotKind::Well) && matches!(s.task, Task::At(Act::Talk | Act::Stand, _));
            let Some(spot) = town.spots.iter().filter(free).min_by_key(|s| mix(id, hash_at(s.pos))) else { break };
            let bed = (spot.pos, (spot.pos - st.hearth).normalize_or(DVec2::X));
            let Some(from) = town.reach(bed) else { continue };
            cats.extend(town.cat(id, bed, &town.ways_from(&from)));
        }
        // The one everybody knows is one of these, where there are any.
        if let Some(parson) = cats.last_mut() {
            parson.dress = Dress::ParsonPuss;
        }
        residents.append(&mut cats);
        let keepers = houses.iter().filter(|h| st.folk.is_none() && h.kind == Kind::Stall && in_use(h) && share(h.seed, 5) < 0.8).map(|h| {
            let out = DVec2::from_angle(f64::from(h.yaw)).perp() * f64::from(h.door_side);
            Citizen {
                id: mix(h.seed, 9),
                pos: h.pos - out * f64::from(h.width) * 0.32,
                ahead: out,
                footing: Footing::Ground,
                act: Act::Talk,
                load: Load::None,
                dress: Dress::Trader,
                child: false,
                walked: 0.0,
                pace: 1.0,
            }
        });
        let key = st.ways_key();
        Self { key, made_s: 0.0, middle: st.hearth, radius_m: st.radius(), residents, keepers: keepers.collect(), flocks: flocks(st), decks, gates: town.gates(st, roads) }
    }

    pub fn gate(&self, road: usize) -> Option<&Gate> {
        self.gates.iter().find(|g| g.road == road)
    }

    /// The way from the end of one road to the end of another.
    pub fn through(&self, from: usize, to: usize) -> Option<&[DVec2]> {
        Some(&self.gate(from)?.through.iter().find(|t| t.0 == to)?.1)
    }

    pub fn people(&self, crowd: &mut Crowd) {
        if !crowd.sees(self.middle, self.radius_m) {
            return;
        }
        self.keepers.iter().for_each(|k| crowd.add(k));
        self.flocks.iter().for_each(|f| f.people(crowd));
        for r in &self.residents {
            if let Some(c) = r.at(crowd.time_s) {
                let deck = self.decks.iter().find(|d| d.holds(c.pos));
                crowd.add(&Citizen { footing: deck.map_or(Footing::Ground, |d| Footing::Bridge(*d)), ..c });
            }
        }
    }
}

impl Resident {
    /// How long ago they put wood on the fire, on the round they are on (s).
    fn fed_since(&self, time_s: f64) -> Option<f64> {
        let t = time_s + share(self.id, 20) * self.round_s;
        let round = (t / self.round_s).floor();
        let e = &self.errands[mix(self.id, round as i64 as u32) as usize % self.errands.len()];
        let since = t - round * self.round_s - walk_s(e.way.length(), self.speed) - FEED_S;
        (matches!(e.task, Task::At(Act::Warm, _)) && since >= 0.0).then_some(since)
    }

    /// Where they are, unless indoors.
    fn at(&self, time_s: f64) -> Option<Citizen> {
        let t = time_s + share(self.id, 20) * self.round_s;
        let round = (t / self.round_s).floor();
        let t = t - round * self.round_s;
        let e = &self.errands[mix(self.id, round as i64 as u32) as usize % self.errands.len()];
        let length = e.way.length();
        let walk_s = walk_s(length, self.speed);
        let cat = self.dress.is_cat();
        // (A cat spends it asleep by the door.)
        let indoors_s = 6.0 + if cat { 0.35 } else { 0.1 } * self.round_s;
        let back_at = self.round_s - indoors_s - walk_s;
        let base = Citizen {
            id: self.id,
            pos: DVec2::ZERO,
            ahead: DVec2::X,
            footing: Footing::Ground,
            act: Act::Walk,
            load: Load::None,
            dress: self.dress,
            child: self.child,
            walked: 0.0,
            pace: 1.0,
        };
        let (end, came) = e.way.walk(length, 0.0);
        let own = |left_m: f64| match e.task {
            // Among people's feet, closer in than they stand.
            Task::At(_, facing) if cat => own_side(self.id, end, facing, -0.7, left_m),
            // (A seat has its one place.)
            Task::At(Act::Sit, _) | Task::Chase(_) => DVec2::ZERO,
            Task::At(_, facing) => own_side(self.id, end, facing, 0.0, left_m),
        };
        if t < walk_s {
            let (s, pace) = stroll(t, length, self.speed);
            let (pos, ahead) = e.way.walk(s, self.aside);
            return Some(Citizen { pos: pos + own(length - s), ahead, load: e.out, walked: s, pace, ..base });
        }
        if t >= back_at {
            let (s, pace) = stroll(t - back_at, length, self.speed);
            if t - back_at >= walk_s {
                let (pos, out) = e.way.walk(0.0, 0.0);
                let pace = settled(t - back_at - walk_s, self.round_s - t);
                let ahead = if self.round_s - t < 1.0 { turn(-out, out, 1.0 - pace) } else { -out };
                return cat.then_some(Citizen { pos, ahead, act: Act::Nap, pace, ..base });
            }
            let (pos, ahead) = e.way.walk(length - s, -self.aside);
            return Some(Citizen { pos: pos + own(s), ahead: -ahead, load: e.back, walked: s, pace, ..base });
        }
        let busy = t - walk_s;
        match e.task {
            Task::At(act, facing) => {
                let pace = settled(busy, back_at - t);
                // They came one way, turn to it, and go back the other.
                let from = if busy < back_at - t { came } else { -came };
                let load = if act == Act::Warm && busy < FEED_S { Load::Wood } else { Load::None };
                Some(Citizen { load, pos: end + own(0.0), ahead: turn(from, (facing - end).normalize_or(came), pace), act, pace, ..base })
            }
            Task::Chase(round) => {
                // Whole laps, so they are back where they started when it is time to go home.
                let r = end.distance(round).max(0.5);
                let lap_m = std::f64::consts::TAU * r;
                let laps = ((back_at - walk_s) * self.speed * 1.5 / lap_m).round().max(1.0);
                let s = busy / (back_at - walk_s) * laps * lap_m;
                let out = DVec2::from_angle(s / r).rotate(end - round);
                Some(Citizen { pos: round + out, ahead: out.perp().normalize_or(came), walked: s, ..base })
            }
        }
    }
}

pub fn deck(h: &House) -> Deck {
    Deck {
        pos: h.pos,
        yaw: f64::from(h.yaw),
        length: f64::from(h.length),
        width: f64::from(h.width),
        hump: f64::from(h.wall_m),
        jetty: h.wall == super::settlement::Wall::Timber,
    }
}

/// Just outside a house's door, which stands in the middle bay (`wall_paint` in
/// art/houses.wgsl), and the way out of it.
fn doorstep(h: &House) -> (DVec2, DVec2) {
    let length = f64::from(h.length);
    let bays = (length / 3.6).round().max(1.0);
    let x = -length * 0.5 + ((bays * 0.5).floor() + 0.5) * length / bays;
    let along = DVec2::from_angle(f64::from(h.yaw));
    let out = along.perp() * f64::from(h.door_side);
    (h.pos + along * x + out * (f64::from(h.width) * 0.5 + 0.2), out)
}

/// Whether the straight way from `a` to `b` keeps `room` metres off a building or hedge.
fn misses(h: &House, a: DVec2, b: DVec2, room: f64) -> bool {
    // Most are nowhere near.
    let round = f64::from(h.length + h.width) * 0.5 + 1.5 * room + a.distance(b) * 0.5;
    if h.pos.distance_squared((a + b) * 0.5) > round * round {
        return true;
    }
    let along = DVec2::from_angle(f64::from(h.yaw));
    let half = DVec2::new(f64::from(h.length), f64::from(h.width)) * 0.5;
    let half = half + room;
    let local = |p: DVec2| DVec2::new((p - h.pos).dot(along), (p - h.pos).dot(along.perp()));
    let (o, d) = (local(a), local(b) - local(a));
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (o, d, half) in [(o.x, d.x, half.x), (o.y, d.y, half.y)] {
        if d.abs() < 1e-9 {
            if o.abs() > half {
                return true;
            }
            continue;
        }
        let (u, v) = ((-half - o) / d, (half - o) / d);
        t0 = t0.max(u.min(v));
        t1 = t1.min(u.max(v));
    }
    t0 >= t1
}

/// A place to do something: which kind, where, and what.
struct Spot {
    kind: SpotKind,
    node: usize,
    pos: DVec2,
    task: Task,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpotKind {
    Well,
    Market,
    Field,
    Fire,
    Neighbour,
    Bridge,
    Play,
    Site,
    /// The game's workplaces: where timber is worked, a huntsman's, a church, a pasture and an orchard.
    Timber,
    Lodge,
    /// A fishery and its landing stage.
    Dock,
    Church,
    Flock,
    Orchard,
    /// Any parcel, on no business in particular.
    About,
    /// The workplaces of the townsfolk tier. (Last, as whom a spot draws goes by its number.)
    Quarry,
    Mine,
    Brewery,
    Alehouse,
    Workshop,
    Forge,
    School,
    Press,
    Bakery,
}

/// Put up, and not yet given up.
fn in_use(h: &House) -> bool {
    h.is_up() && h.is_sound()
}

/// The ways through a settlement and the places along them, as its people see it.
struct Town<'a> {
    nodes: Vec<DVec2>,
    links: Vec<Vec<(usize, f64)>>,
    walls: Vec<&'a House>,
    spots: Vec<Spot>,
}

impl<'a> Town<'a> {
    fn new(st: &Settlement, houses: &[&'a House], decks: &[Deck]) -> Self {
        let walls = houses.iter().copied().filter(|h| match h.kind {
            Kind::Bridge => false,
            // The edge of a promenade is stepped over; the rock of a quarry is not.
            Kind::Quay => h.wall_m > 1.3,
            // Open to walk under, once it is up.
            Kind::Arcade => h.built < 1.0,
            // They know their way among what they planted.
            Kind::Grown => h.grown == Grown::Fence,
            _ => true,
        });
        let mut t = Self { nodes: Vec::new(), links: Vec::new(), walls: walls.collect(), spots: Vec::new() };
        // Round the hearth, then every street as far as it is worn.
        let ring = |k: usize| st.hearth + DVec2::from_angle(k as f64 / RING as f64 * std::f64::consts::TAU) * GREEN_RING_M;
        for k in 0..RING {
            t.nodes.push(ring(k));
            t.links.push(Vec::new());
        }
        // (Something may have been put up on the green.)
        for k in 0..RING {
            if t.clear_by(ring(k), ring(k + 1), ELBOW_M) {
                t.link(k, (k + 1) % RING);
            }
        }
        let mut first = Vec::new();
        for s in st.streets() {
            first.push(t.nodes.len());
            if s.walked() == 0 {
                continue;
            }
            for (j, p) in s.points[..=s.walked()].iter().enumerate() {
                let n = t.node(*p);
                if j > 0 && t.clear(t.nodes[n - 1], t.nodes[n]) {
                    t.link(n - 1, n);
                }
            }
        }
        for (k, s) in st.streets().iter().enumerate().filter(|(_, s)| s.walked() > 0) {
            let near: Vec<usize> = match s.leaves {
                Some((parent, at)) => (first[parent] + at.saturating_sub(1)..=first[parent] + at).collect(),
                None => (0..RING).collect::<Vec<_>>(),
            };
            let start = s.points[0];
            // Round whatever stands on the green, not through it.
            let open: Vec<usize> = near.iter().copied().filter(|n| t.clear_by(start, t.nodes[*n], ELBOW_M)).collect();
            if let Some(n) = open.into_iter().min_by(|a, b| t.nodes[*a].distance(start).total_cmp(&t.nodes[*b].distance(start))) {
                t.link(first[k], n);
            }
        }
        t.open_plots(st);
        for p in st.parcels().iter().filter(|p| st.played && p.is_shown() && p.way_in.is_some() && p.drawn_as() != Purpose::Urban) {
            t.open_gate(st, p, &first);
        }
        t.find_spots(st, houses, decks, &first);
        t
    }

    fn node(&mut self, p: DVec2) -> usize {
        self.nodes.push(p);
        self.links.push(Vec::new());
        self.nodes.len() - 1
    }

    fn link(&mut self, a: usize, b: usize) {
        self.tie(a, b, 1.0);
    }

    fn tie(&mut self, a: usize, b: usize, rough: f64) {
        let m = self.nodes[a].distance(self.nodes[b]) * rough;
        self.links[a].push((b, m));
        self.links[b].push((a, m));
    }

    /// Opens every parcel in use to every other: points over its ground, each tied to those
    /// about it, its own or a neighbour's or a street's, that nothing stands between. So people
    /// cut across where it is shorter, through a gap in a hedge or over a field's edge, and
    /// keep to the streets where it is not. This is done once for the whole village, however
    /// many walk about in it.
    fn open_plots(&mut self, st: &Settlement) {
        const APART_M: f64 = 17.0;
        const TIED_M: f64 = 27.0;
        const ROUGH: f64 = 1.2;
        const ROOM_M: f64 = 1.5;
        let streets = self.nodes.len();
        // (A dock is all planks, which its path leads to.)
        for p in st.parcels().iter().filter(|p| p.is_shown() && p.dock.is_none()) {
            let half = (p.rect.half - 2.0).max(DVec2::ONE);
            let n = (half * 2.0 / APART_M).ceil();
            for i in 0..=n.x as u32 {
                for j in 0..=n.y as u32 {
                    let at = p.rect.at(half.x * (f64::from(i) / n.x * 2.0 - 1.0), half.y * (f64::from(j) / n.y * 2.0 - 1.0));
                    if p.distance(at) <= 0.0 && self.clear_by(at, at, ROOM_M) && at.distance(st.hearth) > GREEN_RING_M * 0.8 {
                        self.node(at);
                    }
                }
            }
        }
        // By squares as wide as the longest tie, so only those about a point are tried.
        let square = |p: DVec2| ((p.x / TIED_M).floor() as i64, (p.y / TIED_M).floor() as i64);
        let mut squares: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (k, p) in self.nodes.iter().enumerate() {
            squares.entry(square(*p)).or_default().push(k);
        }
        let mut wet: HashMap<(i64, i64), Vec<(DVec2, f64)>> = HashMap::new();
        for s in st.streams() {
            wet.entry(square(s.0)).or_default().push(*s);
        }
        let mut walls: HashMap<(i64, i64), Vec<&House>> = HashMap::new();
        for h in &self.walls {
            let r = f64::from(h.length.hypot(h.width)) * 0.5 + TIED_M;
            let ((x0, y0), (x1, y1)) = (square(h.pos - r), square(h.pos + r));
            for x in x0..=x1 {
                for y in y0..=y1 {
                    walls.entry((x, y)).or_default().push(h);
                }
            }
        }
        for a in streets..self.nodes.len() {
            let p = self.nodes[a];
            let (x, y) = square(p);
            let near = || (-1..=1).flat_map(|i| (-1..=1).map(move |j| (x + i, y + j)));
            let about = walls.get(&(x, y)).map_or(&[][..], Vec::as_slice);
            let mut ties = Vec::new();
            for &b in near().filter_map(|s| squares.get(&s)).flatten() {
                let q = self.nodes[b];
                // Each pair once; those between two street points are the streets'.
                if (b >= streets && b >= a) || p.distance(q) > TIED_M {
                    continue;
                }
                let dry = near().filter_map(|s| wet.get(&s)).flatten().all(|(c, hw)| {
                    let t = ((*c - p).dot(q - p) / (q - p).length_squared().max(1e-6)).clamp(0.0, 1.0);
                    p.lerp(q, t).distance(*c) > hw + 2.5
                });
                if dry && about.iter().all(|h| misses(h, p, q, ROOM_M)) {
                    ties.push(b);
                }
            }
            for b in ties {
                self.tie(a, b, ROUGH);
            }
        }
    }

    /// Ties the ground inside a farm's hedge or fence to the street it is reached from: through
    /// the gate, or where that faces another way over it, as by a stile.
    fn open_gate(&mut self, st: &Settlement, p: &Parcel, first: &[usize]) {
        let [inside, outside] = p.through_gate();
        let Some(within) = self.nearest(inside) else { return };
        let street = p.way_in.filter(|(k, j)| (1..=st.streets()[*k].walked()).contains(j)).map(|(k, j)| first[k] + j);
        let open = street.filter(|n| self.clear(self.nodes[*n], outside));
        match (open, street) {
            (Some(n), _) => {
                let (i, o) = (self.node(inside), self.node(outside));
                self.link(within, i);
                self.link(i, o);
                self.link(o, n);
            }
            (None, Some(n)) => {
                let to = self.nodes[n];
                // Not a corner cut off from the rest of it.
                let (_, _, best) = self.ways_from(&(inside, within));
                let on = |k: &usize| best[*k].1 < f64::MAX && p.distance(self.nodes[*k]) <= 0.0;
                let near = (0..self.nodes.len()).filter(on).min_by(|a, b| self.nodes[*a].distance(to).total_cmp(&self.nodes[*b].distance(to)));
                self.link(near.unwrap_or(within), n);
            }
            _ => {}
        }
    }

    /// Whether one can walk straight from `a` to `b` without meeting a wall or a hedge.
    fn clear(&self, a: DVec2, b: DVec2) -> bool {
        self.clear_by(a, b, 0.2)
    }

    fn clear_by(&self, a: DVec2, b: DVec2, room: f64) -> bool {
        self.walls.iter().all(|h| misses(h, a, b, room))
    }

    /// The nearest node that can be walked to from `p`.
    fn nearest(&self, p: DVec2) -> Option<usize> {
        self.nearest_of(p, |_| true)
    }

    /// The same, of the nodes that `which` picks.
    fn nearest_of(&self, p: DVec2, which: impl Fn(usize) -> bool) -> Option<usize> {
        let mut by: Vec<usize> = (0..self.nodes.len()).filter(|n| self.nodes[*n].distance(p) < 60.0 && which(*n)).collect();
        by.sort_by(|a, b| self.nodes[*a].distance(p).total_cmp(&self.nodes[*b].distance(p)));
        by.into_iter().take(12).find(|n| self.clear(p, self.nodes[*n]))
    }

    /// The homes somebody can come out of, with their doorsteps.
    fn homes(&self, st: &Settlement) -> Vec<(&'a House, (DVec2, DVec2))> {
        let mut homes: Vec<&House> = Vec::new();
        let lived_in: Vec<u32> = st.parcels().iter().filter(|p| p.state.purpose.is_home()).map(|p| p.seed).collect();
        for h in &self.walls {
            if h.kind == Kind::Building && h.door && h.chimney && in_use(h) && lived_in.contains(&h.seed) {
                homes.push(h);
            }
        }
        homes.into_iter().map(|h| (h, doorstep(h))).collect()
    }

    /// From a doorstep to the street: straight out, then the shortest open way.
    fn reach(&self, (step, out): (DVec2, DVec2)) -> Option<(DVec2, usize)> {
        [2.0, 4.0, 7.0].into_iter().find_map(|d| {
            let yard = step + out * d;
            (self.clear(step + out * 0.4, yard)).then_some(())?;
            self.nearest(yard).map(|n| (yard, n))
        })
    }

    /// For every node, the one before it on the shortest way from `from`, and its distance.
    fn ways_from(&self, from: &(DVec2, usize)) -> (DVec2, usize, Vec<(usize, f64)>) {
        let mut best = vec![(usize::MAX, f64::MAX); self.nodes.len()];
        let mut open = BinaryHeap::new();
        best[from.1].1 = 0.0;
        open.push((Reverse(0_u64), from.1));
        while let Some((Reverse(d), n)) = open.pop() {
            let d = d as f64 / 1e3;
            if d > best[n].1 + 1e-2 {
                continue;
            }
            for &(m, l) in &self.links[n] {
                let e = best[n].1 + l;
                if e < best[m].1 - 1e-3 {
                    best[m] = (n, e);
                    open.push((Reverse((e * 1e3) as u64), m));
                }
            }
        }
        (from.0, from.1, best)
    }

    fn find_spots(&mut self, st: &Settlement, houses: &[&House], decks: &[Deck], first: &[usize]) {
        let tau = std::f64::consts::TAU;
        let mut found: Vec<(SpotKind, DVec2, Task)> = Vec::new();
        for h in houses {
            let along = DVec2::from_angle(f64::from(h.yaw));
            let out = along.perp() * f64::from(h.door_side);
            let half = f64::from(h.width) * 0.5;
            match h.kind {
                Kind::Building | Kind::Arcade if h.built < 1.0 => {
                    // Builders along the walls, facing them.
                    for (k, side) in [(-0.3, 1.0), (0.05, 1.0), (0.34, 1.0), (-0.15, -1.0), (0.25, -1.0)] {
                        let at = h.pos + along * k * f64::from(h.length) + out * side * (half + 1.5);
                        found.push((SpotKind::Site, at, Task::At(Act::Build, at - out * side)));
                    }
                }
                // (A mine's shaft looks like one.)
                Kind::Well if in_use(h) && !st.parcels().iter().any(|p| p.drawn_as() == Purpose::Mine && p.distance(h.pos) <= 0.0) => {
                    for k in 0..7 {
                        let a = DVec2::from_angle(f64::from(k) / 7.0 * tau + 0.4);
                        // The windlass side is one person's; the others wait and talk.
                        let act = if k < 2 { Act::Draw } else { Act::Talk };
                        let at = h.pos + a * (half + if k < 2 { 0.9 } else { 2.0 + f64::from(k % 3) });
                        found.push((SpotKind::Well, at, Task::At(act, h.pos)));
                    }
                }
                Kind::Stall if in_use(h) => {
                    for k in 0..3 {
                        let x = (f64::from(k) - 1.0) * f64::from(h.length) * 0.3;
                        let at = h.pos + along * x + out * (half + 1.3 + share(h.seed, k as u32) * 1.4);
                        found.push((SpotKind::Market, at, Task::At(if k == 1 { Act::Talk } else { Act::Stand }, h.pos + along * x)));
                    }
                }
                _ => {}
            }
        }
        // Some sit about the fire and some stand talking; whoever comes to warm themselves
        // brings a log for it, and stands closest.
        for k in 0..SEATS * 3 {
            let a = DVec2::from_angle(f64::from(k) / f64::from(SEATS * 3) * tau);
            let (near, act) = match k % 3 {
                0 => (SEAT_M, Act::Sit),
                1 => (5.2 + share(k, 4) * 1.6, Act::Talk),
                _ => (3.5, Act::Warm),
            };
            found.push((SpotKind::Fire, st.hearth + a * near, Task::At(act, st.hearth)));
        }
        // A ring game on the open side of the green, away from the well.
        let well = houses.iter().find(|h| h.kind == Kind::Well).map_or(DVec2::X, |h| h.pos - st.hearth);
        let game = st.hearth - well.normalize_or(DVec2::X) * 20.0;
        for k in 0..6 {
            let a = DVec2::from_angle(f64::from(k) / 6.0 * tau);
            found.push((SpotKind::Play, game + a * 4.6, Task::Chase(game)));
        }
        for d in decks {
            let across = DVec2::from_angle(d.yaw).perp();
            for (k, side) in [(0.0, 1.0), (0.12, -1.0), (-0.1, 1.0)] {
                let at = d.pos + DVec2::from_angle(d.yaw) * d.length * k + across * side * (d.width * 0.5 - 1.3);
                let dock = st.parcels().iter().filter_map(|p| p.dock).any(|(p, _)| p.distance(d.pos) < 1.0);
                let kind = if dock { SpotKind::Dock } else { SpotKind::Bridge };
                found.push((kind, at, Task::At(Act::Stand, at + across * side)));
            }
        }
        for (_, (step, out)) in self.homes(st) {
            let at = step + out * 2.6 + out.perp() * 1.2;
            found.push((SpotKind::Neighbour, at, Task::At(Act::Talk, step)));
        }
        for p in st.parcels().iter().filter(|p| p.is_shown() && p.dock.is_none()) {
            // Somewhere on it that is open.
            let on = |k: u32| p.spot(share(p.seed, 80 + k) * 1.6 - 0.8, share(p.seed, 90 + k) * 1.6 - 0.8);
            if let Some(at) = (0..6).map(on).find(|at| self.clear_by(*at, *at, ELBOW_M)) {
                found.push((SpotKind::About, at, Task::At(Act::Stand, p.rect.c)));
            }
        }
        // What stands on a plot may cut some of its ground off, as an inn does the yard behind it.
        // People work where there is a way to from the green, if there is any such place.
        let mut work = Vec::new();
        let (_, _, ways) = self.ways_from(&(st.hearth, 0));
        for p in st.parcels().iter().filter(|p| p.is_whole()) {
            let (kind, act) = match p.drawn_as() {
                Purpose::Woodcutter => (SpotKind::Timber, Act::Build),
                Purpose::Huntsman => (SpotKind::Lodge, Act::Stand),
                Purpose::Church => (SpotKind::Church, Act::Talk),
                Purpose::Pasture => (SpotKind::Flock, Act::Stand),
                Purpose::Orchard => (SpotKind::Orchard, Act::Stand),
                Purpose::Quarry => (SpotKind::Quarry, Act::Build),
                Purpose::Mine => (SpotKind::Mine, Act::Build),
                Purpose::Bakery => (SpotKind::Bakery, Act::Stand),
                Purpose::Brewery => (SpotKind::Brewery, Act::Stand),
                Purpose::Alehouse => (SpotKind::Alehouse, Act::Talk),
                Purpose::Workshop => (SpotKind::Workshop, Act::Build),
                Purpose::Blacksmith => (SpotKind::Forge, Act::Build),
                Purpose::Schoolhouse => (SpotKind::School, Act::Talk),
                Purpose::CiderPress => (SpotKind::Press, Act::Build),
                _ => continue,
            };
            let on = |k: u32| p.spot(share(p.seed, 120 + k) * 1.7 - 0.85, share(p.seed, 160 + k) * 1.7 - 0.85);
            let open = |n: usize| (0..n as u32).map(on).filter(|at| self.clear_by(*at, *at, ELBOW_M));
            let joined = |at: DVec2| Some((at, self.nearest_of(at, |n| ways[n].1 < f64::MAX)?));
            let mut spots: Vec<(DVec2, usize)> = open(60).filter_map(joined).take(5).collect();
            if spots.is_empty() {
                spots = open(24).take(5).filter_map(|at| Some((at, self.nearest(at)?))).collect();
            }
            for (pos, node) in spots {
                work.push(Spot { kind, node, pos, task: Task::At(act, p.rect.c) });
            }
        }
        for (kind, pos, task) in found {
            if let Some(node) = self.nearest(pos) {
                self.spots.push(Spot { kind, node, pos, task });
            }
        }
        self.spots.append(&mut work);
        // Fields have a way in from a street, found when they were laid out.
        for p in st.parcels().iter().filter(|p| p.state.purpose == Purpose::Farmland && p.stock().is_none() && p.state.level > 0 && p.state.condition >= 60) {
            let Some((street, at)) = p.way_in.filter(|(k, j)| *j <= st.streets()[*k].walked() && st.streets()[*k].walked() > 0) else {
                continue;
            };
            let node = first[street] + at;
            for k in 0..5 {
                let r = |n: u32| share(mix(p.seed, k), n) * 1.6 - 0.8;
                let pos = p.spot(r(1), r(2));
                // Along the furrow.
                let facing = pos + DVec2::from_angle(p.rect.yaw) * if r(3) < 0.0 { -9.0 } else { 9.0 };
                let node = if self.clear(self.nodes[node], pos) { Some(node) } else { self.nearest(pos) };
                if let Some(node) = node {
                    self.spots.push(Spot { kind: SpotKind::Field, node, pos, task: Task::At(Act::Hoe, facing) });
                }
            }
        }
    }

    /// The nodes from `from` back to where `best` starts, both among them.
    fn trail(&self, best: &[(usize, f64)], from: usize) -> Vec<DVec2> {
        let mut points = Vec::new();
        let mut at = from;
        while at != usize::MAX {
            points.push(self.nodes[at]);
            at = best[at].0;
        }
        points
    }

    fn gates(&self, st: &Settlement, roads: &[(usize, DVec2)]) -> Vec<Gate> {
        /// The most doors and stops that travellers through one gate use.
        const MOST: usize = 16;
        let ends = |p: DVec2| (0..self.nodes.len()).min_by(|a, b| self.nodes[*a].distance(p).total_cmp(&self.nodes[*b].distance(p)));
        let nodes: Vec<(usize, usize)> = roads.iter().filter_map(|(k, p)| ends(*p).map(|n| (*k, n))).collect();
        let doors: Vec<(DVec2, DVec2, usize)> =
            self.homes(st).into_iter().filter_map(|(_, door)| self.reach(door).map(|(yard, n)| (door.0, yard, n))).collect();
        let gate = |&(road, at): &(usize, usize)| {
            let (_, _, best) = self.ways_from(&(self.nodes[at], at));
            let there = |n: usize| best[n].1 < f64::MAX;
            let homes = doors.iter().filter(|d| there(d.2)).step_by((doors.len() / MOST).max(1));
            let homes = homes.map(|(door, yard, n)| {
                Route::new([*door, *yard].into_iter().chain(self.trail(&best, *n)).collect())
            });
            let stops = self.spots.iter().filter(|s| {
                there(s.node) && matches!(s.kind, SpotKind::Market | SpotKind::Well | SpotKind::Fire | SpotKind::Neighbour)
            });
            let stops: Vec<&Spot> = stops.collect();
            let some = stops.iter().step_by((stops.len() / MOST).max(1));
            let stops = some.map(|s| {
                let mut way = vec![s.pos];
                way.extend(self.trail(&best, s.node));
                way.reverse();
                (Route::new(way), s.task)
            });
            let through = nodes.iter().filter(|(_, n)| there(*n)).map(|(k, n)| {
                let mut way = self.trail(&best, *n);
                way.reverse();
                (*k, way)
            });
            Gate { road, homes: homes.collect(), stops: stops.collect(), through: through.collect() }
        };
        nodes.iter().map(gate).collect()
    }

    /// A cat: it sleeps by its door, or its corner of the green, and goes to sit by the fire, see what the
    /// market has, wash itself where people stand talking, and after lizards on open ground.
    fn cat(&self, id: u32, door: (DVec2, DVec2), ways: &(DVec2, usize, Vec<(usize, f64)>)) -> Option<Resident> {
        let (yard, start, best) = ways;
        let mut errands: Vec<Errand> = Vec::new();
        for (k, kind) in [SpotKind::About, SpotKind::Fire, SpotKind::Market, SpotKind::Well, SpotKind::About, SpotKind::Neighbour].into_iter().enumerate() {
            let near = |s: &&Spot| s.kind == kind && best[s.node].1 + self.nodes[s.node].distance(s.pos) < CAT_FAR_M;
            // Not where somebody sits, draws water or feeds the fire.
            let free = |s: &&Spot| matches!(s.task, Task::At(Act::Talk | Act::Stand, _)) && s.pos.distance(door.0) > 6.0;
            let liking = mix(id, 40 + k as u32);
            let Some(spot) = self.spots.iter().filter(near).filter(free).min_by_key(|s| mix(liking, hash_at(s.pos))) else { continue };
            let Task::At(_, facing) = spot.task else { continue };
            let act = match kind {
                SpotKind::About => Act::Hunt,
                SpotKind::Market => Act::Sit,
                SpotKind::Fire if share(id, 73) < 0.4 => Act::Nap,
                _ if share(liking, 1) < 0.5 => Act::Groom,
                _ => Act::Sit,
            };
            let mut points = vec![spot.pos];
            points.extend(self.back_from(spot.node, *start, best));
            points.push(*yard);
            // Its own place, along the wall from the door.
            points.push(door.0 + door.1 * 0.5 + door.1.perp() * if share(id, 74) < 0.5 { 1.7 } else { -1.7 });
            points.reverse();
            errands.push(Errand { way: Route::new(points), task: Task::At(act, facing), out: Load::None, back: Load::None });
        }
        let far = errands.iter().map(|e| e.way.length()).reduce(f64::max)?;
        let speed = 1.5 + 0.7 * share(id, 6);
        let round_s = 2.0 * far / speed * 1.15 + 100.0 + 80.0 * share(id, 8);
        Some(Resident { id, dress: Dress::Cat, child: false, speed, aside: 1.4 * (share(id, 7) - 0.5), round_s, errands })
    }

    /// The ways from `node` back to `start`, as `ways_from` found them.
    fn back_from(&self, node: usize, start: usize, best: &[(usize, f64)]) -> Vec<DVec2> {
        let mut points = Vec::new();
        let mut at = node;
        while at != usize::MAX {
            points.push(self.nodes[at]);
            if at == start {
                break;
            }
            at = best[at].0;
        }
        points
    }

    fn resident(&self, id: u32, child: bool, door: (DVec2, DVec2), ways: &(DVec2, usize, Vec<(usize, f64)>)) -> Option<Resident> {
        // What draws them: everybody has a trade of sorts, and the green draws them all.
        let drawn: &[(SpotKind, u32)] = if child {
            &[(SpotKind::Play, 3), (SpotKind::About, 3), (SpotKind::Fire, 1), (SpotKind::Bridge, 1)]
        } else {
            match mix(id, 30) % 6 {
                0 | 1 => &[(SpotKind::Field, 4), (SpotKind::Fire, 1), (SpotKind::Well, 1)],
                2 => &[(SpotKind::Well, 3), (SpotKind::Market, 2), (SpotKind::Neighbour, 1), (SpotKind::About, 3)],
                3 => &[(SpotKind::Market, 4), (SpotKind::Neighbour, 1), (SpotKind::Fire, 1), (SpotKind::About, 2)],
                _ => &[(SpotKind::Site, 5), (SpotKind::Neighbour, 2), (SpotKind::Bridge, 2), (SpotKind::Fire, 2)],
            }
        };
        let errands = self.errands(id, door, ways, drawn, FAR_M);
        // They dress for what they do, wherever they are just now.
        let does = |act| errands.iter().any(|e: &Errand| matches!(e.task, Task::At(a, _) if a == act));
        let dress = if child {
            Dress::Child
        } else if does(Act::Hoe) {
            Dress::Farmer
        } else if does(Act::Build) {
            Dress::Builder
        } else if mix(id, 30) % 6 == 3 {
            Dress::Trader
        } else {
            Dress::Village
        };
        // A job of work takes longer than a chat.
        let works = errands.iter().any(|e| matches!(e.task, Task::At(Act::Hoe | Act::Build, _)));
        Self::with(id, child, dress, works, errands)
    }

    /// Somebody the game knows of: mostly at their work, however far it is, or about the village if
    /// they have none.
    fn worker(&self, f: &Folk, door: (DVec2, DVec2), ways: &(DVec2, usize, Vec<(usize, f64)>)) -> Option<Resident> {
        const ANYWHERE_M: f64 = 1_500.0;
        let (at, dress) = match f.trade {
            Trade::None => (None, Dress::Village),
            Trade::Farmer => (Some(SpotKind::Field), Dress::Farmer),
            Trade::TreeKeeper => (Some(SpotKind::Orchard), Dress::Farmer),
            Trade::Herder => (Some(SpotKind::Flock), Dress::Wayfarer),
            Trade::Woodcutter => (Some(SpotKind::Timber), Dress::Village),
            Trade::Hunter => (Some(SpotKind::Lodge), Dress::Pedlar),
            Trade::Fisher => (Some(SpotKind::Dock), Dress::Pedlar),
            Trade::Priest => (Some(SpotKind::Church), Dress::Travel),
            Trade::Builder => (Some(SpotKind::Site), Dress::Builder),
            // PLACEHOLDER: in clothes there are already.
            Trade::Digger => (Some(SpotKind::Quarry), Dress::Builder),
            Trade::Miner => (Some(SpotKind::Mine), Dress::Builder),
            Trade::Baker => (Some(SpotKind::Bakery), Dress::Trader),
            Trade::Brewer => (Some(SpotKind::Brewery), Dress::Trader),
            Trade::Bartender => (Some(SpotKind::Alehouse), Dress::Trader),
            Trade::Crafter => (Some(SpotKind::Workshop), Dress::Village),
            Trade::Smith => (Some(SpotKind::Forge), Dress::Builder),
            Trade::Teacher => (Some(SpotKind::School), Dress::Travel),
            Trade::CiderMaker => (Some(SpotKind::Press), Dress::Farmer),
        };
        let mut errands = at.map_or_else(Vec::new, |kind| self.errands(f.id, door, ways, &[(kind, 5)], ANYWHERE_M));
        let works = !errands.is_empty();
        // Hunters are as often out and about as at their lodge.
        let about = if works && f.trade != Trade::Hunter { 0 } else { 4 };
        // The market in the middle is for those with time on their hands.
        let market = if works { 0 } else { 3 };
        let rest = [(SpotKind::Fire, 1), (SpotKind::Well, 1), (SpotKind::Market, market), (SpotKind::About, about)];
        errands.extend(self.errands(f.id, door, ways, &rest, FAR_M));
        Self::with(f.id, false, dress, works, errands)
    }

    /// Somebody with these errands, or nobody if there are none.
    fn with(id: u32, child: bool, dress: Dress, works: bool, errands: Vec<Errand>) -> Option<Resident> {
        let far = errands.iter().map(|e| e.way.length()).reduce(f64::max)?;
        let speed = if child { 2.9 } else { 2.1 + 0.8 * share(id, 6) };
        Some(Resident {
            id,
            dress,
            child,
            speed,
            aside: 0.5 + 1.2 * share(id, 7),
            round_s: 2.0 * far / speed * 1.15 + 55.0 + 50.0 * share(id, 8) + if works { 160.0 } else { 0.0 },
            errands,
        })
    }

    /// Errands to `n` spots of each kind `drawn` names, no further than `far_m`.
    fn errands(
        &self,
        id: u32,
        door: (DVec2, DVec2),
        ways: &(DVec2, usize, Vec<(usize, f64)>),
        drawn: &[(SpotKind, u32)],
        far_m: f64,
    ) -> Vec<Errand> {
        let (yard, start, best) = ways;
        let mut errands = Vec::new();
        for &(kind, n) in drawn {
            let there: Vec<&Spot> = self
                .spots
                .iter()
                .filter(|s| s.kind == kind && best[s.node].1 + self.nodes[s.node].distance(s.pos) < far_m)
                .filter(|s| s.pos.distance(door.0) > 6.0)
                .collect();
            for k in 0..n.min(there.len() as u32) {
                // Each has a liking of their own for every spot, so a new one draws only a few.
                let liking = mix(id, 40 + k + 10 * kind as u32);
                let Some(spot) = there.iter().min_by_key(|s| mix(liking, hash_at(s.pos))) else { break };
                let mut points = vec![spot.pos];
                points.extend(self.back_from(spot.node, *start, best));
                points.push(*yard);
                points.push(door.0);
                points.reverse();
                let (out, back) = match kind {
                    SpotKind::Well => (Load::Bucket, Load::Bucket),
                    SpotKind::Market => {
                        if share(id, 50 + k) < 0.5 { (Load::Basket, Load::Basket) } else { (Load::None, Load::Sack) }
                    }
                    SpotKind::Field => (Load::Hoe, Load::Hoe),
                    SpotKind::Flock => (Load::Staff, Load::Staff),
                    SpotKind::Timber => (Load::None, Load::Wood),
                    SpotKind::Lodge => (Load::None, Load::Sack),
                    SpotKind::Fire if matches!(spot.task, Task::At(Act::Warm, _)) => (Load::Wood, Load::None),
                    _ => (Load::None, Load::None),
                };
                errands.push(Errand { way: Route::new(points), task: spot.task, out, back });
            }
        }
        errands
    }
}

#[cfg(test)]
mod tests {
    use super::super::settlement::tests::{sample, towns_of};
    use super::super::settlement::ParcelState;
    use super::*;

    #[test]
    fn everybody_moves_without_jumps_and_keeps_out_of_houses() {
        let mut st = sample();
        st.grow(0.6);
        st.settle();
        let life = Life::new(&st, &[]);
        assert!(life.residents.len() > 40, "{} residents", life.residents.len());
        let walls: Vec<House> = st.houses().filter(|h| h.kind == Kind::Building).collect();
        let (mut seen, mut inside) = (0, 0);
        for r in &life.residents {
            let mut last: Option<Citizen> = None;
            for k in 0..4000 {
                let now = r.at(500.0 + f64::from(k) * 0.1);
                if let (Some(a), Some(b)) = (&last, &now) {
                    let d = a.pos.distance(b.pos);
                    assert!(d < 1.0, "{} jumps {d} m from {:?} to {:?}", r.id, a.act, b.act);
                }
                if let Some(c) = &now {
                    seen += 1;
                    inside += usize::from(walls.iter().any(|h| {
                        let (d, a) = (c.pos - h.pos, DVec2::from_angle(f64::from(h.yaw)));
                        d.dot(a).abs() < f64::from(h.length) * 0.5 && d.dot(a.perp()).abs() < f64::from(h.width) * 0.5
                    }));
                }
                last = now;
            }
        }
        // The fields and the buildings going up have somebody at work.
        let at_work = |act| (0..40).filter(|k| life.residents.iter().any(|r| r.at(f64::from(*k) * 31.0).is_some_and(|c| c.act == act))).count();
        assert!(at_work(Act::Hoe) > 20, "hoeing at {} of 40 times", at_work(Act::Hoe));
        assert!(seen > 0 && (inside as f64) < seen as f64 * 0.005, "{inside} of {seen} inside walls");
    }

    /// In the game there is a body for everybody, housed or not, and all work at their trade.
    #[test]
    fn the_games_people_are_all_there_and_at_work() {
        let mut st = sample();
        let sites = st.clear_for_game();
        let mut homes = Vec::new();
        let mut plots = sites.iter().filter(|s| !s.is_field());
        for purpose in [Purpose::Residential, Purpose::Residential, Purpose::Woodcutter, Purpose::Huntsman, Purpose::Fishery, Purpose::Church] {
            let s = plots.next().expect("a plot");
            if purpose == Purpose::Residential {
                homes.push(s.parcel);
            }
            st.set_parcel(s.parcel, ParcelState::sound(purpose, if purpose == Purpose::Residential { 45 } else { 100 }));
        }
        st.set_parcel(plots.next().expect("a plot").parcel, ParcelState::sound(Purpose::Church, 30));
        for purpose in [Purpose::Brewery, Purpose::Alehouse, Purpose::Workshop, Purpose::Blacksmith, Purpose::Schoolhouse, Purpose::CiderPress, Purpose::Bakery] {
            st.set_parcel(plots.next().expect("a plot").parcel, ParcelState::sound(purpose, 100));
        }
        for (s, purpose) in sites.iter().filter(|s| s.is_field() && st.parcels()[s.parcel].way_in.is_some()).map(|s| s.parcel).collect::<Vec<_>>().into_iter().zip([Purpose::Farmland, Purpose::Pasture, Purpose::Orchard, Purpose::Quarry, Purpose::Mine]) {
            st.set_parcel(s, ParcelState::sound(purpose, 100));
        }
        st.settle();
        let trades = [
            (Trade::None, None),
            (Trade::Farmer, Some(Act::Hoe)),
            (Trade::Herder, Some(Act::Stand)),
            (Trade::Woodcutter, Some(Act::Build)),
            (Trade::Hunter, Some(Act::Stand)),
            (Trade::Fisher, Some(Act::Stand)),
            (Trade::Priest, Some(Act::Talk)),
            (Trade::Builder, Some(Act::Build)),
            (Trade::TreeKeeper, Some(Act::Stand)),
            (Trade::Digger, Some(Act::Build)),
            (Trade::Miner, Some(Act::Build)),
            (Trade::Brewer, Some(Act::Stand)),
            (Trade::Bartender, Some(Act::Talk)),
            (Trade::Crafter, Some(Act::Build)),
            (Trade::Smith, Some(Act::Build)),
            (Trade::Teacher, Some(Act::Talk)),
            (Trade::CiderMaker, Some(Act::Build)),
            (Trade::Baker, Some(Act::Stand)),
        ];
        // Two of each, those from the ninth on after the others.
        let folk = (0..36u32).map(|k| Folk { id: mix(k, 3), trade: trades[if k < 16 { k as usize % 8 } else { k as usize / 2 }].0, home: homes.get(k as usize / 4).copied() });
        st.folk = Some(folk.collect());
        let life = Life::new(&st, &[]);
        let people: Vec<&Resident> = life.residents.iter().filter(|r| !r.dress.is_cat()).collect();
        assert_eq!(people.len(), 36, "28 of them without a house");
        assert!(life.keepers.is_empty());
        for f in st.folk.iter().flatten() {
            let r = people.iter().find(|r| r.id == f.id).expect("there");
            let Some((_, Some(act))) = trades.iter().find(|t| t.0 == f.trade) else { continue };
            // Long enough for some thirty rounds, as each is a draw of what to do.
            let seen: Vec<Citizen> = (0..2000).filter_map(|k| r.at(f64::from(k) * 9.0)).collect();
            assert!(seen.len() > 1500, "{:?} is indoors too much", f.trade);
            let at_it = seen.iter().filter(|c| c.act == *act).count();
            assert!(at_it * 6 > seen.len(), "{:?} at work {at_it} of {}", f.trade, seen.len());
        }
        let key = st.ways_key();
        st.folk.as_mut().expect("folk").pop();
        assert_ne!(st.ways_key(), key);
    }

    /// On real ground too: whoever works on a field or plot finds a way there.
    #[test]
    fn the_games_people_get_to_every_field_and_plot() {
        let scale = super::super::ScaleConfig::default();
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let rivers = super::super::extract_river_network(&world, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        let mut st = towns_of(&world, &scale, &rivers).remove(0);
        let sites = st.clear_for_game();
        let home = sites.iter().find(|s| !s.is_field()).expect("a plot").parcel;
        st.set_parcel(home, ParcelState::sound(Purpose::Residential, 45));
        let (mut found, mut all) = ([0, 0], [0, 0]);
        let uses = [
            (true, Purpose::Farmland, Trade::Farmer, Act::Hoe),
            (true, Purpose::Pasture, Trade::Herder, Act::Stand),
            (true, Purpose::Orchard, Trade::TreeKeeper, Act::Stand),
            (false, Purpose::Woodcutter, Trade::Woodcutter, Act::Build),
            (false, Purpose::Church, Trade::Priest, Act::Talk),
            (true, Purpose::Quarry, Trade::Digger, Act::Build),
            (true, Purpose::Mine, Trade::Miner, Act::Build),
            (false, Purpose::Bakery, Trade::Baker, Act::Stand),
            (false, Purpose::Brewery, Trade::Brewer, Act::Stand),
            (false, Purpose::Alehouse, Trade::Bartender, Act::Talk),
            (false, Purpose::Workshop, Trade::Crafter, Act::Build),
            (false, Purpose::Blacksmith, Trade::Smith, Act::Build),
            (false, Purpose::Schoolhouse, Trade::Teacher, Act::Talk),
            (false, Purpose::CiderPress, Trade::CiderMaker, Act::Build),
        ];
        for s in sites.iter().filter(|s| s.parcel != home).step_by(3) {
            for (_, purpose, trade, act) in uses.iter().filter(|u| u.0 == s.is_field()) {
                let before = st.parcels()[s.parcel].state;
                st.set_parcel(s.parcel, ParcelState::sound(*purpose, 100));
                st.settle();
                st.folk = Some(vec![Folk { id: 7, trade: *trade, home: Some(home) }]);
                let life = Life::new(&st, &[]);
                let p = &st.parcels()[s.parcel];
                let is_there = |at: DVec2| p.distance(at) < 3.0;
                let there = |r: &Resident| r.errands.iter().any(|e| matches!(e.task, Task::At(a, _) if a == *act) && is_there(e.way.point(1e9)));
                let ok = life.residents.iter().filter(|r| !r.dress.is_cat()).any(there);
                all[usize::from(s.is_field())] += 1;
                found[usize::from(s.is_field())] += usize::from(ok);
                st.set_parcel(s.parcel, before);
                st.settle();
            }
        }
        println!("found the way to {found:?} of {all:?} (plots, fields)");
        assert!(found[0] * 10 >= all[0] * 9 && found[1] * 10 >= all[1] * 7, "{found:?} of {all:?}");
    }

    /// Docks lie by water that carries boats, on nobody's land, and whoever works there gets out
    /// on the landing stage.
    #[test]
    fn fishers_get_to_every_dock() {
        let docks_of = |preset: &str| {
            let scale = super::super::config::ScaleConfig::default();
            let world = crate::world::generate(preset, 42, 6, 1, &crate::world::Shape::default()).unwrap();
            let rivers = super::super::extract_river_network(&world, &scale, super::super::MAX_RIVER_SEGMENTS).0;
            let ways = crate::waterways::of_world(&world, scale.cell_m, &rivers);
            let mut told = Vec::new();
            for (k, mut st) in towns_of(&world, &scale, &rivers).into_iter().enumerate() {
                st.clear_for_game();
                st.lay_small_plots(&world, scale.cell_m);
                let began = std::time::Instant::now();
                let docks = st.lay_docks(&world, scale.cell_m, &ways.waters);
                let took = began.elapsed().as_millis();
                let mut reached = 0;
                for d in &docks {
                    let (at, yaw) = st.parcels()[d.parcel].dock.expect("a landing stage");
                    assert!(ways.waters.haven(at, 170.0, 0.0).is_some(), "{preset} {k}: no water for boats");
                    let stage: Vec<DVec2> = (-5..=5).map(|j| at + DVec2::from_angle(yaw) * 2.5 * f64::from(j)).collect();
                    assert!(st.parcels().iter().enumerate().all(|(n, p)| n == d.parcel || stage.iter().all(|q| p.distance(*q) > 0.5)), "{preset} {k}: on somebody's land");
                    for b in st.houses().filter(|h| h.kind == Kind::Bridge).map(|h| deck(&h)) {
                        for q in &stage {
                            let q = *q - b.pos;
                            let (x, z) = (q.dot(DVec2::from_angle(b.yaw)), q.dot(DVec2::from_angle(b.yaw).perp()));
                            assert!(x.abs() > b.length * 0.5 || z.abs() > b.width * 0.5, "{preset} {k}: across a bridge");
                        }
                    }
                    st.set_parcel(d.parcel, ParcelState::sound(Purpose::Fishery, 100));
                    st.settle();
                    st.folk = Some(vec![Folk { id: 7, trade: Trade::Fisher, home: None }]);
                    let life = Life::new(&st, &[]);
                    let on_it = |r: &Resident| r.errands.iter().any(|e| e.way.point(1e9).distance(at) < 13.0);
                    reached += usize::from(life.residents.iter().filter(|r| !r.dress.is_cat()).any(on_it));
                    st.set_parcel(d.parcel, ParcelState::sound(Purpose::Residential, 0));
                    st.settle();
                }
                let stages: Vec<DVec2> = docks.iter().filter_map(|d| Some(st.parcels()[d.parcel].dock?.0)).collect();
                let grounds = super::super::grounds::within_reach(&world, &ways.waters, scale.cell_m, &stages);
                println!("{preset} village {k}: {} docks, {reached} reached, {} fishing grounds, {took} ms", docks.len(), grounds.len());
                told.push((docks.len(), reached, grounds.len()));
            }
            told
        };
        let all: Vec<_> = std::thread::scope(|s| {
            let runs = ["continents", "archipelago", "inland-sea", "frontier"].map(|p| s.spawn(move || docks_of(p)));
            runs.into_iter().flat_map(|r| r.join().unwrap()).collect()
        });
        let (docks, reached) = all.iter().fold((0, 0), |a, t| (a.0 + t.0, a.1 + t.1));
        assert_eq!(reached, docks, "a dock that nobody gets to");
        assert!(all.iter().filter(|t| t.0 > 0).count() * 2 >= all.len(), "{all:?}");
    }

    #[test]
    fn cats_sleep_hunt_and_have_one_parson() {
        let mut st = sample();
        st.grow(0.6);
        st.settle();
        let life = Life::new(&st, &[]);
        let cats: Vec<&Resident> = life.residents.iter().filter(|r| r.dress.is_cat()).collect();
        assert!(cats.len() > 4, "{} cats", cats.len());
        assert_eq!(cats.iter().filter(|c| c.dress == Dress::ParsonPuss).count(), 1);
        // Always about somewhere, and seen at each of their occupations.
        let acts: Vec<Act> = (0..200).flat_map(|k| cats.iter().map(move |c| c.at(f64::from(k) * 7.0).expect("a cat is never indoors").act)).collect();
        for act in [Act::Walk, Act::Nap, Act::Hunt, Act::Sit] {
            assert!(acts.contains(&act), "no cat at {act:?}");
        }
    }

    #[test]
    fn a_fed_fire_flares_and_sinks_back_without_a_jump() {
        let at = |s: f64| burning((s >= 0.0).then_some(s).into_iter());
        assert!(at(2.0) > at(-1.0) + 0.3, "{} after {}", at(2.0), at(-1.0));
        assert!(at(120.0) < at(-1.0) + 0.02);
        assert!((0..2000).all(|k| (at(f64::from(k) * 0.05 + 0.05) - at(f64::from(k) * 0.05)).abs() < 0.12));
        assert!(burning((0..50).map(|_| 1.0)) < 1.8, "however many come at once");
        // And people do come and feed it.
        let mut st = sample();
        st.grow(0.6);
        st.settle();
        let life = Life::new(&st, &[]);
        let heats: Vec<f64> = (0..600).map(|k| life.fire_heat(500.0 + f64::from(k))).collect();
        assert!(heats.iter().any(|h| *h > 1.15) && heats.iter().any(|h| *h < 1.0), "never fed, or never let sink");
    }

    /// They cut across plots, and still go through no hedge and no stream.
    #[test]
    fn people_cross_from_parcel_to_parcel() {
        let scale = super::super::ScaleConfig::default();
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let rivers = super::super::extract_river_network(&world, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        for (k, mut st) in towns_of(&world, &scale, &rivers).into_iter().enumerate() {
            st.grow(if k % 2 == 0 { 0.6 } else { 0.9 });
            st.settle();
            crosses(&st);
        }
    }

    fn crosses(st: &Settlement) {
        let from = std::time::Instant::now();
        let life = Life::new(st, &[]);
        println!("made in {:.1} ms", from.elapsed().as_secs_f64() * 1e3);
        let hedges: Vec<House> = st.houses().filter(|h| h.kind == Kind::Hedge).collect();
        let (mut steps, mut off, mut hedged, mut wet) = (0, 0, 0, 0);
        for e in life.residents.iter().flat_map(|r| &r.errands) {
            for k in 1..(e.way.length() / 3.0) as u32 {
                let p = e.way.point(f64::from(k) * 3.0);
                steps += 1;
                let street = |s: &super::super::settlement::Street| s.points.windows(2).any(|w| {
                    let d = w[1] - w[0];
                    let t = ((p - w[0]).dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0);
                    w[0].lerp(w[1], t).distance(p) < 6.0
                });
                off += usize::from(p.distance(st.hearth) > 40.0 && !st.streets().iter().any(street));
                hedged += usize::from(hedges.iter().any(|h| !misses(h, p, p, 0.0)));
                let dry = life.decks.iter().any(|d| d.holds(p)) || st.streams().iter().all(|(c, hw)| c.distance(p) > *hw);
                wet += usize::from(!dry);
            }
        }
        let walls: Vec<House> = st.houses().filter(|h| h.kind == Kind::Building || h.kind == Kind::Arcade && h.built < 1.0).collect();
        let ways = || life.residents.iter().flat_map(|r| &r.errands);
        let inside = |p: DVec2| walls.iter().any(|h| !misses(h, p, p, 0.0));
        let through = ways().filter(|e| (1..(e.way.length() / 2.0) as u32).any(|k| inside(e.way.point(f64::from(k) * 2.0)))).count();
        assert_eq!(through, 0, "errands through a building, of {}", ways().count());
        println!("{steps} steps: {off} off the streets, {hedged} in hedges, {wet} in water");
        let homes = st.houses().filter(|h| h.door && h.chimney && in_use(h)).count();
        println!("{homes} homes, {} residents", life.residents.len());
        if homes == 0 {
            return; // a place with no room for one
        }
        assert!(life.residents.len() > homes, "{} residents", life.residents.len());
        assert!(off * 12 > steps, "{off} of {steps} steps off the streets");
        assert!(hedged * 100 < steps && wet * 200 < steps, "{hedged} in hedges, {wet} in water, of {steps}");
    }

    /// One more house does not send everybody somewhere else.
    #[test]
    fn a_growing_village_keeps_its_habits() {
        let mut st = sample();
        st.grow(0.6);
        st.settle();
        let before = Life::new(&st, &[]);
        st.grow(0.62);
        st.settle();
        let after = Life::new(&st, &[]);
        let ends = |r: &Resident| r.errands.iter().map(|e| e.way.point(1e9)).collect::<Vec<_>>();
        let kept = before.residents.iter().filter(|r| after.residents.iter().any(|a| a.id == r.id && ends(a) == ends(r)));
        let (kept, all) = (kept.count(), before.residents.len());
        println!("{kept} of {all} keep to their errands");
        assert!(kept * 2 > all, "{kept} of {all} keep to their errands");
    }
}
