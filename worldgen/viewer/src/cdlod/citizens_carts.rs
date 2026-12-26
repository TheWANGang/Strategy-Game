//! Ox carts on the cart roads (citizens.rs, art/wagons.wgsl): what goods go by there instead of on
//! traders' backs (citizens_traders.rs).
//!
//! They are for show, as traders are: a loose line of carts goes along each side of the road at
//! an ox's pace, all of it at all times, and is seen only as far as goods of its kind have come. A line
//! belongs to its road and not to a way over several, so whatever is sent where, carts on one side
//! of a road all go at one pace and never meet. None leaves the road: they are first seen at one
//! end of it and last at the other.
//!
//! A team is a cart, two oxen abreast before it and whoever leads them, all set on the same line
//! at their own distance along it, so on a bend the oxen turn first and the cart follows its pole.

use glam::DVec2;

use super::citizens::{Act, Citizen, Crowd, Deck, Dress, Footing, Load, Route, WAGON_M, mix, share};
use super::citizens_roads::stretches;
use super::citizens_traders::Freight;
use super::citizens_village::deck;
use super::roads::Road;

/// An ox's pace (m/s): people on foot overtake them.
const SPEED: f64 = 1.9;
/// From one cart to the next with the same goods, on average (m), and how far back from there
/// one may be, as a part of that. Each kind of goods is a fourth of the way behind the one before.
const APART_M: f64 = 100.0;
const UNEVEN: f64 = 0.05;
/// Their side of the road (m), and the same on a bridge.
const LANE_M: f64 = 2.3;
const BRIDGE_LANE_M: f64 = 1.4;
/// They come to a bridge, and leave it, as straight as it lies for this far (m), and turn in to that over
/// so many more.
const STRAIGHT_M: f64 = 2.0;
const TURN_IN_M: f64 = 6.0;
/// From the cart's middle (m): its axles (`WAGON_AXLE` in art/wagons.wgsl), the oxen, their
/// yoke (`POLE` there), who leads, and its back end.
const AXLE_M: f64 = 0.3 * WAGON_M;
const OXEN_M: f64 = 5.3;
const YOKE_M: f64 = 1.03 * WAGON_M;
const LEADER_M: f64 = 9.6;
const BACK_M: f64 = 3.6;
/// Each ox from the pole (m).
const ABREAST_M: f64 = 0.95;

/// The carts on one side of a road.
pub struct Line {
    seed: u32,
    route: Route,
    decks: Vec<Deck>,
    /// Middle, radius, and how far along it starts and ends.
    stretches: Vec<(DVec2, f64, f64, f64)>,
}

/// Cuts the corners of a line, keeping its ends.
fn rounded(line: &[DVec2]) -> Vec<DVec2> {
    let (Some(first), Some(last)) = (line.first(), line.last()) else { return Vec::new() };
    let cut = line.windows(2).flat_map(|w| [w[0].lerp(w[1], 0.25), w[0].lerp(w[1], 0.75)]);
    std::iter::once(*first).chain(cut).chain([*last]).collect()
}

impl Line {
    /// Those who go from its start to its end, or back.
    pub fn new(road: &Road, back: bool) -> Self {
        let mut points = road.points.clone();
        if back {
            points.reverse();
        }
        let seed = mix(mix(road.towns[0] as u32, road.towns[1] as u32), 0xCA47 + u32::from(back));
        Self::along(&Route::new(points), road.bridges.iter().map(deck).collect(), seed)
    }

