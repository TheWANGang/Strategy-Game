//! Sheep and cattle at pasture (citizens.rs, art/sheep.wgsl, art/cattle.wgsl): a flock or a herd
//! on each piece of ground a village leaves to grass, and somebody to mind it.
//!
//! A flock drifts. Time is cut into bites: at each the whole flock has a middle a little further
//! on, and every beast a place of its own about it, always on the same side, so that they move
//! off one after the other, much the same way, and never stand in each other. Between two moves
//! they graze or lie and chew. The young keep to their mothers' sides, and some play. As with
//! everybody else, where one is follows from the clock alone.

use glam::DVec2;

use super::citizens::{mix, settled, share, stroll, turn, walk_s, Act, Citizen, Crowd, Dress, Footing, Load};
use super::settlement::{hash_at, Rect, Settlement, Stock};

/// How each kind of beast keeps to its herd.
struct Ways {
    /// From one move to the next (s), and the longest one dawdles before it follows.
    bite_s: f64,
    dawdle_s: f64,
    speed: f64,
    /// Room to each: places go outwards as the seeds of a sunflower do, this far apart for the
    /// first (m).
    apart_m: f64,
    /// Kept from the edge of the pasture (m).
    edge_m: f64,
    /// Fewest and most in a herd, and the most young to each.
    count: (u32, u32),
    young: f64,
    /// How many bites of a hundred they spend lying down.
    lie: f64,
    /// From a mother to her young, the ring it plays in, and how fast it runs.
    beside_m: f64,
    ring_m: f64,
    fast: f64,
    /// Mother, father and young.
    dress: [Dress; 3],
    herder: Dress,
}

const SHEEP: Ways = Ways {
    bite_s: 80.0,
    dawdle_s: 24.0,
    speed: 1.5,
    apart_m: 2.8,
    edge_m: 3.0,
    count: (9, 26),
    young: 0.6,
    lie: 0.24,
    beside_m: 1.75,
    ring_m: 0.95,
    fast: 2.6,
    dress: [Dress::Sheep, Dress::Ram, Dress::Lamb],
    herder: Dress::Wayfarer,
};

const CATTLE: Ways = Ways {
    bite_s: 120.0,
    dawdle_s: 40.0,
    speed: 1.7,
    apart_m: 5.4,
    edge_m: 4.5,
    count: (5, 12),
    young: 0.5,
    lie: 0.32,
    beside_m: 2.5,
    ring_m: 1.5,
    fast: 3.4,
    dress: [Dress::Cow, Dress::Bull, Dress::Calf],
    herder: Dress::Farmer,
};

/// How much slower one turns to graze than people turn to what they do.
const TURN: f64 = 3.0;

pub struct Flock {
    ways: &'static Ways,
    seed: u32,
    pasture: Rect,
    /// How far the middle may go from the pasture's.
    roam: DVec2,
    grown: u32,
    young: u32,
    minded: bool,
}

/// Breed and mark are the herd's, in the lowest four bits (`sheep_look` in art/sheep.wgsl,
/// `cow_hide` in art/cattle.wgsl).
fn beast_id(flock: u32, k: u32) -> u32 {
    mix(flock, k) << 4 | mix(flock, 0x5EE9) >> 28
}

pub fn flocks(st: &Settlement) -> Vec<Flock> {
    let grazed = st.parcels().iter().filter(|p| p.is_shown()).filter_map(|p| p.stock().map(|kind| (p, kind)));
    grazed.map(|(p, kind)| Flock::new(kind, p.rect, mix(p.seed, hash_at(st.hearth)))).collect()
}

/// The `k`-th place about the middle, for beasts a metre apart.
fn place(k: u32) -> DVec2 {
    DVec2::from_angle(f64::from(k) * 2.399_963) * (f64::from(k) + 0.3).sqrt()
}

impl Flock {
    fn new(kind: Stock, pasture: Rect, seed: u32) -> Self {
        let ways = match kind {
            Stock::Sheep => &SHEEP,
            Stock::Cattle => &CATTLE,
        };
        let round = |n: u32| place(n).length() * ways.apart_m * 1.15 + 1.0;
        let room = pasture.half.min_element() - ways.edge_m;
        let (least, most) = ways.count;
        let mut grown = least + (share(seed, 1) * f64::from(most - least)) as u32;
        while grown > 4 && round(grown) > room * 0.8 {
            grown -= 1;
        }
        let roam = (pasture.half - ways.edge_m - round(grown)).max(DVec2::ZERO);
        let young = (f64::from(grown) * ways.young * share(seed, 2)) as u32;
        Self { ways, seed, pasture, roam, grown, young, minded: share(seed, 3) < 0.7 }
    }

