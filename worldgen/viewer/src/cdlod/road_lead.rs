//! Lays the viewer's own roads so that they cross canals and railways well: a stand-in for
//! whoever builds them in the game. What stands at a crossing is none of its business; the
//! shaders see to that from the lines (crossings.wgsl).

use glam::{DVec2, DVec3};

use super::canal::{Canals, Class};
use super::railway::Railways;
use super::roads::{Road, Way};
use super::waits::{Gate, Openings};

/// Straight run up to a crossing (m).
const RUN_M: f64 = 16.0;
const FOOT_RUN_M: f64 = 5.0;
/// From the water to the end of a footpath's swing bridge, as in crossings.wgsl `swing`: gap,
/// pivot, tail and approach (m).
const FOOT_MORE_M: f64 = 0.6 + 2.1 + 4.0 + 4.0;
/// How much less that is on the bank a swing bridge reaches than on the one it turns on (m;
/// `swing` in crossings.wgsl): the leaf's half width and its tail.
const FOOT_LESS_M: f64 = 2.1 + 4.0;
const CAR_LESS_M: f64 = 4.9 + 6.0;
/// A road that would cross a line and come back within this stays on its side (m).
const STRAY_M: f64 = 60.0;

/// How near a boat or a train is when what it passes begins to open (m). Keep in step with
/// `opens` in crossings.wgsl.
pub const OPENS_M: [(&str, f64); 5] = [("foot", 60.0), ("swing", 60.0), ("broad", 46.0), ("ship", 120.0), ("level", 130.0)];

/// Where a road was led over something.
#[derive(Debug, Clone)]
pub struct Site {
    road: usize,
    pub pos: DVec2,
    /// Height of what it crosses (m).
    level: f64,
    /// From its middle to the end of the roadway (m).
    half: f64,
    of: Of,
    /// For the headless tools.
    pub name: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Of {
    /// Line or canal, and how far along it (m).
    Rail(usize, f64),
    Canal(usize, f64),
}

/// Where two ways cross: how far along each (points, and share of the step after).
pub fn meets(a: &[DVec2], b: &[DVec2]) -> Vec<(f64, f64)> {
    const RUN: usize = 32;
    // The other way in runs with their boxes, so that most of it is passed over.
    let runs: Vec<(usize, DVec2, DVec2)> = (0..b.len().saturating_sub(1))
        .step_by(RUN)
        .map(|k| {
            let run = &b[k..(k + RUN + 1).min(b.len())];
            let lo = run.iter().fold(DVec2::INFINITY, |m, p| m.min(*p));
            (k, lo, run.iter().fold(DVec2::NEG_INFINITY, |m, p| m.max(*p)))
        })
        .collect();
    let mut out = Vec::new();
    for (i, p) in a.windows(2).enumerate() {
        let (lo, hi) = (p[0].min(p[1]), p[0].max(p[1]));
        let d = p[1] - p[0];
        for (k, _, _) in runs.iter().filter(|r| r.1.cmple(hi).all() && r.2.cmpge(lo).all()) {
            for (j, q) in b.windows(2).enumerate().skip(*k).take(RUN) {
                let e = q[1] - q[0];
                let det = d.perp_dot(e);
                if det == 0.0 {
                    continue;
                }
                let (t, u) = ((q[0] - p[0]).perp_dot(e) / det, (q[0] - p[0]).perp_dot(d) / det);
                if (0.0..1.0).contains(&t) && (0.0..1.0).contains(&u) {
                    out.push((i as f64 + t, j as f64 + u));
                }
            }
        }
    }
    out
}

/// Leads the roads square across all they meet.
pub fn lead(roads: &mut [Road], rails: &Railways, canals: &Canals) -> Vec<Site> {
    let mut out = Vec::new();
    for (k, road) in roads.iter_mut().enumerate() {
        for line in &rails.lines {
            keep_side(road, &line.points, 24.0, |j| line.on_earth(j));
        }
        for canal in &canals.canals {
            road.free_near(canal.line(), canal.gauge.half + 40.0);
            keep_side(road, canal.line(), canal.gauge.half + canal.gauge.path + 14.0, |j| canal.is_dug(j));
        }
        // Leading it over one may bring it over another.
        for round in 0..4 {
            let mut hits: Vec<(f64, Of)> = Vec::new();
            for (l, line) in rails.lines.iter().enumerate() {
                let met = meets(&road.points, &line.points).into_iter().filter(|(_, j)| line.on_earth(*j as usize));
                hits.extend(met.map(|(i, j)| (i, Of::Rail(l, j * line.step))));
            }
            for (c, canal) in canals.canals.iter().enumerate() {
                hits.extend(canal.crossed(&road.points).into_iter().map(|(i, s)| (i, Of::Canal(c, s))));
            }
            hits.retain(|(i, _)| !road.is_over(*i as usize + 1));
            if hits.is_empty() || round == 3 {
                if !hits.is_empty() {
                    let at: Vec<DVec2> = hits.iter().map(|h| road.points[h.0 as usize].round()).collect();
                    log::warn!("road {:?} is not led over what it meets at {at:?}", road.towns);
                }
                break;
            }
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));
            // From the far end back, so that what is still to come keeps its place.
            let mut before = usize::MAX;
            for n in (0..hits.len()).rev() {
                let (i, of) = (hits[n].0 as usize, hits[n].1);
                let after = if n == 0 { 0 } else { hits[n - 1].0 as usize + 1 };
                let along = road.points[(i + 7).min(road.points.len() - 1)] - road.points[i.saturating_sub(6)];
                let (pos, level, way, half, of, name) = place(of, road.way, rails, canals, &out);
                let ahead = if way.perp().dot(along) < 0.0 { -way.perp() } else { way.perp() };
                // It goes over at something of a slant if that is its way.
                let most: f64 = match name {
                    "narrow" => 0.5,
                    "swing" | "broad" | "ship" | "level" => 0.2,
                    _ => 0.0,
                };
                let slant = (along.dot(ahead.perp()) / along.dot(ahead).max(1e-3)).clamp(-most, most);
                let ahead = (ahead + ahead.perp() * slant).normalize();
                let half = half * (1.0 + slant * slant).sqrt() + slant.abs() * 5.0;
                let less = match name {
                    "foot" => FOOT_LESS_M,
                    "swing" => CAR_LESS_M,
                    _ => 0.0,
                };
                before = road.lead_over(i, (after, before), pos, ahead, [half, half - less], RUN_M);
                out.push(Site { road: k, pos, level, half, of, name });
            }
        }
    }
    out
}

