//! How a route drawn by hand becomes one that can be built. The player's line is the route: it
//! runs straight from point to point. The land gives way to it, dug down or banked up, as far as
//! that kind of route allows. Only where the land would have to move further than that does the
//! route bend aside, step by a lock or go over on arches, whichever is the least work.

use glam::DVec2;

/// Along the line and to its side, the route is weighed at places this far apart (m).
const ALONG_M: f64 = 16.0;
const ASIDE_M: f64 = 12.0;

/// What a kind of route can do. All costs are in metres of plain way.
#[derive(Debug, Clone, Copy)]
pub struct Rules {
    /// How deep it is dug and how high it is banked up at most (m).
    pub cut: f64,
    pub bank: f64,
    /// What a lock lifts, and the straight way it takes up (m).
    pub lift: f64,
    pub lock_run: f64,
    /// How far it may bend away from the line drawn (m).
    pub aside: f64,
    /// Whether it can go over a hollow on arches.
    pub arches: bool,
}

/// What lies at a place. Heights are those the route would have with no earth moved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    Land(f64),
    Stream(f64),
    /// Water the route opens into, at its level.
    Water(f64),
    /// Nothing can be built here.
    Bar,
}

/// Why there is no route, and as far as it got.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub at: DVec2,
    pub barred: bool,
}

#[derive(Debug, Clone)]
pub struct Found {
    pub line: Vec<DVec2>,
    /// The middle of each lock, and how far the route rises there (m; below 0 it falls).
    pub locks: Vec<(DVec2, f64)>,
}

impl Rules {
    /// The work a metre of way takes where the land lies `up` m over the route: little for small
    /// cuts and banks, dearer towards the limit. None past what can be built.
    pub fn earth(&self, up: f64) -> Option<f64> {
        let x = if up > 0.0 { up / self.cut } else { -up / self.bank };
        if x <= 1.0 {
            Some(0.5 * x * x)
        } else if up < 0.0 && self.arches {
            (up > -28.0).then_some(5.0 - up * 0.1)
        } else {
            // A short knoll may be cut through a little deeper.
            (x < 1.5).then_some(0.5 + 16.0 * (x - 1.0))
        }
    }

    fn at(&self, spot: Spot, level: f64) -> Option<f64> {
        match spot {
            Spot::Bar => None,
            Spot::Water(y) => ((y - level).abs() < 0.6).then_some(0.0),
            Spot::Land(y) => self.earth(y - level),
            Spot::Stream(y) => self.earth(y - level).map(|c| c + 3.0),
        }
    }
}

struct Station {
    at: DVec2,
    side: DVec2,
    /// One of the player's points: the route goes through it.
    pin: bool,
    spots: Vec<Spot>,
}

/// The least work from the first of `pins` to the last. It starts at the level `first`, and ends
/// at `last` if that is given.
pub fn find(pins: &[DVec2], first: f64, last: Option<f64>, spot: &dyn Fn(DVec2) -> Spot, r: &Rules) -> Result<Found, Stop> {
    let half = (r.aside / ASIDE_M) as usize;
    let mut way: Vec<Station> = Vec::new();
    for w in pins.windows(2) {
        let long = w[0].distance(w[1]);
        let n = (long / ALONG_M).ceil().max(1.0) as usize;
        let side = (w[1] - w[0]).normalize_or_zero().perp();
        let wide = ((long * 0.3).min(r.aside) / ASIDE_M) as usize;
        for i in usize::from(!way.is_empty())..=n {
            let (at, pin) = (w[0].lerp(w[1], i as f64 / n as f64), i == 0 || i == n);
            let spots = (0..=half * 2)
                .map(|j| {
                    let off = j as f64 - half as f64;
                    if off.abs() as usize > if pin { 0 } else { wide } { Spot::Bar } else { spot(at + side * off * ASIDE_M) }
                })
                .collect();
            way.push(Station { at, side, pin, spots });
        }
    }
    // What is laid already stays when the next point is put down: each point is reached as well
    // as can be before going on. Only if that leads nowhere is the whole weighed anew.
    walk(&way, half, first, last, r, true).or_else(|_| walk(&way, half, first, last, r, false))
}