    fn along(road: &Route, decks: Vec<Deck>, seed: u32) -> Self {
        let n = (road.length() / 4.0).ceil().max(1.0) as u32;
        let steps = (0..=n).map(|k| {
            let (p, ahead) = road.walk(road.length() * f64::from(k) / f64::from(n), 0.0);
            // Over to the middle for a bridge, in good time, and straight across it.
            let to = |d: &Deck| p.distance(d.pos) - d.length * 0.5;
            let near = decks.iter().min_by(|a, b| to(a).total_cmp(&to(b)));
            let off = near.map_or(f64::INFINITY, to);
            let t = ((off - 20.0) / 25.0).clamp(0.0, 1.0);
            let on = p + ahead.perp() * (BRIDGE_LANE_M + (LANE_M - BRIDGE_LANE_M) * t * t * (3.0 - 2.0 * t));
            let Some(d) = near.filter(|_| off < STRAIGHT_M + TURN_IN_M) else { return on };
            let along = DVec2::from_angle(d.yaw) * DVec2::from_angle(d.yaw).dot(ahead).signum();
            let over = d.pos + along * along.dot(p - d.pos) + along.perp() * BRIDGE_LANE_M;
            over.lerp(on, ((off - STRAIGHT_M) / TURN_IN_M).clamp(0.0, 1.0))
        });
        let route = Route::new((0..3).fold(steps.collect(), |l: Vec<DVec2>, _| rounded(&l)));
        Self { seed, stretches: stretches(&route), route, decks }
    }

    /// Adds the carts in view with goods of one kind, which have come a `share` of the road.
    pub fn carts(&self, freight: Freight, share: f64, crowd: &mut Crowd) {
        if share.is_nan() {
            return;
        }
        let front = (self.route.length() * share).min(self.route.length() - LEADER_M);
        for (middle, r, a, b) in &self.stretches {
            let (a, b) = (a.max(BACK_M), b.min(front));
            if a >= b || !crowd.sees(*middle, *r) {
                continue;
            }
            let place = |s: f64| (SPEED * crowd.time_s - s) / APART_M - freight.behind();
            for k in (place(b) - UNEVEN).floor() as i64..=place(a).floor() as i64 {
                let s = self.along_m(freight, k, crowd.time_s);
                if (a..b).contains(&s) && crowd.sees(self.route.point(s), 15.0) {
                    self.team(freight, k, s).iter().for_each(|c| crowd.add(c));
                }
            }
        }
    }

    fn id(&self, freight: Freight, k: i64) -> u32 {
        mix(mix(self.seed, freight as u32), k as u32)
    }

    fn along_m(&self, freight: Freight, k: i64, time_s: f64) -> f64 {
        SPEED * time_s - (k as f64 + freight.behind() + UNEVEN * share(self.id(freight, k), 60)) * APART_M
    }

    /// The `k`-th cart with these goods, `s` metres along: the cart first.
    fn team(&self, freight: Freight, k: i64, s: f64) -> [Citizen; 4] {
        let id = self.id(freight, k);
        let walk = |s: f64| self.route.walk(s, 0.0);
        let (front, back) = (walk(s + AXLE_M).0, walk(s - AXLE_M).0);
        let ahead = (front - back).normalize_or(DVec2::X);
        let base = Citizen {
            id,
            pos: (front + back) * 0.5,
            ahead,
            footing: Footing::Ground,
            act: Act::Walk,
            load: freight.on_a_cart(),
            dress: Dress::Wagon,
            child: false,
            walked: s,
            // Of a cart this says how far its pole is turned.
            pace: ahead.angle_to(walk(s + YOKE_M).0 - front),
        };
        // Both oxen are of one breed, red or Highland for the most part.
        let breed = [0, 0, 2, 2, 1][(share(id, 2) * 4.999) as usize];
        let ox = |n: u32, side: f64| {
            let (p, ahead) = walk(s + OXEN_M);
            let own = share(id, 5 + n) * 1.4; // they do not keep step
            Citizen { id: mix(id, n) & !3 | breed, pos: p + ahead.perp() * side * ABREAST_M, ahead, load: Load::None, dress: Dress::Bull, walked: s + own, pace: 1.0, ..base }
        };
        let (pos, ahead) = walk(s + LEADER_M);
        let leader = Citizen { id: mix(id, 3), pos, ahead, load: Load::Staff, dress: Dress::Farmer, pace: 1.0, ..base };
        [base, ox(1, -1.0), ox(2, 1.0), leader].map(|c| {
            let on = self.decks.iter().find(|d| d.holds(c.pos));
            Citizen { footing: on.map_or(Footing::Ground, |d| Footing::Bridge(*d)), ..c }
        })
    }
}

