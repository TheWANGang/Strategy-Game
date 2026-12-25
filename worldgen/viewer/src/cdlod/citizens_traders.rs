//! Traders: people who carry goods sent from one village to another (citizens.rs, roads.rs).
//!
//! The game's goods go far faster than anybody walks: a day is over in seconds. So nobody
//! follows them. A loose line of people walks the road at an ordinary pace, all of it at all
//! times, and is shown only as far as the goods have come: it grows along the road behind them,
//! and is gone when they are delivered.
//!
//! Where each person is depends on the clock alone and never on the goods, so nobody jumps when
//! goods are sent, delivered or overtaken by others. As with travellers, whoever is on a stretch
//! of road is found by dividing: a view costs the people in it.
//!
//! Over a cart road goods go by cart instead (citizens_carts.rs): nobody carries them there.
//!
//! A merchant is somebody in particular, so they are where the game has them, with a few helpers
//! close behind. They cover the ground as fast as goods do, with the step of people who walk.

use glam::DVec2;

use super::citizens::{Act, Citizen, Crowd, Deck, Dress, Footing, Load, Route, mix, share};
use super::citizens_carts::Line;
use super::citizens_roads::{stretches, way_by};
use super::citizens_village::Life;
use super::roads::Road;

/// From one person to the next in a line, on average (m).
const APART_M: f64 = 47.0;
/// How far back from their even place somebody may walk, as a part of that. Two are then
/// 40 to 54 m apart; and as each kind of goods has a line of its own, a fourth of the way behind
/// the one before, people of two lines are never closer than 4.7 m.
const UNEVEN: f64 = 0.15;

/// What is carried. Each looks different from afar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freight {
    Grain,
    Wood,
    Meat,
    Fruit,
}

impl Freight {
    pub const ALL: [Self; 4] = [Self::Grain, Self::Wood, Self::Meat, Self::Fruit];

    /// What they carry it in, and who they are.
    fn look(self) -> (Load, Dress) {
        match self {
            Self::Grain => (Load::Sack, Dress::Farmer),
            Self::Wood => (Load::Wood, Dress::Builder),
            // What shows over the basket's rim is red, and a trader has a white apron.
            Self::Meat => (Load::Basket, Dress::Trader),
            Self::Fruit => (Load::Basket, Dress::Village),
        }
    }

    /// What a cart is loaded with: sacks, logs, casks or crates (art/wagons.wgsl).
    pub fn on_a_cart(self) -> Load {
        match self {
            Self::Grain => Load::Sack,
            Self::Wood => Load::Wood,
            Self::Meat => Load::Basket,
            Self::Fruit => Load::Case,
        }
    }

    /// How far the line for these goods is behind the first, as a part of what lies between two in it.
    pub fn behind(self) -> f64 {
        f64::from(self as u32) / Self::ALL.len() as f64
    }
}

/// One shipment on its way, as told by the game each frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Consignment {
    /// The settlements it goes through, first and last included.
    pub towns: Vec<usize>,
    /// How much of the way it has come, 0 to 1.
    pub share: f64,
    pub freight: Freight,
}

/// A merchant and their helpers, as told by the game each frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Caravan {
    pub id: u32,
    /// The settlements they go through, first and last included.
    pub towns: Vec<usize>,
    /// How much of the way they have come, 0 to 1.
    pub share: f64,
    /// The market where they stand about, if they are in a village.
    pub market: Option<DVec2>,
    pub laden: bool,
}

/// How many go with a merchant, them included, and how far apart (m).
const PARTY: u32 = 4;
const PARTY_APART_M: f64 = 2.6;
/// How far from the middle of a market they stand (m).
const MARKET_M: f64 = 5.0;

pub struct Traders {
    ways: Vec<Way>,
    /// The carts on each side of the cart roads on these ways, and which road and way along it.
    carts: Vec<((usize, bool), Line)>,
}