/// Footpaths for the lock-keepers: from the lock along the bank, over the canal and back on the
/// other side to where the towpath meets the lock.
pub fn footpaths(roads: &mut Vec<Road>, sites: &mut Vec<Site>, rails: &Railways, canals: &Canals) {
    let met = roads.len();
    for (c, canal) in canals.canals.iter().enumerate() {
        for ways in canal.towpaths([FOOT_MORE_M, FOOT_MORE_M - FOOT_LESS_M], FOOT_RUN_M) {
            for way in ways {
                let (pos, level, _, half, of, name) = place(Of::Canal(c, way.s), Way::Foot, rails, canals, &[]);
                let free = sites.iter().all(|x| x.pos.distance(pos) > x.half + 40.0)
                    && rails.lines.iter().all(|l| meets(&way.points, &l.points).is_empty())
                    && canals.canals.iter().enumerate().all(|(k, o)| o.crossed(&way.points).len() == usize::from(k == c))
                    && roads[..met].iter().all(|r| meets(&way.points, &r.points).is_empty());
                if free {
                    sites.push(Site { road: roads.len(), pos, level, half, of, name });
                    roads.push(Road::along(way.points, Way::Foot, Some(way.last + 1)));
                    break;
                }
            }
        }
    }
}

/// The place to cross at, the way what is crossed runs there, and how much road that takes.
fn place(of: Of, road: Way, rails: &Railways, canals: &Canals, sites: &[Site]) -> (DVec2, f64, DVec2, f64, Of, &'static str) {
    match of {
        Of::Rail(l, s) => {
            let line = &rails.lines[l];
            let (p, q) = (line.at(s), line.at(s + 2.0) - line.at(s - 2.0));
            let high = line.height(s);
            // (As in crossings.wgsl `over_rail`.)
            let (half, name) = match high {
                h if h > 5.5 => (6.0, "under"),
                h if h < -6.0 => (10.0 + h.abs().min(11.6) / 0.85, "over"),
                _ => (6.2, "level"),
            };
            (DVec2::new(p.x, p.z), p.y, DVec2::new(q.x, q.z).normalize_or(DVec2::X), half, of, name)
        }
        Of::Canal(c, s) => {
            let built: Vec<f64> = sites
                .iter()
                .filter_map(|x| match x.of {
                    Of::Canal(k, s) if k == c => Some(s),
                    _ => None,
                })
                .collect();
            let site = canals.canals[c].bridge_site(s, &built);
            let (more, name) = match canals.canals[c].gauge.class {
                Class::Narrow | Class::Broad if road == Way::Foot => (FOOT_MORE_M, "foot"),
                Class::Narrow | Class::Broad if road == Way::Car => (0.6 + 4.9 + 6.0 + 5.5, "swing"),
                Class::Narrow => (site.path + 3.7, "narrow"),
                Class::Broad => (site.path * 0.5 + 3.8, "broad"),
                Class::Ship => (site.path * 0.5 + 6.5, "ship"),
            };
            (site.pos, site.bank, site.ahead, site.half + more, Of::Canal(c, site.s), name)
        }
    }
}

