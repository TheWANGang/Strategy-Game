//! Room between what runs across the land. Each line is planned for its own ends, so two that
//! seek the same easy ground come to lie on top of each other. Here a line that runs alongside
//! others eases off them until there is a little land between; one that crosses them still does,
//! at an angle that is easier to see. And each goes by the lie of the land as far as its kind must:
//! it moves along the slope to where the ground has the height it would like to run at. Nothing
//! here knows what kind of line anything is.

use std::collections::HashMap;

use glam::DVec2;

use super::railway::blur;

const CELL_M: f64 = 64.0;

struct Piece {
    line: usize,
    a: DVec2,
    b: DVec2,
    half: f64,
}

/// The lines others keep off.
#[derive(Default)]
pub struct Room {
    pieces: Vec<Piece>,
    cells: HashMap<(i64, i64), Vec<usize>>,
    lines: usize,
}

/// How a line gives way.
pub struct Ease {
    /// Half its own width, and the land it wants beside it (m).
    pub half: f64,
    pub gap: f64,
    /// Over what length it bends (m), and how far it may be moved.
    pub bend: f64,
    pub most: f64,
    /// The tightest curve it may take (m).
    pub radius: f64,
}

/// The land a line is led over.
pub struct Lie<'a> {
    /// Its height, or none where the line may not go.
    pub height: &'a dyn Fn(DVec2) -> Option<f64>,
    /// The steepest it cares to run (rise over run), and how much it goes out of its way for
    /// that: 0 not at all, 1 as far as it can.
    pub grade: f64,
    pub strict: f64,
    /// Ground steeper than this along its way it takes as it comes.
    pub takes: f64,
}

impl Lie<'_> {
    /// How each point of a line should move along the slope to lie at the level it would run at.
    fn pull(&self, points: &[DVec2], step: f64) -> Vec<DVec2> {
        let n = points.len();
        let mut last = 0.0;
        let ground: Vec<f64> = points
            .iter()
            .map(|p| {
                last = (self.height)(*p).unwrap_or(last);
                last
            })
            .collect();
        // Midway between the lowest line over the ground and the highest under it.
        let eased = blur(&ground, (60.0 / step).max(1.0));
        let bound = |up: f64| {
            let mut e: Vec<f64> = eased.iter().map(|y| y * up).collect();
            for k in 1..n {
                e[k] = e[k].max(e[k - 1] - self.grade * step);
            }
            for k in (0..n - 1).rev() {
                e[k] = e[k].max(e[k + 1] - self.grade * step);
            }
            e.into_iter().map(|y| y * up).collect::<Vec<f64>>()
        };
        let (hi, lo) = (bound(1.0), bound(-1.0));
        let w = ((40.0 / step).round() as usize).max(1);
        (0..n)
            .map(|k| {
                let (a, b) = (k.saturating_sub(w), (k + w).min(n - 1));
                let side = (points[b] - points[a]).normalize_or_zero().perp();
                let run = (b - a) as f64 * step;
                if (ground[b] - ground[a]).abs() / run > self.takes {
                    return DVec2::ZERO;
                }
                let (Some(l), Some(r)) = ((self.height)(points[k] - side * 40.0), (self.height)(points[k] + side * 40.0)) else {
                    return DVec2::ZERO;
                };
                let rise = (r - l) / 80.0;
                let off = (hi[k] + lo[k]) * 0.5 - ground[k];
                side * (off * rise / (rise * rise + 0.002)).clamp(-40.0, 40.0) * self.strict
            })
            .collect()
    }
}

fn cell(p: DVec2) -> (i64, i64) {
    ((p.x / CELL_M).floor() as i64, (p.y / CELL_M).floor() as i64)
}

impl Room {
    /// `half`: half the width it takes up (m).
    pub fn add(&mut self, line: &[DVec2], half: f64) {
        self.add_net(line.windows(2).map(|w| ([w[0], w[1]], half)));
    }

    /// Pieces that belong together, as a river and what flows into it do: only the nearest counts.
    pub fn add_net(&mut self, pieces: impl Iterator<Item = ([DVec2; 2], f64)>) {
        for ([a, b], half) in pieces {
            let k = self.pieces.len();
            self.pieces.push(Piece { line: self.lines, a, b, half });
            let (lo, hi) = (cell(a.min(b)), cell(a.max(b)));
            for y in lo.1..=hi.1 {
                for x in lo.0..=hi.0 {
                    self.cells.entry((x, y)).or_default().push(k);
                }
            }
        }
        self.lines += 1;
    }