/// A way that goods are sent, in one direction.
struct Way {
    towns: Vec<usize>,
    seed: u32,
    /// Everybody's on this way, so that nobody catches up with the next.
    speed: f64,
    /// From the street's end at the first village to the street's end at the last.
    route: Route,
    decks: Vec<Deck>,
    /// Middle, radius, and how far along it starts and ends.
    stretches: Vec<(DVec2, f64, f64, f64)>,
    /// The cart roads on it: which, whether back along it, and how far along the way it starts and ends.
    by_cart: Vec<(usize, bool, f64, f64)>,
}

impl Traders {
    /// Works out the ways, when roads, lives or the set of (towns) routes change. `lives`: each
    /// settlement's, made with its [`gates`](super::citizens_roads::gates). Ways that no road
    /// follows are left out.
    pub fn new(roads: &[Road], lives: &[Life], ways: &[Vec<usize>]) -> Self {
        let mut found: Vec<Way> = Vec::new();
        for towns in ways {
            if !found.iter().any(|w| w.towns == *towns) {
                found.extend(Way::new(roads, lives, towns));
            }
        }
        let mut carts: Vec<((usize, bool), Line)> = Vec::new();
        for (k, back, ..) in found.iter().flat_map(|w| &w.by_cart) {
            if !carts.iter().any(|(road, _)| *road == (*k, *back)) {
                carts.push(((*k, *back), Line::new(&roads[*k], *back)));
            }
        }
        Self { ways: found, carts }
    }

    /// Adds whoever is in view.
    pub fn people(&self, goods: &[Consignment], crowd: &mut Crowd) {
        for way in &self.ways {
            for freight in Freight::ALL {
                // Goods of a kind share a line, which is as long as the foremost need.
                let same = goods.iter().filter(|g| g.freight == freight && g.towns == way.towns);
                let come = same.map(|g| g.share).fold(0.0, f64::max).min(1.0);
                way.people(freight, come * way.route.length(), crowd);
            }
        }
        for (road, line) in &self.carts {
            for freight in Freight::ALL {
                // Whatever way they are on, all with these goods are in one line.
                let come = goods.iter().filter(|g| g.freight == freight).filter_map(|g| {
                    let way = self.ways.iter().find(|w| w.towns == g.towns)?;
                    let (.., from, to) = way.by_cart.iter().find(|c| (c.0, c.1) == *road)?;
                    Some((g.share.min(1.0) * way.route.length() - from) / (to - from))
                });
                line.carts(freight, come.fold(0.0, f64::max).min(1.0), crowd);
            }
        }
    }

    /// Adds the merchants in view.
    pub fn merchants(&self, all: &[Caravan], crowd: &mut Crowd) {
        for c in all {
            if let Some(market) = c.market {
                (0..PARTY).for_each(|k| crowd.add(&c.at_market(market, k)));
            } else if let Some(way) = self.ways.iter().find(|w| w.towns == c.towns) {
                let time_s = crowd.time_s;
                (0..PARTY).filter_map(|k| way.merchant(c, k, time_s)).for_each(|c| crowd.add(&c));
            }
        }
    }
}

impl Caravan {
    /// The `k`-th of the party, standing with the others about the middle of a market.
    fn at_market(&self, market: DVec2, k: u32) -> Citizen {
        let id = mix(mix(2_900, self.id), k);
        // Each party has its own quarter, as far as there are.
        let angle = f64::from(self.id) * 1.6 + f64::from(k) * 0.4;
        let out = DVec2::from_angle(angle);
        let pos = market + out * (MARKET_M + 0.8 * share(id, 7));
        self.member(k, pos, -out, Footing::Ground, Act::Stand, 0.0)
    }

    fn member(&self, k: u32, pos: DVec2, ahead: DVec2, footing: Footing, act: Act, walked: f64) -> Citizen {
        Citizen {
            id: mix(mix(2_900, self.id), k),
            pos,
            ahead,
            footing,
            act,
            load: match (self.laden, k) {
                (true, 0) => Load::Pack,
                (true, _) => Load::Sack,
                (false, _) => Load::Staff,
            },
            dress: if k == 0 { Dress::Pedlar } else { Dress::Wayfarer },
            child: false,
            walked,
            pace: 1.0,
        }
    }
}

