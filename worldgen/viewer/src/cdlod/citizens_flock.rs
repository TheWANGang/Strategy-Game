//! Sheep and cattle at pasture (citizens.rs, art/sheep.wgsl, art/cattle.wgsl): a flock or a herd
//! on each piece of ground a village leaves to grass, and somebody to mind it.
//!
//! A flock drifts. Time is cut into bites: at each the whole flock has a middle a little further
//! on, and every beast a place of its own about it, always on the same side, so that they move
//! off one after the other, much the same way, and never stand in each other. Between two moves
//! they graze or lie and chew. The young keep to their mothers' sides, and some play:
//! a few dashes this way and that, no two alike, with a stop to look about after each. As with
//! everybody else, where one is follows from the clock alone.

use glam::DVec2;

use super::citizens::{mix, settled, share, stroll, turn, walk_s, Act, Citizen, Crowd, Dress, Footing, Load, EASE_S};
use super::settlement::{hash_at, Parcel, Rect, Settlement, Stock};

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
    /// From a mother to her young, how far it runs from there in play, and how fast.
    beside_m: f64,
    reach_m: f64,
    fast: f64,
    /// Mother, father and young.
    dress: [Dress; 3],
    herder: Dress,
}

impl Ways {
    /// How far from the middle the `n`-th place can be (m).
    fn round(&self, n: u32) -> f64 {
        place(n).length() * self.apart_m * 1.15 + 1.0
    }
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
    reach_m: 4.0,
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
    reach_m: 7.0,
    fast: 3.4,
    dress: [Dress::Cow, Dress::Bull, Dress::Calf],
    herder: Dress::Farmer,
};

/// How much slower one turns to graze than people turn to what they do.
const TURN: f64 = 3.0;

/// One run of a young one at play: a bent way from one stop to the next.
struct Dash {
    from: DVec2,
    to: DVec2,
    /// How far it bows to one side, and swings to both (m).
    bow: f64,
    weave: f64,
    /// Distance along at each of its steps.
    along: [f64; Dash::STEPS + 1],
}

impl Dash {
    const STEPS: usize = 16;

    fn new(from: DVec2, to: DVec2, bow: f64, weave: f64) -> Self {
        let mut d = Self { from, to, bow, weave, along: [0.0; Self::STEPS + 1] };
        for i in 1..=Self::STEPS {
            d.along[i] = d.along[i - 1] + d.point(i - 1).distance(d.point(i));
        }
        d
    }

    fn side(&self) -> DVec2 {
        (self.to - self.from).normalize_or(DVec2::X).perp()
    }

    /// `u` from 0 to 1 along it.
    fn pos(&self, u: f64) -> DVec2 {
        self.from.lerp(self.to, u) + self.side() * (self.bow * 4.0 * u * (1.0 - u) + self.weave * (u * std::f64::consts::TAU).sin())
    }

    fn ahead(&self, u: f64) -> DVec2 {
        let swing = self.weave * std::f64::consts::TAU * (u * std::f64::consts::TAU).cos();
        (self.to - self.from + self.side() * (self.bow * 4.0 * (1.0 - 2.0 * u) + swing)).normalize_or(DVec2::X)
    }

    fn point(&self, step: usize) -> DVec2 {
        self.pos(step as f64 / Self::STEPS as f64)
    }

    fn length(&self) -> f64 {
        self.along[Self::STEPS]
    }

    /// The `u` that is `s` metres along.
    fn at(&self, s: f64) -> f64 {
        let i = self.along.partition_point(|a| *a <= s).clamp(1, Self::STEPS);
        let (a, b) = (self.along[i - 1], self.along[i]);
        (((s - a) / (b - a).max(1e-9)).min(1.0) + (i - 1) as f64) / Self::STEPS as f64
    }
}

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

/// The most grown beasts there are behind a house.
const FEW: u32 = 5;

