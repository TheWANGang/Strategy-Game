//! Where a party on foot has been told to go: the places it makes for in turn, and the way from
//! each to the next. The player changes it a piece at a time, and it is told at once what comes of
//! that ([`foresee`]). Nothing here is about bands but what they eat on the way.

use std::ops::Range;

use glam::DVec2;
use serde::{Deserialize, Serialize};
use sim::town::band::{Band, BandEvent, Leg, PARTS};

use crate::walk::{Barrier, How, Land, Route};

/// Nobody looks further ahead than this many days.
const FORESEEN_DAYS: u32 = 400;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Stretch {
    #[serde(with = "place")]
    to: DVec2,
    /// What is left of the way there.
    route: Route,
}

/// A place, as it is saved.
mod place {
    use super::{DVec2, Deserialize, Serialize};

    pub fn serialize<S: serde::Serializer>(at: &DVec2, s: S) -> Result<S::Ok, S::Error> {
        at.to_array().serialize(s)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<DVec2, D::Error> {
        <[f64; 2]>::deserialize(d).map(DVec2::from_array)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Journey {
    how: How,
    stretches: Vec<Stretch>,
}

/// What the player can do to a journey. The places it goes by are counted from 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// To a place, whatever it was before.
    Go(DVec2),
    /// On to a place from where it ends.
    Then(DVec2),
    /// By this place on the way to that one.
    By(usize, DVec2),
    Move(usize, DVec2),
    Drop(usize),
    How(How),
}

impl Change {
    /// The same at another place.
    pub fn at(self, at: DVec2) -> Self {
        match self {
            Self::Go(_) => Self::Go(at),
            Self::Then(_) => Self::Then(at),
            Self::By(k, _) => Self::By(k, at),
            Self::Move(k, _) => Self::Move(k, at),
            Self::Drop(_) | Self::How(_) => self,
        }
    }
}

impl Journey {
    pub fn new(how: How) -> Self {
        Self { how, stretches: Vec::new() }
    }

    pub fn how(&self) -> How {
        self.how
    }

    pub fn is_empty(&self) -> bool {
        self.stretches.is_empty()
    }

    /// The places it goes by, the last of which is where it ends.
    pub fn stops(&self) -> impl ExactSizeIterator<Item = DVec2> {
        self.stretches.iter().map(|s| s.to)
    }

    pub fn end(&self) -> Option<DVec2> {
        self.stretches.last().map(|s| s.to)
    }

    pub fn legs(&self) -> impl Iterator<Item = Leg> {
        self.stretches.iter().flat_map(|s| s.route.legs.iter().copied())
    }

    /// Where each river that is waded is left again.
    pub fn fords(&self) -> impl Iterator<Item = (i32, i32)> {
        self.stretches.iter().flat_map(|s| s.route.fords.iter().copied())
    }

    pub fn passes(&self) -> usize {
        self.stretches.iter().map(|s| s.route.passes).sum()
    }

    /// The way to each stop from the one before, or from where the party is.
    pub fn lines(&self, from: DVec2) -> Vec<Vec<DVec2>> {
        let mut from = from;
        let line = |s: &Stretch| {
            let line: Vec<DVec2> = [from].into_iter().chain(s.route.legs.iter().map(|l| point(l.to))).collect();
            from = s.to;
            line
        };
        self.stretches.iter().map(line).collect()
    }

    /// The party has only this many legs of it left.
    pub fn walked(&mut self, left: usize) {
        let mut gone = self.legs().count().saturating_sub(left);
        while let Some(s) = self.stretches.first_mut().filter(|_| gone > 0) {
            let here = gone.min(s.route.legs.len());
            for l in s.route.legs.drain(..here) {
                s.route.fords.retain(|f| *f != l.to);
            }
            gone -= here;
            if s.route.legs.is_empty() {
                self.stretches.remove(0);
            }
        }
    }

    /// The same journey for a party that has this way to go, which may be a little longer: what is
    /// before the first leg of it is on the way to the first stop. If it is another way altogether,
    /// all that is known of it is where it ends.
    pub fn along(mut self, way: &[Leg]) -> Self {
        let legs: Vec<Leg> = self.legs().collect();
        let Some(end) = way.last().map(|l| point(l.to)) else { return Self::new(self.how) };
        let same = !legs.is_empty() && way.len() >= legs.len() && way.iter().rev().zip(legs.iter().rev()).all(|(a, b)| a.to == b.to);
        if same {
            let more = way.len() - legs.len();
            let first = &mut self.stretches[0].route.legs;
            first.splice(0..0, way[..more].iter().copied());
            return self;
        }
        let route = Route { legs: way.to_vec(), fords: Vec::new(), passes: 0 };
        Self { how: self.how, stretches: vec![Stretch { to: end, route }] }
    }

    /// The same journey for a party at `from`, now that more of the land is known: as far as there is
    /// a way, and what is in the way after that.
    pub fn again(&self, land: &Land, from: DVec2) -> (Self, Option<Barrier>) {
        let (mut at, mut stretches) = (from, Vec::new());
        for to in self.stops() {
            match land.way(at, to, self.how) {
                Ok(route) => stretches.push(Stretch { to, route }),
                Err(b) => return (Self { how: self.how, stretches }, Some(b)),
            }
            at = to;
        }
        (Self { how: self.how, stretches }, None)
    }

    /// This journey with a change, for a party that is at `from`, and how many of its legs stay as
    /// they were.
    pub fn with(&self, land: &Land, from: DVec2, change: Change) -> Result<(Self, usize), Barrier> {
        let stops: Vec<DVec2> = self.stops().collect();
        let n = stops.len();
        let on = |k: usize| stops.get(k + 1).copied();
        let mut how = self.how;
        let (range, new): (Range<usize>, Vec<DVec2>) = match change {
            Change::Go(at) => (0..n, vec![at]),
            Change::Then(at) => (n..n, vec![at]),
            Change::By(k, at) => (k..k + 1, vec![at, stops[k]]),
            Change::Move(k, at) => (k..(k + 2).min(n), [at].into_iter().chain(on(k)).collect()),
            Change::Drop(k) => (k..(k + 2).min(n), on(k).into_iter().collect()),
            Change::How(h) => {
                how = h;
                (0..n, stops.clone())
            }
        };
        let kept = self.stretches[..range.start].iter().map(|s| s.route.legs.len()).sum();
        let mut at = if range.start == 0 { from } else { stops[range.start - 1] };
        let mut found = Vec::new();
        for to in new {
            let to = to.round();
            // (Two places right by each other are one.)
            let route = land.way(at, to, how)?;
            found.push(Stretch { to, route });
            at = to;
        }
        let mut stretches = self.stretches.clone();
        stretches.splice(range, found);
        Ok((Self { how, stretches }, kept))
    }

    /// Sends a band on it, if it has been on the first `kept` legs of it already.
    pub fn send(&self, band: &mut Band, kept: usize) {
        band.keep(kept);
        band.go_on(self.legs().skip(kept));
    }
}

/// Where a party is when a turn ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnEnd {
    pub at: DVec2,
    /// The part of a day that it ends with, counted from the start of the game.
    pub part: u64,
    /// They are in the middle of a river.
    pub wading: bool,
}

/// What comes of a journey, if nothing else happens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Foreseen {
    pub days: u32,
    /// Each turn that ends on the way.
    pub turns: Vec<TurnEnd>,
    /// The food runs out on the way.
    pub hungry: bool,
}