impl Way {
    fn new(roads: &[Road], lives: &[Life], towns: &[usize]) -> Option<Self> {
        let by: Option<Vec<usize>> = towns.windows(2).map(|w| road_between(roads, w[0], w[1])).collect();
        let by = by?;
        let (route, decks) = way_by(roads, lives, *towns.first()?, &by)?;
        let mut way = Self::along(towns, route, decks);
        for (n, k) in by.iter().enumerate().filter(|(_, k)| roads[**k].is_cart_road()) {
            let to = way_by(roads, lives, towns[0], &by[..=n])?.0.length();
            way.by_cart.push((*k, roads[*k].towns[0] != towns[n], to - roads[*k].length(), to));
        }
        Some(way)
    }

    fn along(towns: &[usize], route: Route, decks: Vec<Deck>) -> Self {
        // From the villages alone: whoever is on the road stays there when one of them grows.
        let seed = towns.iter().fold(1_700, |seed, t| mix(seed, *t as u32));
        let speed = 2.2 + 0.6 * share(seed, 1);
        Self { towns: towns.to_vec(), seed, speed, stretches: stretches(&route), route, decks, by_cart: Vec::new() }
    }

    /// Adds those in view with goods of one kind, which have come `front_m` along.
    fn people(&self, freight: Freight, front_m: f64, crowd: &mut Crowd) {
        for (middle, r, a, b) in &self.stretches {
            let b = b.min(front_m);
            if *a >= b || !crowd.sees(*middle, *r) {
                continue;
            }
            // Places in the line, counted back from whoever is at the start of the way.
            let place = |s: f64| (self.speed * crowd.time_s - s) / APART_M - freight.behind();
            for k in (place(b) - UNEVEN).floor() as i64..=place(*a).floor() as i64 {
                let s = self.along_m(freight, k, crowd.time_s);
                let by_cart = self.by_cart.iter().any(|(.., from, to)| (*from..*to).contains(&s));
                if (*a..b).contains(&s) && !by_cart {
                    crowd.add(&self.trader(freight, k, s));
                }
            }
        }
    }

    /// The `k`-th of a merchant's party, the merchant first, if they have set out already.
    fn merchant(&self, c: &Caravan, k: u32, time_s: f64) -> Option<Citizen> {
        let s = self.route.length() * c.share.clamp(0.0, 1.0) - f64::from(k) * PARTY_APART_M;
        if s < 0.0 {
            return None;
        }
        let (pos, ahead) = self.route.walk(s, 0.6 + 0.8 * share(mix(c.id, k), 7));
        let deck = self.decks.iter().find(|d| d.holds(pos));
        let footing = deck.map_or(Footing::Ground, |d| Footing::Bridge(*d));
        Some(c.member(k, pos, ahead, footing, Act::Walk, self.speed * time_s))
    }

    /// Who is the `k`-th in the line for these goods.
    fn id(&self, freight: Freight, k: i64) -> u32 {
        mix(mix(self.seed, freight as u32), k as u32)
    }

    /// How far along the way they are (m): before its start or past its end, they are not there.
    fn along_m(&self, freight: Freight, k: i64, time_s: f64) -> f64 {
        let place = k as f64 + freight.behind() + UNEVEN * share(self.id(freight, k), 60);
        self.speed * time_s - place * APART_M
    }

    fn trader(&self, freight: Freight, k: i64, s: f64) -> Citizen {
        let id = self.id(freight, k);
        let (load, dress) = freight.look();
        // To the right of the road, so those who come the other way pass on the other side.
        let (pos, ahead) = self.route.walk(s, 0.6 + share(id, 7));
        let deck = self.decks.iter().find(|d| d.holds(pos));
        Citizen {
            id,
            pos,
            ahead,
            footing: deck.map_or(Footing::Ground, |d| Footing::Bridge(*d)),
            act: Act::Walk,
            load,
            // Here and there a pedlar has taken some along.
            dress: if share(id, 62) < 0.2 { Dress::Pedlar } else { dress },
            child: false,
            walked: s,
            pace: 1.0,
        }
    }
}