pub fn flocks(st: &Settlement) -> Vec<Flock> {
    let flock = |p: &Parcel| {
        let kind = p.stock().filter(|_| p.has_flock())?;
        let f = Flock::new(kind, p.grazing(), mix(p.seed, hash_at(st.hearth)));
        // Where the game says who lives here its herders mind them.
        Some(Flock { minded: f.minded && st.folk.is_none(), ..f })
    };
    // Behind a house there are only a few, and nobody has to mind them.
    let few = |p: &Parcel| {
        let f = flock(p.yard()?)?;
        let grown = f.grown.min(FEW);
        Some(Flock { grown, young: f.young.min(grown / 2), roam: (f.pasture.half - f.ways.edge_m - f.ways.round(grown)).max(DVec2::ZERO), minded: false, ..f })
    };
    st.parcels().iter().flat_map(|p| [flock(p), few(p)]).flatten().collect()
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
        let room = pasture.half.min_element() - ways.edge_m;
        let (least, most) = ways.count;
        let mut grown = least + (share(seed, 1) * f64::from(most - least)) as u32;
        while grown > 4 && ways.round(grown) > room * 0.8 {
            grown -= 1;
        }
        let roam = (pasture.half - ways.edge_m - ways.round(grown)).max(DVec2::ZERO);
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

    fn at(&self, k: u32, time_s: f64, beside: DVec2, late_s: f64) -> (DVec2, DVec2, f64, f64, Act, f64, f64, i64) {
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
            return (from + came * s, came, s, pace, Act::Walk, 0.0, 0.0, n);
        }
        let busy = since - walking;
        let left = self.ways.bite_s + sets_off(n + 1) - sets_off(n) - since;
        // It turns in its own time, not on its heel.
        let sets = settled(busy / TURN, left / TURN);
        let own = DVec2::from_angle((share(mix(id, n as u32), 11) - 0.5) * 2.4).rotate(came);
        let from = if busy < left { came } else { (next - to).normalize_or(came) };
        let act = if share(mix(id, n as u32), 12) < self.ways.lie { Act::Nap } else { Act::Graze };
        (to, turn(from, own, sets), 0.0, settled(busy, left), act, busy, left, n)
    }

    fn citizen(&self, k: u32, time_s: f64) -> Citizen {
        let (pos, ahead, walked, pace, act, ..) = self.at(k, time_s, DVec2::ZERO, 0.0);
        let dress = if k == self.grown - 1 { self.ways.dress[1] } else { self.ways.dress[0] };
        Citizen { id: beast_id(self.seed, k), pos, ahead, footing: Footing::Ground, act, load: Load::None, dress, child: false, walked, pace }
    }

    /// The `k`-th mother's young: at her side, off a moment after her, and at times at play.
    fn little(&self, k: u32, time_s: f64) -> Citizen {
        let id = beast_id(self.seed, 100 + k);
        let out = DVec2::from_angle(share(id, 13) * std::f64::consts::TAU);
        let (pos, ahead, walked, pace, act, busy, left, n) = self.at(k, time_s, out * self.ways.beside_m, 1.3);
        let base = Citizen { id, pos, ahead, footing: Footing::Ground, act, load: Load::None, dress: self.ways.dress[2], child: true, walked, pace };
        // Some are livelier than others, and none plays every time.
        let bite = mix(id, n as u32);
        if act != Act::Graze || share(bite, 15) > 0.2 + 0.5 * share(id, 15) {
            return base;
        }
        self.play(n, base, busy, busy + left).unwrap_or(base)
    }

    /// Where one at play is, `busy` seconds into the `all` it has before it moves on. It ends
    /// where it began.
    fn play(&self, n: i64, base: Citizen, busy: f64, all: f64) -> Option<Citizen> {
        /// Long enough to have turned to graze, and to turn back.
        const EDGE_S: f64 = 5.0;
        /// It turns to where it will run at the end of a stop.
        const TURN_S: f64 = 0.9;
        let ways = self.ways;
        let bite = mix(base.id, n as u32);
        let begins = EDGE_S + 0.4 * all * share(bite, 14);
        let mut t = busy - begins;
        let grazing = |to_go: f64| Citizen { pace: base.pace.min(settled(to_go, f64::MAX)), ..base };
        if t < 0.0 {
            return Some(grazing(-t));
        }
        // The way there and back, at its longest and slowest.
        let back_s = 2.0 * walk_s(ways.reach_m * 3.0, ways.fast * 0.55) + EDGE_S;
        let runs = 2 + mix(bite, 16) % 5;
        let grown: Vec<DVec2> = (0..self.grown).map(|k| self.spot(k, n)).collect();
        let (mut here, mut ahead) = (base.pos, base.ahead);
        let mut walked = 20.0 * share(bite, 17);
        for i in 0..=runs {
            let own = mix(bite, 200 + i);
            // Mostly off again at once, now and then after a good look round.
            let wait = TURN_S + 5.0 * share(own, 1).powi(3);
            let home = i == runs || busy - t + wait + back_s > all;
            let dash = self.dash(own, here, base.pos, home, &grown);
            let towards = dash.ahead(0.0);
            if t < wait {
                let ahead = turn(ahead, towards, settled((t - wait + TURN_S).max(0.0) * EASE_S / TURN_S, f64::MAX));
                return Some(Citizen { pos: here, ahead, act: Act::Stand, walked, pace: 0.0, ..base });
            }
            t -= wait;
            let fast = ways.fast * (0.55 + 0.6 * share(own, 2));
            let run_s = walk_s(dash.length(), fast);
            if t < run_s {
                let (s, pace) = stroll(t, dash.length(), fast);
                let u = dash.at(s);
                return Some(Citizen { pos: dash.pos(u), ahead: dash.ahead(u), act: Act::Frisk, walked: walked + s, pace, ..base });
            }
            t -= run_s;
            walked += dash.length();
            (here, ahead) = (dash.to, dash.ahead(1.0));
            if home {
                break;
            }
        }
        if t < TURN_S {
            let ahead = turn(ahead, base.ahead, settled(t * EASE_S / TURN_S, f64::MAX));
            return Some(Citizen { ahead, act: Act::Stand, pace: 0.0, ..base });
        }
        Some(grazing(t - TURN_S))
    }

    /// A run from `here`: `home`, or to somewhere about it. Of a few it takes the first that
    /// goes clear of the `grown`, or else the clearest.
    fn dash(&self, own: u32, here: DVec2, home: DVec2, ends: bool, grown: &[DVec2]) -> Dash {
        let clear_m = self.ways.beside_m * 0.65;
        let mut best = (f64::MIN, None);
        for i in 0..5 {
            let r = |k: u32| share(mix(own, i), k);
            let to = if ends { home } else { home + DVec2::from_angle(r(3) * std::f64::consts::TAU) * self.ways.reach_m * (0.3 + 0.7 * r(4)) };
            let far = here.distance(to);
            // A short run bends less: there is no room in it to turn.
            let bend = far * (far / self.ways.fast).min(1.0);
            let dash = Dash::new(here, to, (r(5) - 0.5) * 0.5 * bend, (r(6) - 0.5) * 0.14 * bend);
            let room = (0..=Dash::STEPS).map(|k| {
                let p = dash.point(k);
                let near = grown.iter().map(|g| g.distance(p)).fold(f64::MAX, f64::min);
                near - 10.0 * self.pasture.distance(p)
            });
            // Hardly a run at all counts against it too.
            let room = room.fold(f64::MAX, f64::min) - if !ends && far < self.ways.reach_m * 0.35 { clear_m } else { 0.0 };
            if room > best.0 {
                best = (room, Some(dash));
            }
            if room > clear_m {
                break;
            }
        }
        best.1.expect("there are some to choose from")
    }

    /// Whoever minds them stands a little way off and looks on, leaning on a staff.
    fn herder(&self, time_s: f64) -> Citizen {
        // As far off as there is room for.
        let room = (self.pasture.half - self.roam).min_element();
        let fits = |k: &u32| self.ways.round(*k) < room;
        let k = (self.grown..=self.grown + 5).rev().find(fits).unwrap_or(self.grown);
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

    /// Bouts of play differ in length and in where they go, and turn both ways.
    #[test]
    fn no_two_games_are_alike() {
        for f in some().iter().filter(|f| f.young > 0) {
            let (mut runs, mut left, mut right) = (Vec::new(), 0, 0);
            for k in 0..f.young {
                let (mut last, mut began) = (f.little(k, 0.0), None);
                for i in 1..30_000 {
                    let now = f.little(k, f64::from(i) * 0.1);
                    if now.act == Act::Frisk {
                        began.get_or_insert(now.pos);
                        let bend = last.ahead.angle_to(now.ahead);
                        left += u32::from(bend > 0.01);
                        right += u32::from(bend < -0.01);
                    } else if let Some(from) = began.take() {
                        runs.push(now.pos.distance(from));
                    }
                    last = now;
                }
            }
            let mean = runs.iter().sum::<f64>() / runs.len() as f64;
            let spread = (runs.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / runs.len() as f64).sqrt();
            println!("{} runs, {mean:.1} m, spread {spread:.1}, bends {left} {right}", runs.len());
            assert!(runs.len() > 5 && spread > mean * 0.2, "{} runs of {mean} m, spread {spread}", runs.len());
            assert!(left.min(right) * 4 > left.max(right), "{left} bends one way, {right} the other");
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