/// Where the `n`-th cart of all is, for the headless tools: those with grain, a road at a time.
#[cfg(not(target_arch = "wasm32"))]
pub fn site(roads: &[Road], n: usize, time_s: f64) -> Option<DVec2> {
    let of = |l: Line| {
        let first = (SPEED * time_s / APART_M) as i64;
        let all = (first - (l.route.length() / APART_M) as i64 - 1..=first).rev();
        let on: Vec<DVec2> = all.map(|k| l.along_m(Freight::Grain, k, time_s)).filter(|s| (50.0..l.route.length() - 50.0).contains(s)).map(|s| l.route.point(s)).collect();
        on
    };
    roads.iter().filter(|r| r.is_cart_road()).flat_map(|r| of(Line::new(r, false))).nth(n)
}

#[cfg(test)]
mod tests {
    use super::super::roads::{CART_ROAD_HALF_M, GREAT_ROAD_HALF_M};
    use super::*;

    fn some() -> Vec<Line> {
        let one = |i: u32| {
            let bend = f64::from(i) * 12.0;
            let way = Route::new((0..=90).map(|k| DVec2::new(f64::from(k) * 14.0, bend * (f64::from(k) * 0.11).sin())).collect());
            let (p, ahead) = way.walk(600.0, 0.0);
            let bridge = Deck { pos: p, yaw: ahead.to_angle(), length: 18.0, width: 6.4, hump: 0.8, jetty: false };
            Line::along(&way, vec![bridge], 1 + i)
        };
        (0..4).map(one).collect()
    }