/// A road that strays over a line and soon comes back keeps to its own side instead.
fn keep_side(road: &mut Road, line: &[DVec2], off_m: f64, counts: impl Fn(usize) -> bool) {
    let hits = meets(&road.points, line);
    let mut n = 0;
    while n + 1 < hits.len() {
        let ((i0, j0), (i1, j1)) = (hits[n], hits[n + 1]);
        let (from, to) = (i0 as usize + 1, i1 as usize + 1);
        let near = |p: DVec2| {
            let (lo, hi) = (j0.min(j1) as usize, (j0.max(j1) as usize + 2).min(line.len()));
            let at = |a: &usize| line[*a].distance_squared(p);
            (lo..hi).min_by(|a, b| at(a).total_cmp(&at(b))).unwrap_or(lo)
        };
        let strays = (from..to).all(|k| !road.is_over(k) && line[near(road.points[k])].distance(road.points[k]) < STRAY_M);
        let counts = counts(j0 as usize) || counts(j1 as usize);
        if !(counts && strays && !road.is_over(to)) {
            n += 1;
            continue;
        }
        let ahead = |k: usize| (line[(k + 1).min(line.len() - 1)] - line[k.saturating_sub(1)]).normalize_or(DVec2::X);
        let k0 = j0 as usize;
        let side = (road.points[from - 1] - line[k0]).dot(ahead(k0).perp()).signum();
        for k in from..to {
            let j = near(road.points[k]);
            road.points[k] = line[j] + ahead(j).perp() * side * off_m;
        }
        n += 2;
    }
}

/// Tells the roads when their walkers must wait: while a boat or a train is as near as opens
/// what they would cross (`OPENS_M`).
pub fn waits(sites: &[Site], roads: &mut [Road], rails: &Railways, canals: &Canals) {
    for x in sites {
        let Some((_, near)) = OPENS_M.iter().find(|o| o.0 == x.name) else { continue };
        let when: Vec<Openings> = match x.of {
            Of::Canal(c, s) => canals.canals[c].boats_near(s, *near),
            Of::Rail(l, s) => rails.passing(l, s, *near),
        };
        if !when.is_empty() {
            roads[x.road].gates.push(Gate { pos: x.pos, half: x.half + 4.0, when });
        }
    }
}

/// For the headless tools: `road-<foot|swing|narrow|broad|ship|level|over|under>[:n]`.
#[cfg(not(target_arch = "wasm32"))]
pub fn site(all: &[Site], tag: &str) -> Option<DVec3> {
    let (tag, nth) = tag.split_once(':').map_or((tag, 0), |(t, n)| (t, n.parse().unwrap_or(0)));
    let name = tag.strip_prefix("road-")?;
    all.iter().filter(|x| x.name == name).map(|x| DVec3::new(x.pos.x, x.level, x.pos.y)).nth(nth)
}

/// What each road was led over and, for walkers, when it is first shut.
pub fn summary(all: &[Site], roads: &[Road]) -> String {
    let one = |x: &Site| {
        let gate = roads[x.road].gates.iter().find(|g| g.pos == x.pos);
        let ups = gate.iter().flat_map(|g| &g.when).flat_map(|w| w.ups.iter().take(2));
        let ups: String = ups.map(|u| format!(" {:.0}-{:.0} s", u.0, u.1)).collect();
        format!("{} {:.0},{:.0}{ups}", x.name, x.pos.x, x.pos.y)
    };
    all.iter().map(one).collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_road_that_strays_over_a_line_keeps_to_its_side() {
        let line: Vec<DVec2> = (0..60).map(|k| DVec2::new(f64::from(k) * 16.0, 0.0)).collect();
        let way = |f: &dyn Fn(f64) -> f64| Road::along((0..60).map(|k| DVec2::new(f64::from(k) * 14.0, f(f64::from(k)))).collect(), Way::Lane, None);
        let mut strays = way(&|k| 30.0 - 45.0 * (-(k - 30.0).powi(2) / 40.0).exp());
        assert_eq!(meets(&strays.points, &line).len(), 2);
        keep_side(&mut strays, &line, 17.0, |_| true);
        assert!(meets(&strays.points, &line).is_empty());
        // One that goes to the other side still does, once, and square after it is led over.
        let mut over = way(&|k| 30.0 - k * 1.2);
        keep_side(&mut over, &line, 17.0, |_| true);
        let hits = meets(&over.points, &line);
        assert_eq!(hits.len(), 1);
        let at = DVec2::new(hits[0].1 * 16.0, 0.0);
        over.lead_over(hits[0].0 as usize, (0, usize::MAX), at, DVec2::NEG_Y, [8.0, 5.0], RUN_M);
        let hits = meets(&over.points, &line);
        assert_eq!(hits.len(), 1);
        let k = hits[0].0 as usize;
        assert!(over.is_over(k + 1), "not marked as carried over");
        let d = (over.points[k + 1] - over.points[k]).normalize();
        assert!(d.dot(DVec2::NEG_Y) > 0.999, "crosses askew: {d}");
        let ends = [over.points[k].distance(at), over.points[k + 1].distance(at)];
        assert!((ends[0] - 8.0).abs() + (ends[1] - 5.0).abs() < 1e-6, "road stops short of the bridge: {ends:?}");
        assert!(over.points.windows(2).all(|w| w[0].distance(w[1]) < 40.0));
    }
}
