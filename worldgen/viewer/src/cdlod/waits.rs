//! What shuts at times, and who waits for it: lift bridges for trains, and for the walkers the
//! viewer makes up itself, the bridges and gates on their roads.

use glam::DVec2;

/// When something stands open, over and over.
#[derive(Debug, Clone, PartialEq)]
pub struct Openings {
    pub period: f64,
    /// From, to, within one period, in order.
    pub ups: Vec<(f64, f64)>,
    /// Seconds it takes to open or to shut, before and after.
    pub ease_s: f64,
}

impl Openings {
    /// For visitors each on a round of their own (s), and when in it they are there. It does
    /// not shut for less than `gap_s`.
    pub fn new(visits: &[(f64, Vec<(f64, f64)>)], ease_s: f64, gap_s: f64) -> Self {
        // Rounds are 600 s or 900 s doubled: together they repeat after thrice the longest.
        let longest = visits.iter().map(|b| b.0).fold(0.0, f64::max);
        let mut period = longest;
        while visits.iter().any(|b| (period / b.0).fract() > 1e-6) {
            period += longest;
        }
        let mut all: Vec<(f64, f64)> = Vec::new();
        for (round, busy) in visits {
            for k in 0..(period / round).round() as u32 {
                all.extend(busy.iter().map(|(a, b)| (a + f64::from(k) * round, b + f64::from(k) * round)));
            }
        }
        all.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut ups: Vec<(f64, f64)> = Vec::new();
        for u in all {
            match ups.last_mut() {
                Some(l) if u.0 - l.1 < gap_s => l.1 = l.1.max(u.1),
                _ => ups.push(u),
            }
        }
        Self { period, ups, ease_s }
    }

    /// How far open it stands: 0 shut, 1 open.
    pub fn open(&self, time_s: f64) -> f64 {
        let t = time_s.rem_euclid(self.period);
        let out = |t: f64| self.ups.iter().map(|u| (u.0 - t).max(t - u.1)).fold(f64::MAX, f64::min);
        let off = out(t).min(out(t - self.period)).min(out(t + self.period));
        let x = (1.0 - off / self.ease_s).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    }

    /// The first moment from `time_s` on when it stays shut for `for_s`.
    fn free(&self, time_s: f64, for_s: f64) -> f64 {
        let mut at = time_s;
        for _ in 0..self.ups.len() * 2 + 2 {
            let start = (at / self.period).floor() * self.period;
            let shut = [-self.period, 0.0, self.period].into_iter().flat_map(|c| self.ups.iter().map(move |u| (u.0 + c, u.1 + c)));
            let mut met = shut.map(|u| (start + u.0 - self.ease_s, start + u.1 + self.ease_s)).filter(|u| u.0 < at + for_s && u.1 > at);
            match met.next() {
                Some(u) => at = u.1 + 1e-6,
                None => return at,
            }
        }
        // It never stays shut that long: nobody could cross, so let them.
        time_s
    }

    /// The longest anybody can be kept waiting who needs `for_s`.
    fn longest(&self, for_s: f64) -> f64 {
        let from = |u: &(f64, f64)| u.0 - self.ease_s - for_s + 1e-3;
        self.ups.iter().map(|u| self.free(from(u), for_s) - from(u)).fold(0.0, f64::max)
    }
}

/// Somewhere on a road that is shut to walkers at times.
#[derive(Debug, Clone)]
pub struct Gate {
    pub pos: DVec2,
    /// From its middle to where they wait (m).
    pub half: f64,
    pub when: Vec<Openings>,
}

impl Gate {
    /// The first moment from `time_s` on when there is time to cross at `speed`.
    pub fn free(&self, time_s: f64, speed: f64) -> f64 {
        let over = self.half * 2.0 / speed;
        let mut at = time_s;
        for _ in 0..4 {
            let next = self.when.iter().fold(at, |t, w| w.free(t, over));
            if next == at {
                break;
            }
            at = next;
        }
        at
    }

    /// The longest anybody can wait here.
    pub fn longest(&self, speed: f64) -> f64 {
        let each: f64 = self.when.iter().map(|w| w.longest(self.half * 2.0 / speed)).sum();
        if self.when.len() > 1 { each * 2.0 } else { each }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_waits_crosses_only_what_is_shut_and_no_wait_is_longer_than_said() {
        let when = Openings::new(&[(600.0, vec![(100.0, 140.0), (300.0, 330.0)]), (900.0, vec![(500.0, 560.0)])], 9.0, 20.0);
        assert_eq!(when.period, 1800.0);
        let g = Gate { pos: DVec2::ZERO, half: 20.0, when: vec![when] };
        let longest = g.longest(2.0);
        for k in 0..4000 {
            let t = f64::from(k) - 1000.0;
            let on = g.free(t, 2.0);
            assert!(on >= t && on - t <= longest + 1e-3, "waits {} at {t}", on - t);
            assert!((0..=20).all(|s| g.when[0].open(on + f64::from(s)) < 1e-9), "open under them at {on}");
        }
    }
}