    /// Where its middle is for bite `n`: round the pasture by a way that takes long to repeat.
    fn middle(&self, n: i64) -> DVec2 {
        let along = |rate: f64, own: u32| (n as f64 * rate + share(self.seed, own) * std::f64::consts::TAU).sin();
        self.pasture.at(self.roam.x * along(0.45, 4), self.roam.y * along(0.62, 5))
    }

    /// The place of the `k`-th for bite `n`. They bunch and spread as it goes on.
    fn spot(&self, k: u32, n: i64) -> DVec2 {
        let bite = mix(beast_id(self.seed, k), n as u32);
        let spread = 0.95 + 0.2 * share(mix(self.seed, n as u32), 6);
        self.middle(n) + place(k) * self.ways.apart_m * spread + DVec2::new(share(bite, 7) - 0.5, share(bite, 8) - 0.5) * 1.1
    }

    /// The bite it is at, and how long since that began (s).
    fn bite(&self, time_s: f64) -> (i64, f64) {
        let t = time_s + share(self.seed, 9) * self.ways.bite_s * 50.0;
        let n = (t / self.ways.bite_s).floor();
        (n as i64, t - n * self.ways.bite_s)
    }

    /// Where to look to see it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn site(&self, time_s: f64) -> glam::DVec3 {
        let m = self.middle(self.bite(time_s).0);
        log::info!("flock at {:.0} {:.0}: {} grown, {} young, breed {}", m.x, m.y, self.grown, self.young, beast_id(self.seed, 0) & 3);
        glam::DVec3::new(m.x, 0.0, m.y)
    }

    fn at(&self, k: u32, time_s: f64, beside: DVec2, late_s: f64) -> (DVec2, DVec2, f64, f64, Act, f64, f64) {
        let (n, t) = self.bite(time_s);
        let id = beast_id(self.seed, k);
        let sets_off = |n: i64| share(mix(id, n as u32), 10) * self.ways.dawdle_s + late_s;
        // Before it sets off it is still at the last bite's doing.
        let off = sets_off(n);
        let (n, since) = if t < off { (n - 1, t + self.ways.bite_s) } else { (n, t) };
        let since = since - sets_off(n);
        let (from, to) = (self.spot(k, n - 1) + beside, self.spot(k, n) + beside);
        let next = self.spot(k, n + 1) + beside;
        let length = from.distance(to);
        let came = (to - from).normalize_or(DVec2::X);
        let walking = walk_s(length, self.ways.speed);
        if since < walking {
            let (s, pace) = stroll(since, length, self.ways.speed);
            return (from + came * s, came, s, pace, Act::Walk, 0.0, 0.0);
        }
        let busy = since - walking;
        let left = self.ways.bite_s + sets_off(n + 1) - sets_off(n) - since;
        // It turns in its own time, not on its heel.
        let sets = settled(busy / TURN, left / TURN);
        let own = DVec2::from_angle((share(mix(id, n as u32), 11) - 0.5) * 2.4).rotate(came);
        let from = if busy < left { came } else { (next - to).normalize_or(came) };
        let act = if share(mix(id, n as u32), 12) < self.ways.lie { Act::Nap } else { Act::Graze };
        (to, turn(from, own, sets), 0.0, settled(busy, left), act, busy, left)
    }

    fn citizen(&self, k: u32, time_s: f64) -> Citizen {
        let (pos, ahead, walked, pace, act, ..) = self.at(k, time_s, DVec2::ZERO, 0.0);
        let dress = if k == self.grown - 1 { self.ways.dress[1] } else { self.ways.dress[0] };
        Citizen { id: beast_id(self.seed, k), pos, ahead, footing: Footing::Ground, act, load: Load::None, dress, child: false, walked, pace }
    }

    /// The `k`-th mother's young: at her side, off a moment after her, and at times beside itself.
    fn little(&self, k: u32, time_s: f64) -> Citizen {
        const LAPS: f64 = 3.0;
        let (ring_m, fast) = (self.ways.ring_m, self.ways.fast);
        let id = beast_id(self.seed, 100 + k);
        let out = DVec2::from_angle(share(id, 13) * std::f64::consts::TAU);
        let (pos, ahead, walked, pace, act, busy, left) = self.at(k, time_s, out * self.ways.beside_m, 1.3);
        let base = Citizen { id, pos, ahead, footing: Footing::Ground, act, load: Load::None, dress: self.ways.dress[2], child: true, walked, pace };
        // Rounds of a small ring, away from her and back to where it stood.
        let length = LAPS * std::f64::consts::TAU * ring_m;
        let from_s = 4.0 + 12.0 * share(id, 14);
        let run = busy - from_s;
        if act == Act::Graze && run > 0.0 && left > 2.0 && run < walk_s(length, fast) && mix(id, (time_s / self.ways.bite_s) as i64 as u32 / 64) % 3 != 0 {
            let (s, pace) = stroll(run, length, fast);
            let gone = DVec2::from_angle(s / ring_m);
            let round = gone.rotate(-out);
            // It turns to the ring as it starts, and back from it as it stops.
            let ahead = gone.rotate(turn(ahead, (-out).perp(), pace));
            return Citizen { pos: pos + (out + round) * ring_m, ahead, act: Act::Frisk, walked: s, pace, ..base };
        }
        base
    }

    /// Whoever minds them stands a little way off and looks on, leaning on a staff.
    fn herder(&self, time_s: f64) -> Citizen {
        let k = self.grown + 5;
        let (pos, ahead, walked, pace, act, ..) = self.at(k, time_s, DVec2::ZERO, 2.0);
        let act = if act == Act::Walk { act } else { Act::Stand };
        let (dress, load) = (self.ways.herder, Load::Staff);
        Citizen { id: mix(self.seed, 77), pos, ahead, footing: Footing::Ground, act, load, dress, child: false, walked, pace }
    }

    pub fn people(&self, crowd: &mut Crowd) {
        if !crowd.sees(self.pasture.c, self.pasture.half.length()) {
            return;
        }
        (0..self.grown).for_each(|k| crowd.add(&self.citizen(k, crowd.time_s)));
        (0..self.young).for_each(|k| crowd.add(&self.little(k, crowd.time_s)));
        if self.minded {
            crowd.add(&self.herder(crowd.time_s));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::settlement::tests::sample;
    use super::*;

    /// Two villages' worth: one of each kind.
    fn some() -> Vec<Flock> {
        [Stock::Sheep, Stock::Cattle].into_iter().flat_map(some_of).collect()
    }

    fn some_of(kind: Stock) -> Vec<Flock> {
        let mut st = sample();
        assert!(flocks(&st).is_empty(), "flocks only where asked for");
        st.lay_to_grass(&[kind]);
        st.grow(0.6);
        st.settle();
        let all = flocks(&st);
        assert!(!all.is_empty(), "no flock");
        all
    }

    #[test]
    fn herds_drift_without_jumps_and_stay_on_their_pasture() {
        for f in some() {
            assert!(f.grown >= 4);
            let one = |k: u32, t: f64| if k < f.grown { f.citizen(k, t) } else if k < f.grown + f.young { f.little(k - f.grown, t) } else { f.herder(t) };
            for k in 0..=f.grown + f.young {
                let mut last = one(k, 300.0);
                for i in 1..8_000 {
                    let now = one(k, 300.0 + f64::from(i) * 0.1);
                    let d = now.pos.distance(last.pos);
                    assert!(d < 0.4, "{k} jumps {d} m from {:?} to {:?}", last.act, now.act);
                    let round = now.ahead.angle_to(last.ahead).abs();
                    assert!(round < 0.75, "{k} spins {round} from {:?} to {:?}", last.act, now.act);
                    assert!(f.pasture.distance(now.pos) < 2.0, "{k} strays {} m", f.pasture.distance(now.pos));
                    last = now;
                }
            }
        }
    }

    #[test]
    fn beasts_at_rest_do_not_stand_in_each_other() {
        for f in some() {
            for n in 0..40 {
                for a in 0..f.grown {
                    for b in 0..a {
                        let d = f.spot(a, n).distance(f.spot(b, n));
                        assert!(d > f.ways.apart_m * 0.68, "{a} and {b} are {d} m apart");
                    }
                }
            }
            let acts: Vec<Act> = (0..300).flat_map(|i| (0..f.grown).map(move |k| (k, i))).map(|(k, i)| f.citizen(k, f64::from(i) * 7.0).act).collect();
            for act in [Act::Walk, Act::Graze, Act::Nap] {
                assert!(acts.contains(&act), "no beast at {act:?}");
            }
            let grazing = acts.iter().filter(|a| **a == Act::Graze).count();
            assert!(grazing * 2 > acts.len(), "{grazing} of {} graze", acts.len());
        }
    }

    /// Prints where to point a camera: `cargo test where_the_flocks_are -- --nocapture`.
    #[test]
    fn where_the_flocks_are() {
        let scale = super::super::ScaleConfig::default();
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let rivers = super::super::extract_river_network(&world, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        let mut count = 0;
        for (k, mut st) in super::super::settlement::tests::towns_of(&world, &scale, &rivers).into_iter().enumerate() {
            st.lay_to_grass(&[Stock::Sheep, Stock::Cattle]);
            st.grow(0.42);
            st.settle();
            for f in flocks(&st) {
                let d = f.pasture.c - st.hearth;
                println!("town {k}: {} grown, {} young, breed {}, {:.0} {:.0} from the hearth", f.grown, f.young, beast_id(f.seed, 0) & 3, d.x, d.y);
                count += 1;
            }
        }
        assert!(count > 0);
    }
}