    /// Every place a cart comes to on the way, a little at a time.
    fn drive(l: &Line, step: f64) -> impl Iterator<Item = [Citizen; 4]> + '_ {
        let n = ((l.route.length() - LEADER_M - BACK_M) / step) as u32;
        (0..n).map(move |i| l.team(Freight::Grain, 7, BACK_M + f64::from(i) * step))
    }

    #[test]
    fn a_team_goes_without_jumps_or_spins() {
        for l in some() {
            let mut last: Option<[Citizen; 4]> = None;
            for now in drive(&l, 0.2) {
                for (a, b) in last.iter().flatten().zip(&now) {
                    assert!(a.pos.distance(b.pos) < 0.45 && a.ahead.angle_to(b.ahead).abs() < 0.12, "at {}", a.walked);
                }
                last = Some(now);
            }
        }
    }

    #[test]
    fn the_cart_follows_its_oxen() {
        for l in some() {
            for [cart, a, b, leader] in drive(&l, 1.0) {
                assert!(cart.pace.abs() < 0.75, "the pole is turned {}", cart.pace);
                let yoke = cart.pos + cart.ahead * AXLE_M + DVec2::from_angle(cart.pace).rotate(cart.ahead) * (YOKE_M - AXLE_M);
                let necks = (a.pos + b.pos) * 0.5 + a.ahead * (YOKE_M - OXEN_M);
                assert!(yoke.distance(necks) < 0.6, "the yoke is {} m off their necks", yoke.distance(necks));
                assert!(leader.pos.distance(a.pos) > 3.0);
            }
        }
    }

    /// Those with other goods, and those with the same.
    #[test]
    fn carts_on_one_side_keep_apart() {
        for l in some() {
            for time in [0.0, 777.0, 90_000.0] {
                let first = (SPEED * time / APART_M) as i64;
                let mut at: Vec<f64> = Freight::ALL.into_iter().flat_map(|f| (first - 15..first + 15).map(move |k| (f, k))).map(|(f, k)| l.along_m(f, k, time)).collect();
                at.sort_by(f64::total_cmp);
                assert!(at.windows(2).all(|w| w[1] - w[0] > LEADER_M + BACK_M + 5.0));
            }
        }
    }

    #[test]
    fn they_come_as_far_as_the_goods() {
        let l = &some()[1];
        let count = |share: f64| {
            let at = glam::DVec3::new(630.0, 0.0, 0.0);
            let mut c = Crowd::new(at, 3_000.0, 0.05, 9_000.0, super::super::config::FloatingOrigin::snapped(at, 16.0));
            Freight::ALL.into_iter().for_each(|f| l.carts(f, share, &mut c));
            c.people.len()
        };
        assert_eq!((count(0.0), count(f64::NAN)), (0, 0));
        assert!(count(0.5) > 0 && count(1.0) > count(0.5));
        assert_eq!(count(1.0) % 4, 0, "whole teams");
    }

    /// Over the roads of a real map: every wheel and hoof stays on the road, or on a bridge.
    #[test]
    fn carts_never_leave_the_road() {
        let scale = super::super::ScaleConfig::default();
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let rivers = super::super::extract_river_network(&world, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        let mut towns = super::super::settlement::tests::towns_of(&world, &scale, &rivers);
        let roads = super::super::roads::plan(&world, scale.cell_m, &rivers, &mut towns);
        assert!(!roads.is_empty());
        for (r, back) in roads.iter().flat_map(|r| [(r, false), (r, true)]) {
            let off = |p: DVec2| {
                let to = |w: &[DVec2]| {
                    let d = w[1] - w[0];
                    p.distance(w[0] + d * ((p - w[0]).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0))
                };
                r.points.windows(2).map(to).fold(f64::INFINITY, f64::min)
            };
            let l = Line::new(r, back);
            for [cart, a, b, leader] in drive(&l, 1.0) {
                // (The ends of a bridge lie on the bank, where there is ground beside them.)
                let wheel = |x: f64, z: f64| cart.pos + cart.ahead * x * AXLE_M + cart.ahead.perp() * z * 0.217 * WAGON_M;
                let hoof = |c: &Citizen, z: f64| c.pos + c.ahead.perp() * z * 0.4;
                let feet = [wheel(1.0, 1.0), wheel(1.0, -1.0), wheel(-1.0, 1.0), wheel(-1.0, -1.0), hoof(&a, -1.0), hoof(&b, 1.0), leader.pos];
                for p in feet {
                    let bridge = l.decks.iter().find(|d| (p - d.pos).dot(DVec2::from_angle(d.yaw)).abs() < d.length * 0.5 - 1.5 && p.distance(d.pos) < d.length);
                    let across = |d: &Deck| ((p - d.pos).dot(DVec2::from_angle(d.yaw).perp()).abs(), d.width * 0.5);
                    let (out, most) = bridge.map_or_else(|| (off(p), CART_ROAD_HALF_M), across);
                    assert!(out < most, "{out} m from the middle of a road, or bridge, {most} m wide each way, at {p}");
                }
                // (Some roads turn sharply at the end of a bridge.)
                assert!(cart.pace.abs() < 1.1, "too tight a bend at {}: {}", cart.pos, cart.pace);
            }
        }
    }

    /// What the shaders say as well.
    #[test]
    fn sizes_match_the_shaders() {
        let (wagons, deco) = (include_str!("../../art/wagons.wgsl"), include_str!("deco.wgsl"));
        for (text, name, is) in [
            (wagons, "WAGON_AXLE", AXLE_M / WAGON_M),
            (wagons, "POLE", (YOKE_M - AXLE_M) / WAGON_M),
            (wagons, "WHEEL_BACK", Dress::Wagon.size().1 / std::f64::consts::TAU),
            (deco, "CART_ROAD_HALF_M", CART_ROAD_HALF_M),
            (deco, "GREAT_ROAD_HALF_M", GREAT_ROAD_HALF_M),
        ] {
            let line = text.lines().find_map(|l| l.strip_prefix(&format!("const {name}: f32 = "))).unwrap_or_else(|| panic!("no {name}"));
            let there: f64 = line.split(';').next().and_then(|n| n.parse().ok()).expect("a number");
            assert!((there - is).abs() < 1e-6, "{name} is {there} there and {is} here");
        }
    }
}
