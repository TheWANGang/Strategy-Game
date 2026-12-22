//! Travellers: people who walk from one region to another and back (citizens.rs, roads.rs).
//!
//! A trip runs from the homes of one village, out by its street, over the roads (through any
//! village between) and in to the well, fire or market of another; there the traveller stops a
//! while and then goes home the same way. People leave at even times, so whoever is on a
//! stretch of road at a given moment is found by dividing, not by looking: a view costs the
//! people in it, however many are on the way all over the world, and none of them is stored.

use std::collections::VecDeque;

use glam::DVec2;

use super::citizens::{Act, Citizen, Crowd, Deck, Dress, Footing, Load, Route, arrive, half_s, mix, own_side, settled, share, stroll, turn};
use super::citizens_village::{Life, Task};
use super::roads::{Road, Way};
use super::waits::Gate;

/// Most roads on one trip.
const FAR_ROADS: usize = 3;
/// How often somebody sets out on a trip between neighbours (s); farther ones go less often.
const EVERY_S: f64 = 170.0;
/// Time spent at the far end, besides the walk to it (s).
const VISIT_S: f64 = 150.0;
/// How much of a way is looked at together (m).
const STRETCH_M: f64 = 400.0;

pub struct Traffic {
    trips: Vec<Trip>,
}

struct Trip {
    seed: u32,
    speed: f64,
    every_s: f64,
    /// From the street's end at home to the street's end there.
    way: Route,
    /// From each door to the street's end.
    homes: Vec<Route>,
    /// From the street's end there to each place to stop at.
    stops: Vec<(Route, Task)>,
    decks: Vec<Deck>,
    /// Where they may have to wait, and how far along; the longest that all of it can take (s).
    gates: Vec<(f64, Gate)>,
    held_s: f64,
    /// How far beside the middle of the way they may keep (m).
    aside: f64,
    /// Middle, radius, and how far along it starts and ends.
    stretches: Vec<(DVec2, f64, f64, f64)>,
    /// The two villages: middle and radius.
    towns: [(DVec2, f64); 2],
    /// The longest walk to the street's end at home, and the whole stop there (s).
    lead_s: f64,
    stay_s: f64,
}

/// Which roads meet at which settlement: for each, the road and the end of it that is there.
pub fn gates(roads: &[Road], town: usize) -> Vec<(usize, DVec2)> {
    let at = |r: &Road| {
        let end = r.towns.iter().position(|t| *t == town)?;
        Some(if end == 0 { r.points[0] } else { r.points[r.points.len() - 1] })
    };
    roads.iter().enumerate().filter_map(|(k, r)| at(r).map(|p| (k, p))).collect()
}

impl Traffic {
    /// `lives`: each settlement's, made with its [`gates`].
    pub fn new(roads: &[Road], lives: &[Life]) -> Self {
        let mut trips = Vec::new();
        for from in 0..lives.len() {
            // Every settlement within a few roads, by the way with the fewest.
            let mut open = VecDeque::from([(from, Vec::<usize>::new())]);
            let mut seen = vec![from];
            while let Some((at, way)) = open.pop_front() {
                if !way.is_empty() {
                    for pace in 0..2 {
                        trips.extend(Trip::new(roads, lives, [from, at], &way, pace));
                    }
                }
                if way.len() == FAR_ROADS {
                    continue;
                }
                for (k, r) in roads.iter().enumerate() {
                    let Some(end) = r.towns.iter().position(|t| *t == at) else { continue };
                    let next = r.towns[1 - end];
                    if !seen.contains(&next) {
                        seen.push(next);
                        open.push_back((next, way.iter().copied().chain([k]).collect()));
                    }
                }
            }
        }
        trips.extend(roads.iter().enumerate().filter(|(_, r)| r.way == Way::Foot).filter_map(|(k, r)| Trip::stroll(k, r)));
        Self { trips }
    }

    pub fn people(&self, crowd: &mut Crowd) {
        for t in &self.trips {
            t.people(crowd);
        }
    }

    /// How many are away from home at once, all over the world.
    pub fn count(&self) -> usize {
        self.trips.iter().map(|t| (t.away_s() / t.every_s) as usize).sum()
    }
}