fn walk(way: &[Station], half: usize, first: f64, last: Option<f64>, r: &Rules, by_leg: bool) -> Result<Found, Stop> {
    let n = way.len();
    let wide = half * 2 + 1;
    // The levels it can run at: a whole number of locks from the first.
    let heights = way.iter().flat_map(|s| &s.spots).filter_map(|s| match s {
        Spot::Land(y) | Spot::Stream(y) | Spot::Water(y) => Some(*y),
        Spot::Bar => None,
    });
    let (lo, hi) = heights.fold((first, first), |(a, b), y| (a.min(y), b.max(y)));
    let down = (((first - lo) / r.lift).ceil() as usize + 1).min(40);
    let tall = down + (((hi - first) / r.lift).ceil() as usize + 1).min(40) + 1;
    let level = |k: usize| first + (k as f64 - down as f64) * r.lift;
    let id = |i: usize, j: usize, k: usize| (i * wide + j) * tall + k;
    // The work up to each station at each place and level; infinite from where none can go on.
    let mut sum = vec![0.0; (n + 1) * wide * tall];
    for i in 0..n {
        for j in 0..wide {
            for k in 0..tall {
                let c = r.at(way[i].spots[j], level(k)).map_or(f64::INFINITY, |c| (c + 1.0) * ALONG_M);
                sum[id(i + 1, j, k)] = sum[id(i, j, k)] + c;
            }
        }
    }
    let work = |a: usize, b: usize, j: usize, k: usize| {
        let (x, y) = (sum[id(a, j, k)], sum[id(b, j, k)]);
        if y.is_finite() { y - x } else { f64::INFINITY }
    };
    // (Past the first place that bars a lane its sums say nothing; that place alone is asked.)
    let one = |i: usize, j: usize, k: usize| r.at(way[i].spots[j], level(k)).map_or(f64::INFINITY, |c| (c + 1.0) * ALONG_M);
    let span = |a: usize, b: usize, j: usize, k: usize| {
        let w = work(a, b, j, k);
        if w.is_finite() { w } else { (a..b).map(|i| one(i, j, k)).sum() }
    };
    let run = (r.lock_run / ALONG_M).ceil() as usize;
    let dry = |a: usize, b: usize, j: usize| way[a..=b].iter().all(|s| matches!(s.spots[j], Spot::Land(_)));
    let whole = |a: usize, b: usize| way[a + 1..b].iter().all(|s| !s.pin);

    let mut cost = vec![f64::INFINITY; n * wide * tall];
    let mut back = vec![usize::MAX; n * wide * tall];
    cost[id(0, half, down)] = 0.0;
    let mut far = 0;
    let mut end = (f64::INFINITY, usize::MAX, None);
    // The last lock takes what is left to the water at the end, close before the shore.
    let shore = way.iter().rposition(|s| !matches!(s.spots[half], Spot::Water(_))).unwrap_or(0);
    for i in 0..n {
        if by_leg && way[i].pin && i > 0 && i + 1 < n {
            let at = |k: usize| id(i, half, k);
            let best = (0..tall).min_by(|a, b| cost[at(*a)].total_cmp(&cost[at(*b)])).unwrap_or(down);
            (0..tall).filter(|k| *k != best).for_each(|k| cost[at(k)] = f64::INFINITY);
        }
        for j in 0..wide {
            for k in 0..tall {
                let c = cost[id(i, j, k)];
                if !c.is_finite() {
                    continue;
                }
                far = i;
                if i + 1 == n {
                    let done = last.is_none_or(|y| (y - level(k)).abs() < 0.05);
                    if done && c < end.0 {
                        end = (c, id(i, j, k), None);
                    }
                    continue;
                }
                for to in j.saturating_sub(1)..=(j + 1).min(wide - 1) {
                    let turn = if to == j { 0.0 } else { 6.0 };
                    let c = c + turn + one(i + 1, to, k) + 0.02 * to.abs_diff(half) as f64 * ALONG_M / half.max(1) as f64;
                    if c < cost[id(i + 1, to, k)] {
                        (cost[id(i + 1, to, k)], back[id(i + 1, to, k)]) = (c, id(i, j, k));
                    }
                }
                let b = i + run;
                if b < n && whole(i, b) && dry(i, b, j) {
                    let mid = i + run / 2;
                    let mut step = |to: usize| {
                        let c = c + r.lock_run * 1.5 + span(i + 1, mid + 1, j, k) + span(mid + 1, b + 1, j, to);
                        if c < cost[id(b, j, to)] {
                            (cost[id(b, j, to)], back[id(b, j, to)]) = (c, id(i, j, k));
                        }
                    };
                    if k > 0 {
                        step(k - 1);
                    }
                    if k + 1 < tall {
                        step(k + 1);
                    }
                }
                if let Some(y) = last
                    && j == half
                    && b <= shore
                    && b + 6 > shore
                    && whole(i, n - 1)
                    && dry(i, b, j)
                    && (0.05..r.lift * 1.3).contains(&(y - level(k)).abs())
                {
                    let mid = i + run / 2;
                    let rest: Option<f64> = way[mid + 1..n].iter().map(|s| r.at(s.spots[j], y).map(|c| (c + 1.0) * ALONG_M)).sum();
                    let c = c + r.lock_run * 1.5 + span(i + 1, mid + 1, j, k) + rest.unwrap_or(f64::INFINITY);
                    if c < end.0 {
                        end = (c, id(i, j, k), Some(y - level(k)));
                    }
                }
            }
        }
    }
    if end.1 == usize::MAX {
        let next = &way[(far + 1).min(n - 1)];
        let near = next.spots.iter().skip(half.saturating_sub(4)).take(9);
        let barred = far + 1 < n && near.filter(|s| matches!(s, Spot::Bar)).count() > if next.pin { 8 } else { 4 };
        return Err(Stop { at: next.at, barred });
    }
    let place = |i: usize, j: usize| way[i].at + way[i].side * (j as f64 - half as f64) * ASIDE_M;
    let parts = |x: usize| (x / tall / wide, x / tall % wide, x % tall);
    let (mut line, mut locks) = (Vec::new(), Vec::new());
    let (_, mut at, rest) = end;
    if let Some(rise) = rest {
        let (i, j, _) = parts(at);
        line.extend((i + 1..n).rev().map(|i| place(i, j)));
        locks.push((place(i + run / 2, j), rise));
    }
    loop {
        let (i, j, k) = parts(at);
        line.push(place(i, j));
        if back[at] == usize::MAX {
            break;
        }
        let (from, _, was) = parts(back[at]);
        if was != k {
            line.extend((from + 1..i).rev().map(|i| place(i, j)));
            locks.push((place(from + run / 2, j), level(k) - level(was)));
        }
        at = back[at];
    }
    line.reverse();
    locks.reverse();
    Ok(Found { line, locks })
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Rules = Rules { cut: 5.0, bank: 5.0, lift: 4.0, lock_run: 60.0, aside: 160.0, arches: true };

    fn go(to: &[DVec2], land: impl Fn(DVec2) -> Spot) -> Result<Found, Stop> {
        find(to, 0.0, None, &land, &R)
    }

    fn off(f: &Found) -> f64 {
        f.line.iter().map(|p| p.y.abs()).fold(0.0, f64::max)
    }

    const STRAIGHT: [DVec2; 2] = [DVec2::ZERO, DVec2::new(1200.0, 0.0)];

    #[test]
    fn small_humps_and_hollows_are_dug_and_banked_not_gone_round() {
        let f = go(&STRAIGHT, |p| Spot::Land(3.0 * (p.x / 60.0).sin() * (p.y / 90.0).cos())).unwrap();
        assert_eq!(off(&f), 0.0);
        assert!(f.locks.is_empty());
    }

    #[test]
    fn it_goes_round_a_knoll_too_high_to_cut() {
        let f = go(&STRAIGHT, |p| Spot::Land(14.0 * (-p.distance_squared(DVec2::new(600.0, 20.0)) / 6000.0).exp())).unwrap();
        assert!(off(&f) > 40.0, "{}", off(&f));
        assert!(f.locks.is_empty());
    }

    #[test]
    fn a_long_rise_takes_locks() {
        let f = go(&STRAIGHT, |p| Spot::Land((p.x - 300.0).clamp(0.0, 600.0) * 0.04)).unwrap();
        let up: f64 = f.locks.iter().map(|l| l.1).sum();
        assert!((20.0..=28.0).contains(&up), "{up}");
        assert_eq!(off(&f), 0.0);
    }

    #[test]
    fn a_wall_stops_it_and_says_where() {
        let stop = go(&STRAIGHT, |p| if p.x > 700.0 { Spot::Bar } else { Spot::Land(0.0) }).unwrap_err();
        assert!(stop.barred && (stop.at.x - 700.0).abs() < 20.0);
        let stop = go(&STRAIGHT, |p| Spot::Land(if p.x > 700.0 { 60.0 } else { 0.0 })).unwrap_err();
        assert!(!stop.barred && (stop.at.x - 700.0).abs() < 60.0, "{stop:?}");
    }

    #[test]
    fn what_is_laid_stays_when_a_point_is_added() {
        let land = |p: DVec2| Spot::Land(9.0 * (p.x / 170.0).sin() * (p.y / 130.0 + 0.4).cos());
        let two = go(&STRAIGHT, land).unwrap();
        let three = go(&[STRAIGHT[0], STRAIGHT[1], DVec2::new(1500.0, 700.0)], land).unwrap();
        assert_eq!(three.line[..two.line.len()], two.line);
        assert_eq!(three.locks[..two.locks.len()], two.locks);
    }

    #[test]
    fn it_ends_at_the_level_of_the_water_it_opens_into() {
        let land = |p: DVec2| if p.x > 1100.0 { Spot::Water(6.5) } else { Spot::Land(p.x * 0.006) };
        let f = find(&STRAIGHT, 0.0, Some(6.5), &land, &R).unwrap();
        assert!((f.locks.iter().map(|l| l.1).sum::<f64>() - 6.5).abs() < 1e-9);
    }
}