/// The shortest road from one settlement straight to another.
fn road_between(roads: &[Road], from: usize, to: usize) -> Option<usize> {
    let joins = |r: &Road| r.towns == [from, to] || r.towns == [to, from];
    let these = roads.iter().enumerate().filter(|(_, r)| from != to && joins(r));
    these.min_by(|a, b| a.1.length().total_cmp(&b.1.length())).map(|(k, _)| k)
}

#[cfg(test)]
mod tests {
    use glam::DVec3;

    use super::super::citizens_roads::gates;
    use super::super::config::{FloatingOrigin, ScaleConfig};
    use super::super::river_sdf::extract_river_network;
    use super::super::roads;
    use super::super::settlement::tests::towns_of;
    use super::*;

    fn way(towns: &[usize]) -> Way {
        let mut points: Vec<DVec2> = (0..=300).map(|k| DVec2::new(f64::from(k) * 14.0, 40.0 * (f64::from(k) * 0.05).sin())).collect();
        if towns[0] > towns[1] {
            points.reverse();
        }
        Way::along(towns, Route::new(points), Vec::new())
    }

    fn goods(towns: &[usize], share: f64, freight: Freight) -> Consignment {
        Consignment { towns: towns.to_vec(), share, freight }
    }

    fn crowd(at: DVec2, half_width_m: f32, time_s: f64) -> Crowd {
        let at = DVec3::new(at.x, 0.0, at.y);
        Crowd::new(at, half_width_m, 0.05, time_s, FloatingOrigin::snapped(at, 16.0))
    }

    /// Everybody in a line up to `front_m`, found by looking at each person in turn.
    fn everybody(w: &Way, freight: Freight, front_m: f64, time_s: f64) -> Vec<(i64, f64)> {
        let first = (w.speed * time_s / APART_M) as i64;
        let most = (w.route.length() / APART_M) as i64;
        let all = (first - most - 5..=first + 5).map(|k| (k, w.along_m(freight, k, time_s)));
        all.filter(|(_, s)| (0.0..front_m).contains(s)).collect()
    }

    #[test]
    fn a_trader_walks_the_whole_way_without_a_jump() {
        let w = way(&[0, 1]);
        let k = 40;
        let start = w.speed.recip() * (k as f64 + 1.0) * APART_M;
        let mut last: Option<Citizen> = None;
        let mut steps = 0;
        for j in 0..(w.route.length() / w.speed / 0.1) as u32 {
            let s = w.along_m(Freight::Wood, k, start + f64::from(j) * 0.1);
            if !(0.0..w.route.length()).contains(&s) {
                continue;
            }
            let now = w.trader(Freight::Wood, k, s);
            if let Some(last) = last {
                let step = now.pos.distance(last.pos);
                assert!((0.15..0.35).contains(&step), "{step} m in a tenth of a second");
                assert!((now.walked - last.walked - w.speed * 0.1).abs() < 1e-6);
                assert!(now.ahead.dot(last.ahead) > 0.99);
                assert_eq!((now.id, now.load, now.dress), (last.id, last.load, last.dress));
            }
            last = Some(now);
            steps += 1;
        }
        assert!(f64::from(steps) * 0.1 * w.speed > w.route.length() * 0.9);
    }

    #[test]
    fn the_line_grows_behind_the_goods() {
        let t = Traders { ways: vec![way(&[0, 1])], carts: Vec::new() };
        let length = t.ways[0].route.length();
        let count = |share: f64| {
            let mut c = crowd(DVec2::new(2_100.0, 0.0), 5_000.0, 9_000.0);
            t.people(&[goods(&[0, 1], share, Freight::Grain)], &mut c);
            c.people.len()
        };
        assert_eq!(count(0.0), 0);
        let mut last = 0;
        for k in 1..=10 {
            let share = f64::from(k) / 10.0;
            let now = count(share);
            assert!(now > last, "{now} after {last}");
            assert_eq!(now, everybody(&t.ways[0], Freight::Grain, share * length, 9_000.0).len(), "nobody beyond the front");
            last = now;
        }
        assert_eq!(count(7.0), last);
        assert_eq!(count(f64::NAN), 0);
        let even = length / APART_M;
        assert!((last as f64 - even).abs() < 3.0, "{last}, not {even}");
    }