impl Trip {
    /// Somebody who goes along a footpath and back.
    fn stroll(k: usize, path: &Road) -> Option<Self> {
        let way = Route::new(path.points.clone());
        let l = way.length();
        let (a, b) = (way.point(0.0), way.point(l));
        let (from, on) = ((a - way.point(3.0)).normalize_or_zero(), (b - way.point(l - 3.0)).normalize_or_zero());
        let seed = mix(k as u32, 977);
        let speed = 2.0 + 0.4 * share(seed, 1);
        let gates: Vec<(f64, Gate)> = path.gates.iter().map(|g| (way.nearest(g.pos), g.clone())).collect();
        (l > 0.0).then(|| Self {
            seed,
            speed,
            every_s: 75.0,
            lead_s: 5.0 / speed,
            stay_s: 40.0,
            towns: [(a, 12.0), (b, 12.0)],
            homes: vec![Route::new(vec![a + from * 5.0, a])],
            stops: vec![(Route::new(vec![b, b + on * 5.0]), Task::At(Act::Stand, a))],
            decks: Vec::new(),
            held_s: gates.iter().map(|g| g.1.longest(speed)).sum(),
            gates,
            aside: 0.8,
            stretches: vec![(way.point(l * 0.5), l * 0.5 + 10.0, 0.0, l)],
            way,
        })
    }

    fn new(roads: &[Road], lives: &[Life], towns: [usize; 2], by: &[usize], pace: u32) -> Option<Self> {
        let mut points: Vec<DVec2> = Vec::new();
        let mut decks: Vec<Deck> = Vec::new();
        let mut gates: Vec<Gate> = Vec::new();
        let mut at = towns[0];
        let mut came: Option<usize> = None;
        for &k in by {
            if let Some(came) = came {
                points.extend(lives[at].through(came, k)?);
            }
            let r = &roads[k];
            if r.towns[0] == at {
                points.extend(&r.points);
                at = r.towns[1];
            } else {
                points.extend(r.points.iter().rev());
                at = r.towns[0];
            }
            gates.extend(r.gates.iter().cloned());
            decks.extend(&lives[at].decks);
            came = Some(k);
        }
        decks.extend(&lives[towns[0]].decks);
        points.dedup_by(|a, b| a.distance(*b) < 0.01);
        let homes = lives[towns[0]].gate(by[0])?.homes.clone();
        let stops = lives[towns[1]].gate(by[by.len() - 1])?.stops.clone();
        if homes.is_empty() || stops.is_empty() {
            return None;
        }
        let seed = mix(mix(towns[0] as u32, towns[1] as u32), 900 + pace);
        let speed = if pace == 0 { 2.2 } else { 2.75 } + 0.3 * share(seed, 1);
        let way = Route::new(points);
        let length = way.length();
        let mut gates: Vec<(f64, Gate)> = gates.into_iter().map(|g| (way.nearest(g.pos), g)).collect();
        gates.sort_by(|a, b| a.0.total_cmp(&b.0));
        let held_s = gates.iter().map(|g| g.1.longest(speed)).sum();
        let n = (length / STRETCH_M).ceil() as u32;
        let stretches = (0..n).map(|k| {
            let (a, b) = (length * f64::from(k) / f64::from(n), length * f64::from(k + 1) / f64::from(n));
            let middle = way.point((a + b) * 0.5);
            (middle, (b - a) * 0.5 + 10.0, a, b)
        });
        let stretches = stretches.collect();
        let longest = |l: f64, r: &Route| l.max(r.length());
        let far = stops.iter().map(|s| &s.0).fold(0.0, longest);
        Some(Self {
            seed,
            speed,
            every_s: EVERY_S * (by.len() * by.len()) as f64,
            lead_s: homes.iter().fold(0.0, longest) / speed,
            stay_s: VISIT_S + 2.0 * far / speed,
            towns: towns.map(|t| (lives[t].middle, lives[t].radius_m)),
            way,
            homes,
            stops,
            decks,
            gates,
            held_s,
            aside: 1.6,
            stretches,
        })
    }

    /// The longest anybody is away.
    fn away_s(&self) -> f64 {
        2.0 * (self.lead_s + self.held_s + self.way.length() / self.speed) + self.stay_s
    }

    fn people(&self, crowd: &mut Crowd) {
        let t = crowd.time_s;
        let walk_s = self.way.length() / self.speed;
        let home_s = 2.0 * walk_s + self.stay_s;
        // How long ago whoever may be in view passed the street's end at home.
        let mut ago: Vec<(f64, f64)> = Vec::new();
        for (middle, r, a, b) in &self.stretches {
            if crowd.sees(*middle, *r) {
                ago.push((a / self.speed, b / self.speed + self.held_s));
                ago.push((home_s - b / self.speed, home_s - a / self.speed + 2.0 * self.held_s));
            }
        }
        let [here, there] = self.towns.map(|(middle, r)| crowd.sees(middle, r));
        if here {
            ago.push((-self.lead_s, 0.0));
            ago.push((home_s, home_s + self.lead_s + 2.0 * self.held_s));
        }
        if there {
            ago.push((walk_s, walk_s + self.stay_s + self.held_s));
        }
        let mut who: Vec<i64> = Vec::new();
        for (a, b) in ago {
            // One more, as nobody sets out quite on time.
            who.extend(((t - b) / self.every_s).floor() as i64 - 1..=((t - a) / self.every_s).floor() as i64);
        }
        who.sort_unstable();
        who.dedup();
        for k in who {
            if let Some(c) = self.at(k, t) {
                let deck = self.decks.iter().find(|d| d.holds(c.pos));
                crowd.add(&Citizen { footing: deck.map_or(Footing::Ground, |d| Footing::Bridge(*d)), ..c });
            }
        }
    }