    /// Whether a place lies on one of the lines, or within `more` metres of it.
    pub fn holds(&self, p: DVec2, more: f64) -> bool {
        let (lo, hi) = (cell(p - 32.0), cell(p + 32.0));
        (lo.1..=hi.1).flat_map(|y| (lo.0..=hi.0).map(move |x| (x, y))).any(|c| {
            self.cells.get(&c).into_iter().flatten().map(|k| &self.pieces[*k]).any(|q| {
                let ab = q.b - q.a;
                let t = ((p - q.a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
                p.distance(q.a + ab * t) < q.half + more
            })
        })
    }

    /// Which way, and how far, something at `p` going along `dir` must move to have its room.
    fn push(&self, p: DVec2, dir: DVec2, e: &Ease) -> DVec2 {
        // Of each line the nearest piece.
        let mut near: Vec<(usize, f64, DVec2)> = Vec::new();
        let (lo, hi) = (cell(p - 96.0), cell(p + 96.0));
        for y in lo.1..=hi.1 {
            for x in lo.0..=hi.0 {
                for q in self.cells.get(&(x, y)).into_iter().flatten().map(|k| &self.pieces[*k]) {
                    let ab = q.b - q.a;
                    let t = ((p - q.a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
                    let off = p - q.a - ab * t;
                    let short = e.half + q.half + e.gap - off.length();
                    // What goes across is only crossed; what runs alongside is given room.
                    let beside = ((dir.dot(ab.normalize_or_zero()).abs() - 0.5) / 0.35).clamp(0.0, 1.0);
                    if short <= 0.0 || beside <= 0.0 {
                        continue;
                    }
                    let side = off.normalize_or(ab.perp().normalize_or_zero());
                    let one = (q.line, short, side * short * beside);
                    match near.iter_mut().find(|n| n.0 == q.line) {
                        Some(n) if n.1 >= short => {}
                        Some(n) => *n = one,
                        None => near.push(one),
                    }
                }
            }
        }
        // (In the order of the lines, so that every client sums alike.)
        near.sort_by_key(|n| n.0);
        near.iter().map(|n| n.2).sum()
    }

    /// Moves a line off those it runs beside, and to where it lies well on the land. `free`: 0
    /// where a point must stay, up to 1.
    pub fn ease(&self, points: &mut [DVec2], e: &Ease, lie: Option<&Lie>, free: impl Fn(usize) -> f64) {
        let n = points.len();
        if n < 3 {
            return;
        }
        let step = (points.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() / (n - 1) as f64).max(0.1);
        let sigma = (e.bend / step).max(1.0);
        let from = points.to_vec();
        // It only ever moves to the side of where it was planned, so it cannot double back.
        let w = ((e.radius * 0.5 / step).round() as usize).max(1);
        let side: Vec<DVec2> =
            (0..n).map(|k| (from[(k + w).min(n - 1)] - from[k.saturating_sub(w)]).normalize_or_zero().perp()).collect();
        let free: Vec<f64> = (0..n).map(|k| free(k).clamp(0.0, 1.0)).collect();
        let rounds = if lie.is_some_and(|l| l.strict > 0.0) { 36 } else { 12 };
        for round in 0..rounds {
            // The land first; the last rounds are for the neighbours alone.
            let mut want = match lie {
                Some(l) if round + 12 < rounds => l.pull(points, step),
                _ => vec![DVec2::ZERO; n],
            };
            let dir = |k: usize| (points[(k + 1).min(n - 1)] - points[k.saturating_sub(1)]).normalize_or_zero();
            for k in (0..n).filter(|k| free[*k] > 0.0) {
                want[k] += self.push(points[k], dir(k), e);
            }
            let x = blur(&want.iter().map(|p| p.x).collect::<Vec<_>>(), sigma);
            let y = blur(&want.iter().map(|p| p.y).collect::<Vec<_>>(), sigma);
            for k in 0..n {
                let off = points[k] - from[k] + DVec2::new(x[k], y[k]) * 0.6 * free[k];
                let to = from[k] + side[k] * off.dot(side[k]).clamp(-e.most, e.most);
                // Nothing is moved to where it may not go.
                if lie.is_none_or(|l| (l.height)(to).is_some() || (l.height)(points[k]).is_none()) {
                    points[k] = to;
                }
            }
            straighten(points, step, e.radius, &free);
            // Moved along, its points bunch and spread; it stays a smooth line.
            let was = points.to_vec();
            for k in (1..n - 1).filter(|k| free[*k] > 0.0) {
                points[k] = was[k].lerp((was[k - 1] + was[k + 1]) * 0.5, 0.5 * free[k]);
            }
        }
    }
}

/// Opens out the curves of a line that are tighter than `radius`.
fn straighten(points: &mut [DVec2], step: f64, radius: f64, free: &[f64]) {
    let n = points.len();
    let w = ((radius * 0.5 / step).round() as usize).max(1);
    for _ in 0..8 {
        let was = points.to_vec();
        for k in (1..n - 1).filter(|k| free[*k] > 0.0) {
            let w = w.min(k).min(n - 1 - k);
            let run = w as f64 * step;
            let off = (was[k - w] + was[k + w]) * 0.5 - was[k];
            // How far a curve of that radius stands off its chord.
            let over = (off.length() - run * run / (2.0 * radius)).max(0.0);
            points[k] += off.normalize_or_zero() * over * 0.5;
        }
    }
}

/// How free a line is by how far each point lies from its ends: held for `hold_m`, then let go
/// over as much again.
pub fn held_ends(points: &[DVec2], hold_m: f64) -> Vec<f64> {
    let mut s = vec![0.0];
    for w in points.windows(2) {
        s.push(s[s.len() - 1] + w[0].distance(w[1]));
    }
    let all = s[s.len() - 1];
    s.iter().map(|s| ((s.min(all - s) - hold_m) / hold_m).clamp(0.0, 1.0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const E: Ease = Ease { half: 4.0, gap: 20.0, bend: 40.0, most: 60.0, radius: 40.0 };

    fn line(f: impl Fn(f64) -> f64) -> Vec<DVec2> {
        (0..80).map(|k| DVec2::new(f64::from(k) * 14.0, f(f64::from(k) * 14.0))).collect()
    }

    #[test]
    fn a_line_beside_another_gets_room() {
        let mut room = Room::default();
        room.add(&line(|_| 0.0), 6.0);
        let mut way = line(|_| 9.0);
        let free = held_ends(&way, 100.0);
        room.ease(&mut way, &E, None, |k| free[k]);
        assert_eq!(way[0], DVec2::new(0.0, 9.0), "its ends stay");
        assert!(way[30..50].iter().all(|p| p.y > 24.0 && p.y < 45.0), "{:?}", &way[38..42]);
    }

    #[test]
    fn a_line_across_another_is_left_alone() {
        let mut room = Room::default();
        room.add(&line(|_| 0.0), 6.0);
        let mut way: Vec<DVec2> = (0..40).map(|k| DVec2::new(500.0, f64::from(k) * 14.0 - 280.0)).collect();
        let was = way.clone();
        room.ease(&mut way, &E, None, |_| 1.0);
        assert_eq!(way, was);
    }

    #[test]
    fn a_strict_line_goes_round_a_hill_and_a_loose_one_over_it() {
        // A ridge falls away to one side: further out the ground is level.
        let height = |p: DVec2| Some(30.0 * (-((p.x - 560.0) / 180.0).powi(2) - (p.y / 120.0).powi(2)).exp());
        let lead = |strict: f64| {
            let mut way = line(|_| 30.0);
            let free = held_ends(&way, 80.0);
            let e = Ease { bend: 60.0, most: 250.0, ..E };
            Room::default().ease(&mut way, &e, Some(&Lie { height: &height, grade: 0.02, strict, takes: 1.0 }), |k| free[k]);
            way.iter().map(|p| height(*p).unwrap_or(0.0)).fold(0.0, f64::max)
        };
        let (strict, loose) = (lead(1.0), lead(0.0));
        assert!(strict < loose * 0.6, "climbs {strict:.1} m, not {loose:.1} m");
    }
}