/// Goes through a journey as the rules will, with turns of this many days, if there are turns.
pub fn foresee(band: &Band, journey: &Journey, turn_days: Option<u32>) -> Foreseen {
    let mut band = band.clone();
    let fords: Vec<(i32, i32)> = journey.fords().collect();
    let mut out = Foreseen { hungry: band.is_hungry(), ..Foreseen::default() };
    let mut parts = 0;
    while band.is_walking() && parts < FORESEEN_DAYS * PARTS {
        out.hungry |= band.step().contains(&BandEvent::Hungry);
        parts += 1;
        if turn_days.is_some_and(|n| band.parts() % u64::from(n * PARTS) == 0) && band.is_walking() {
            let wading = band.way().next().is_some_and(|l| fords.contains(&l.to));
            out.turns.push(TurnEnd { at: point(band.at()), part: band.parts(), wading });
        }
    }
    out.days = parts.div_ceil(PARTS);
    out
}

pub fn point(at: (i32, i32)) -> DVec2 {
    DVec2::new(f64::from(at.0), f64::from(at.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walk::tests::land;

    const FROM: DVec2 = DVec2::new(1_030.0, 2_020.0);

    fn at(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }

    fn band() -> Band {
        Band::new((1_030, 2_020))
    }

    #[test]
    fn a_change_leaves_the_rest_as_it_was() {
        let l = land(|_| 0.0, &[]);
        let go = |j: &Journey, c| j.with(&l, FROM, c).unwrap();
        let (one, _) = go(&Journey::default(), Change::Go(at(3_000.0, 2_000.0)));
        let (two, kept) = go(&one, Change::Then(at(3_000.0, 3_000.0)));
        assert_eq!(kept, one.legs().count());
        assert!(two.legs().zip(one.legs()).all(|(a, b)| a == b));
        let (by, kept) = go(&two, Change::By(1, at(3_500.0, 2_500.0)));
        assert_eq!((by.stops().collect::<Vec<_>>()[1], by.stops().len(), kept), (at(3_500.0, 2_500.0), 3, one.legs().count()));
        let (moved, _) = go(&by, Change::Move(1, at(3_600.0, 2_600.0)));
        assert_eq!((moved.stops().len(), moved.end()), (3, two.end()));
        assert_eq!(go(&moved, Change::Drop(1)).0, two);
        assert_eq!(go(&two, Change::Drop(1)).0, one);
        assert!(go(&one, Change::Drop(0)).0.is_empty());
        assert_eq!(go(&two, Change::Go(at(3_000.0, 2_000.0))).0, one);
    }

    #[test]
    fn a_change_further_on_does_not_stop_the_band() {
        let l = land(|_| 0.0, &[]);
        let mut b = band();
        let (mut j, kept) = Journey::default().with(&l, FROM, Change::Go(at(2_000.0, 2_020.0))).unwrap();
        j.send(&mut b, kept);
        (0..30).for_each(|_| _ = b.step());
        let was = b.at();
        let (next, kept) = j.with(&l, point(was), Change::Then(at(2_000.0, 3_000.0))).unwrap();
        j = next;
        j.send(&mut b, kept);
        assert_eq!(b.at(), was);
        while b.is_walking() {
            b.step();
            j.walked(b.way().count());
            assert!(j.legs().eq(b.way().copied()));
        }
        assert_eq!((point(b.at()), j.is_empty()), (at(2_000.0, 3_000.0), true));
    }

    #[test]
    fn what_is_foreseen_is_what_happens() {
        let l = land(|_| 0.0, &[(1_835.0, -50.0, 14.0), (1_835.0, 4_050.0, 14.0)]);
        let mut b = band();
        let (j, kept) = Journey::default().with(&l, FROM, Change::Go(at(3_430.0, 2_020.0))).unwrap();
        j.send(&mut b, kept);
        let f = foresee(&b, &j, Some(4));
        assert!(f.turns.len() >= 3 && !f.hungry);
        assert!(f.turns[0].wading, "800 m on they are in the river: {:?}", f.turns);
        assert!(!f.turns[1].wading);
        for t in &f.turns {
            while b.parts() < t.part {
                b.step();
            }
            assert_eq!(point(b.at()), t.at);
        }
        while b.is_walking() {
            b.step();
        }
        assert_eq!(b.parts().div_ceil(u64::from(PARTS)), u64::from(f.days));
        assert!(foresee(&b, &j, None).turns.is_empty());
    }
}