    fn waits(&self, id: u32, start_s: f64, time_s: f64, s: f64, back: bool) -> Act {
        let still = self.walked(id, start_s, time_s + 0.05, back).is_ok_and(|n| n == s);
        if still { Act::Stand } else { Act::Walk }
    }

    /// How far somebody is `time_s` after they set out along the way at `start_s` (on the clock),
    /// or how long the whole of it took them. They wait at what is shut, each a little way
    /// back from it.
    fn walked(&self, id: u32, start_s: f64, time_s: f64, back: bool) -> Result<f64, f64> {
        let length = self.way.length();
        let (mut t, mut s) = (start_s, 0.0);
        let now = start_s + time_s;
        for k in 0..self.gates.len() {
            let (at, g) = &self.gates[if back { self.gates.len() - 1 - k } else { k }];
            let at = if back { length - at } else { *at };
            // (Two close together are one wait.)
            let stop = (at - g.half - 3.0 * share(id, 63)).max(s);
            let here = t + (stop - s) / self.speed;
            if now < here {
                break;
            }
            let on = g.free(here, self.speed);
            if now < on {
                return Ok(stop);
            }
            (t, s) = (on, stop);
        }
        let s_now = s + (now - t) * self.speed;
        if s_now < length { Ok(s_now) } else { Err(t + (length - s) / self.speed - start_s) }
    }