    /// Dividing finds everybody that looking at each person in turn would find.
    #[test]
    fn nobody_in_view_is_missed() {
        let t = Traders { ways: vec![way(&[0, 1])], carts: Vec::new() };
        let w = &t.ways[0];
        for (x, time) in [(0.0, 9_000.0), (900.0, 12_345.0), (2_100.0, 3.0), (2_500.0, 50_000.0), (4_200.0, 7_777.0)] {
            for freight in Freight::ALL {
                let at = DVec2::new(x, 0.0);
                let (mut found, mut all) = (crowd(at, 120.0, time), crowd(at, 120.0, time));
                t.people(&[goods(&[0, 1], 0.6, freight)], &mut found);
                for (k, s) in everybody(w, freight, 0.6 * w.route.length(), time) {
                    all.add(&w.trader(freight, k, s));
                }
                let bytes = |c: &Crowd| {
                    let mut each: Vec<Vec<u8>> = c.people.iter().map(|p| bytemuck::bytes_of(p).to_vec()).collect();
                    each.sort();
                    each
                };
                assert_eq!(bytes(&found), bytes(&all), "at {x}");
                assert_eq!(all.people.is_empty(), x > 4_000.0, "at {x}");
            }
        }
    }

    #[test]
    fn goods_on_one_way_keep_their_people_apart() {
        let w = way(&[0, 1]);
        for time in [0.0, 1_234.5, 80_000.0] {
            let line = |f: Freight| everybody(&w, f, w.route.length(), time);
            for f in Freight::ALL {
                for two in line(f).windows(2) {
                    let gap = two[0].1 - two[1].1;
                    assert!((35.0..60.0).contains(&gap), "{gap} m apart");
                }
            }
            let mut all: Vec<f64> = Freight::ALL.into_iter().flat_map(line).map(|(_, s)| s).collect();
            all.sort_by(f64::total_cmp);
            assert!(all.windows(2).all(|two| two[1] - two[0] > 3.5));
        }
        // A second load of the same goes along with the first.
        let t = Traders { ways: vec![w], carts: Vec::new() };
        let count = |goods: &[Consignment]| {
            let mut c = crowd(DVec2::new(2_100.0, 0.0), 5_000.0, 500.0);
            t.people(goods, &mut c);
            c.people.len()
        };
        let (near, far) = (goods(&[0, 1], 0.3, Freight::Meat), goods(&[0, 1], 0.8, Freight::Meat));
        assert_eq!(count(&[near, far.clone()]), count(&[far]));
    }

    #[test]
    fn a_merchant_is_where_the_game_has_them() {
        let t = Traders { ways: vec![way(&[0, 1])], carts: Vec::new() };
        let length = t.ways[0].route.length();
        let caravan = |to: usize, share: f64, market| Caravan { id: 1, towns: vec![0, to], share, market, laden: true };
        let party = |share: f64| {
            let c = caravan(1, share, None);
            (0..PARTY).filter_map(|k| t.ways[0].merchant(&c, k, 9_000.0)).collect::<Vec<_>>()
        };
        assert_eq!(party(0.0).len(), 1, "the others follow");
        for share in [0.3, 0.7, 1.0] {
            let all = party(share);
            assert_eq!(all.len(), PARTY as usize);
            assert!(all[0].pos.distance(t.ways[0].route.walk(length * share, 0.0).0) < 2.0);
            assert!(all.windows(2).all(|w| w[0].pos.distance(w[1].pos) > 1.5));
        }
        let at = DVec2::new(2_100.0, 0.0);
        let count = |c: Caravan| {
            let mut crowd = crowd(at, 5_000.0, 100.0);
            t.merchants(&[c], &mut crowd);
            crowd.people.len()
        };
        assert_eq!(count(caravan(1, 0.5, None)), PARTY as usize);
        assert_eq!(count(caravan(7, 0.5, None)), 0, "nobody knows that way");
        // In a village they are at the market, whatever the way there.
        let c = caravan(7, 1.0, Some(at));
        assert_eq!(count(c.clone()), PARTY as usize);
        let all: Vec<Citizen> = (0..PARTY).map(|k| c.at_market(at, k)).collect();
        assert!(all.iter().all(|p| p.act == Act::Stand && p.pos.distance(at) < 6.0));
        assert!(all.windows(2).all(|w| w[0].pos.distance(w[1].pos) > 1.0));
    }