    /// Where the `k`-th to set out is, unless at home.
    fn at(&self, k: i64, time_s: f64) -> Option<Citizen> {
        // The same people go again once they are back.
        let people = (self.away_s() / self.every_s).ceil() as i64 + 2;
        let id = mix(self.seed, k.rem_euclid(people) as u32);
        let set_out = (k as f64 + 0.8 * share(id, 60)) * self.every_s;
        let t = time_s - set_out;
        let home = &self.homes[mix(id, 61) as usize % self.homes.len()];
        let (stop, task) = &self.stops[mix(id, k as i32 as u32) as usize % self.stops.len()];
        let (out, back, dress) = match mix(id, 62) % 6 {
            0 | 1 => (Load::Pack, Load::Pack, Dress::Pedlar),
            2 | 3 => (Load::Staff, Load::Staff, Dress::Wayfarer),
            4 => (Load::Sack, Load::None, Dress::Farmer),
            _ => (Load::Basket, Load::Basket, Dress::Village),
        };
        let aside = self.aside * (0.4 + 0.6 * share(id, 7));
        let s = t * self.speed;
        let stay = self.stay_s * self.speed;
        let base = Citizen {
            id,
            pos: DVec2::ZERO,
            ahead: DVec2::X,
            footing: Footing::Ground,
            act: Act::Walk,
            load: Load::None,
            dress,
            child: false,
            walked: s,
            pace: 1.0,
        };
        let forth = |r: &Route, s: f64| {
            let (pos, ahead) = r.walk(s, aside);
            Some(Citizen { pos, ahead, load: out, ..base })
        };
        let homeward = |r: &Route, s: f64| {
            let (pos, ahead) = r.walk(r.length() - s, -aside);
            Some(Citizen { pos, ahead: -ahead, load: back, ..base })
        };
        if s < 0.0 {
            let s = home.length() + s;
            return if s < 0.0 { None } else { forth(home, s) };
        }
        let out_s = match self.walked(id, set_out, t, false) {
            Ok(s) => return forth(&self.way, s).map(|c| Citizen { act: self.waits(id, set_out, t, s, false), walked: s, ..c }),
            Err(took) => took,
        };
        let s = (t - out_s) * self.speed;
        if s < stay {
            let since = s / self.speed;
            let there = half_s(stop.length(), self.speed);
            let (end, came) = stop.walk(stop.length(), 0.0);
            let own = |left_m: f64| match task {
                Task::At(Act::Sit, _) | Task::Chase(_) => DVec2::ZERO,
                Task::At(_, facing) => own_side(id, end, *facing, 1.6, left_m),
            };
            let (busy, left) = (since - there, self.stay_s - there - since);
            if busy < 0.0 {
                let (s, pace) = arrive(since, stop.length(), self.speed);
                return forth(stop, s).map(|c| Citizen { pos: c.pos + own(stop.length() - s), walked: s, pace, ..c });
            }
            if left < 0.0 {
                let (s, pace) = stroll(-left, stop.length() * 2.0, self.speed);
                return homeward(stop, s).map(|c| Citizen { pos: c.pos + own(s), walked: s, pace, ..c });
            }
            let pos = end + own(0.0);
            let (act, ahead) = match task {
                Task::At(act, facing) => (*act, (*facing - pos).normalize_or(came)),
                Task::Chase(_) => (Act::Stand, came),
            };
            let pace = settled(busy, left);
            let from = if busy < left { came } else { -came };
            return Some(Citizen { pos, ahead: turn(from, ahead, pace), act, pace, ..base });
        }
        let from = set_out + out_s + self.stay_s;
        let t = time_s - from;
        let back_s = match self.walked(id, from, t, true) {
            Ok(s) => return homeward(&self.way, s).map(|c| Citizen { act: self.waits(id, from, t, s, true), walked: s, ..c }),
            Err(took) => took,
        };
        let s = (t - back_s) * self.speed;
        if s < home.length() { homeward(home, s) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use glam::DVec3;

    use super::super::config::FloatingOrigin;
    use super::*;

    fn trip() -> Trip {
        let way = Route::new((0..=300).map(|k| DVec2::new(f64::from(k) * 14.0, 40.0 * (f64::from(k) * 0.05).sin())).collect());
        let (a, b) = (way.point(0.0), way.point(way.length()));
        let n = (way.length() / STRETCH_M).ceil();
        let l = way.length();
        Trip {
            seed: 5,
            speed: 2.5,
            every_s: 60.0,
            homes: vec![Route::new(vec![a + DVec2::new(-60.0, 20.0), a])],
            stops: vec![(Route::new(vec![b, b + DVec2::new(50.0, 0.0)]), Task::At(Act::Talk, b))],
            decks: Vec::new(),
            gates: Vec::new(),
            held_s: 0.0,
            aside: 1.6,
            stretches: (0..n as u32)
                .map(|k| {
                    let (s0, s1) = (l * f64::from(k) / n, l * f64::from(k + 1) / n);
                    (way.point((s0 + s1) * 0.5), (s1 - s0) * 0.5 + 10.0, s0, s1)
                })
                .collect(),
            towns: [(a, 100.0), (b, 100.0)],
            lead_s: 63.3 / 2.5,
            stay_s: VISIT_S + 40.0,
            way,
        }
    }

    #[test]
    fn a_traveller_goes_there_and_back_without_a_jump() {
        let t = trip();
        let from = -(t.lead_s + 5.0);
        let steps = ((t.away_s() + t.every_s + 10.0) / 0.2) as u32;
        let mut last: Option<Citizen> = None;
        let (mut seen, mut gone) = (0, 0);
        for k in 0..steps {
            let now = t.at(0, from + f64::from(k) * 0.2);
            match (&last, &now) {
                (Some(a), Some(b)) => assert!(a.pos.distance(b.pos) < 1.2, "{} to {}", a.pos, b.pos),
                (Some(_), None) => gone += 1,
                _ => {}
            }
            seen += usize::from(now.is_some());
            last = now;
        }
        assert!(gone == 1 && last.is_none(), "left once, came home once");
        assert!(seen as f64 * 0.2 > 2.0 * t.way.length() / t.speed);
    }

    /// Dividing finds everybody that looking at each person in turn would find.
    #[test]
    fn nobody_in_view_is_missed() {
        let t = trip();
        for (x, time) in [(0.0, 9_000.0), (900.0, 12_345.0), (2_100.0, 50_000.0), (4_200.0, 7_777.0)] {
            let crowd = || {
                let at = DVec3::new(x, 0.0, 0.0);
                Crowd::new(at, 120.0, 0.05, time, FloatingOrigin::snapped(at, 16.0))
            };
            let (mut found, mut all) = (crowd(), crowd());
            t.people(&mut found);
            for k in ((time - t.away_s()) / t.every_s) as i64 - 5..=(time / t.every_s) as i64 + 5 {
                t.at(k, time).iter().for_each(|c| all.add(c));
            }
            assert!(!all.people.is_empty());
            assert_eq!(found.people.len(), all.people.len(), "at {x}");
        }
    }
}