    #[test]
    fn those_who_meet_keep_to_opposite_sides() {
        let (there, back) = (way(&[0, 1]), way(&[1, 0]));
        let length = there.route.length();
        for k in 1..200 {
            let s = length * f64::from(k) / 200.0;
            let middle = there.route.walk(s, 0.0).0;
            let a = there.trader(Freight::Grain, i64::from(k), s);
            let b = back.trader(Freight::Grain, i64::from(k), length - s);
            assert!(a.ahead.dot(b.ahead) < -0.99);
            let side = |c: &Citizen| (c.pos - middle).dot(a.ahead.perp());
            assert!(side(&a) > 0.3 && side(&b) < -0.3, "{} and {}", side(&a), side(&b));
        }
    }

    /// Over the roads of a real map, by way of a village between.
    #[test]
    fn ways_join_up_and_unknown_ones_are_skipped() {
        let scale = ScaleConfig::default();
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let (segs, ..) = extract_river_network(&world, &scale, 65_536);
        let mut towns = towns_of(&world, &scale, &segs);
        let roads = roads::plan(&world, scale.cell_m, &segs, &mut towns);
        for st in &mut towns {
            st.show_ways_out(true);
            st.settle();
        }
        let lives: Vec<Life> = towns.iter().enumerate().map(|(k, st)| Life::new(st, &gates(&roads, k))).collect();
        let next = |at: usize| roads.iter().filter_map(move |r| r.towns.iter().position(|t| *t == at).map(|end| r.towns[1 - end]));
        let far: Vec<Vec<usize>> = (0..towns.len())
            .flat_map(|a| next(a).flat_map(move |b| next(b).filter(move |c| *c != a).map(move |c| vec![a, b, c])))
            .collect();
        assert!(!far.is_empty(), "no way through a village");
        let t = Traders::new(&roads, &lives, &far);
        assert!(!t.ways.is_empty());
        println!("{} of {} ways", t.ways.len(), far.len());
        for w in &t.ways {
            let length = w.route.length();
            let mut last = w.trader(Freight::Grain, 0, 0.0).pos;
            for k in 1..=length as u32 {
                let now = w.trader(Freight::Grain, 0, f64::from(k)).pos;
                assert!(now.distance(last) < 3.0, "{:?} jumps {} m at {k}", w.towns, now.distance(last));
                last = now;
            }
        }
        let joined = |a: usize, b: usize| road_between(&roads, a, b).is_some();
        let apart = (0..towns.len()).flat_map(|a| (0..towns.len()).map(move |b| (a, b))).find(|(a, b)| a != b && !joined(*a, *b));
        let mut unknown = vec![vec![], vec![0], vec![0, 0], vec![0, 9_999], vec![9_999, 0], vec![9_999]];
        unknown.extend(apart.map(|(a, b)| vec![a, b]));
        assert!(Traders::new(&roads, &lives, &unknown).ways.is_empty());
        assert!(Traders::new(&roads, &[], &far).ways.is_empty(), "nothing known of the villages");
        // Goods on a way nobody worked out are not shown.
        let mut c = crowd(lives[far[0][0]].middle, 5_000.0, 100.0);
        t.people(&[goods(&[0, 9_999], 0.5, Freight::Wood), goods(&[], 0.5, Freight::Wood)], &mut c);
        assert!(c.people.is_empty());
    }
}
