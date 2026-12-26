//! Where a village's docks can be: out from a shore or along the bank of a river, by water that
//! carries boats (`Waters`), with a path to it from the streets. They can lie some way off, as few
//! villages have plots at such water.

use super::*;
use crate::waters::Waters;

/// The most a village can have.
const MOST: usize = 3;
/// The narrowest river (m, to the middle) that boats sail from.
const RIVER_HALF_M: f64 = 10.0;
/// The longest way there from a street (m).
const WALK_M: f64 = 500.0;
/// No further from the hearth than this (m).
const FAR_M: f64 = 750.0;
/// Docks are no nearer to each other than this (m).
const APART_M: f64 = 60.0;
/// Half the width of what is marked and clicked (m), which is wider than the planks.
const CLICK_HALF_M: f64 = 6.0;
/// How many places are looked at closely.
const TRIED: usize = 24;
/// How far (m) from a landing stage the water is that boats go out by.
const AFLOAT_M: f64 = 160.0;
/// Fewer places than this in a lake (cells) are no water to sail.
const LEAST_WATER: u32 = 10;

/// A place for a dock.
pub(in crate::cdlod) struct DockSite {
    stage: Stage,
    path: Track,
}

impl DockSite {
    pub(in crate::cdlod) fn middle(&self) -> DVec2 {
        self.stage.at
    }

    /// The same, and which way it goes from the shore.
    pub(in crate::cdlod) fn stage(&self) -> (DVec2, f64) {
        (self.stage.at, self.stage.yaw)
    }

    pub(in crate::cdlod) fn outline(&self) -> Vec<DVec2> {
        self.stage.rect(CLICK_HALF_M).corners().to_vec()
    }

    pub(in crate::cdlod) fn path(&self) -> &[DVec2] {
        &self.path.points
    }
}

/// A landing stage.
#[derive(Clone, Copy)]
struct Stage {
    /// Its middle, and which way it goes from the foot.
    at: DVec2,
    yaw: f64,
    /// To dry land from its foot.
    ashore: DVec2,
}

impl Stage {
    /// Points along it.
    fn along(self) -> impl Iterator<Item = DVec2> {
        (-5..=5).map(move |k| self.at + unit(self.yaw) * DOCK_LONG_M * f64::from(k) * 0.1)
    }

    fn rect(self, half_wide: f64) -> Rect {
        Rect { c: self.at, yaw: self.yaw, half: DVec2::new(DOCK_LONG_M * 0.5, half_wide) }
    }

    fn foot(self) -> DVec2 {
        self.at - unit(self.yaw) * DOCK_LONG_M * 0.5
    }
}

/// Landing stages out from the shores of lakes and the sea.
fn on_shores(land: &Land, hearth: DVec2, from: impl Iterator<Item = DVec2>) -> Vec<Stage> {
    const RAYS: u32 = 48;
    const STEP: f64 = 8.0;
    let ray = |(c, k): (DVec2, u32)| {
        let way = unit(f64::from(k) * std::f64::consts::TAU / f64::from(RAYS));
        let line = (1..=(FAR_M / STEP) as u32).map(|i| c + way * f64::from(i) * STEP);
        let wet = line.take_while(|p| p.distance(hearth) < FAR_M).find(|p| land.freeboard(*p) < DOCK_OVER_M)?;
        // Closer to where the land ends.
        let at = (0..=8).map(|i| wet - way * f64::from(8 - i)).find(|p| land.freeboard(*p) < DOCK_OVER_M)?;
        // Down the slope of the shore.
        let rise = |d: DVec2| land.freeboard(at + d * 6.0) - land.freeboard(at - d * 6.0);
        let out = -DVec2::new(rise(DVec2::X), rise(DVec2::Y)).normalize_or(-way);
        let far = DOCK_LONG_M - DOCK_ON_LAND_M;
        let is_open = [6.0, far * 0.6, far].iter().all(|d| land.freeboard(at + out * *d) < 0.0);
        is_open.then(|| Stage { at: at + out * (DOCK_LONG_M * 0.5 - DOCK_ON_LAND_M), yaw: angle(out), ashore: -out })
    };
    from.flat_map(|c| (0..RAYS).map(move |k| (c, k))).filter_map(ray).collect()
}

/// Whether a village with its hearth there would have a shore to land at no further off than a
/// walk. It takes far less time than to lay one out.
pub(in crate::cdlod) fn has_landing(world: &World, cell_m: f64, hearth: DVec2) -> bool {
    let land = Land { world, cell_m, streams: Vec::new() };
    on_shores(&land, hearth, std::iter::once(hearth)).iter().any(|s| s.foot().distance(hearth) < WALK_M)
}

impl Settlement {
    /// The places there are for docks, the nearest by foot first.
    pub(in crate::cdlod) fn dock_sites(&self, world: &World, cell_m: f64, waters: &Waters) -> Vec<DockSite> {
        let land = Land { world, cell_m, streams: Vec::new() };
        let on_street: Vec<(usize, usize, DVec2)> =
            self.streets.iter().enumerate().filter(|(_, s)| !s.in_field).flat_map(|(k, s)| s.points.iter().enumerate().map(move |(j, p)| (k, j, *p))).collect();
        let bridges: Vec<DVec2> =
            self.crossings.iter().flat_map(|c| &c.pieces.houses).flat_map(|h| (-5..=5).map(move |k| h.pos + unit(f64::from(h.yaw)) * f64::from(h.length) * 0.1 * f64::from(k))).collect();
        let free = |s: &Stage| s.along().all(|p| self.parcels.iter().all(|o| o.distance(p) > 1.0) && bridges.iter().all(|b| b.distance(p) > DOCK_CLEAR_M));
        let afloat = |s: &Stage| waters.haven(s.at, AFLOAT_M, 0.0).is_some_and(|w| waters.size_of(w.body) >= LEAST_WATER);
        let from = std::iter::once(self.hearth).chain(self.streets.iter().filter(|s| !s.in_field).filter_map(|s| s.points.last().copied()));
        let to_street = |p: DVec2| on_street.iter().map(|q| q.2.distance(p)).fold(f64::INFINITY, f64::min);
        let stages = on_shores(&land, self.hearth, from).into_iter().filter(|s| afloat(s)).chain(self.on_rivers(waters));
        let mut near: Vec<(f64, Stage)> = stages.map(|s| (to_street(s.foot()), s)).filter(|(_, s)| free(s)).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut stages: Vec<Stage> = Vec::new();
        for (_, s) in near {
            if stages.len() < TRIED && stages.iter().all(|o| o.at.distance(s.at) > APART_M * 0.5) {
                stages.push(s);
            }
        }

        // The way to each, as to a field: its foot is the gate.
        let homes: Vec<Rect> = self.parcels[..=self.rows].iter().chain(&self.parcels[self.rows + self.tilled + 1..]).map(|p| p.rect).collect();
        let gate = |s: &Stage| {
            let rect = Rect { c: s.foot() + s.ashore * 7.0, yaw: s.yaw, half: DVec2::splat(7.0) };
            Parcel::new(rect, Purpose::Farmland, 1.0, 0, 0)
        };
        let ends: Vec<Parcel> = self.fields().iter().cloned().chain(stages.iter().map(gate)).collect();
        let ways = tracks(&land, &on_street, &self.streams, &homes, &ends, WALK_M).into_iter().skip(self.tilled);
        let long = |t: &Track| t.points.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>();
        let mut ways: Vec<(f64, Stage, Track)> = stages.iter().zip(ways).filter_map(|(s, w)| w.map(|w| (long(&w), *s, w))).collect();
        ways.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut sites: Vec<DockSite> = Vec::new();
        for (_, stage, mut path) in ways {
            path.points.push(stage.foot());
            if sites.len() < MOST && sites.iter().all(|s| s.stage.at.distance(stage.at) > APART_M) {
                sites.push(DockSite { stage, path });
            }
        }
        sites
    }

    /// Landing stages along the banks of rivers, on either side.
    fn on_rivers(&self, waters: &Waters) -> Vec<Stage> {
        let wide = |p: DVec2| waters.haven(p, 25.0, RIVER_HALF_M as f32).is_some_and(|w| !w.open && waters.size_of(w.body) >= LEAST_WATER);
        let steps = self.streams.windows(2).filter(|w| w[0].1 >= RIVER_HALF_M && w[0].0.distance(w[1].0) < 6.0).step_by(4);
        let steps = steps.filter(|w| wide(w[0].0));
        steps.flat_map(|w| {
            let (p, hw) = w[0];
            let across = (w[1].0 - p).normalize_or(DVec2::X).perp();
            [across, -across].map(|out| Stage { at: p + out * (hw + 0.2), yaw: angle(out.perp()), ashore: out })
        }).collect()
    }

    /// Adds those places, to be built on in the game.
    pub(in crate::cdlod) fn lay_docks(&mut self, world: &World, cell_m: f64, waters: &Waters) -> Vec<super::Site> {
        let mut sites = Vec::new();
        for (k, dock) in (1u32..).zip(self.dock_sites(world, cell_m, waters)) {
            let mut points: Vec<DVec2> = Vec::new();
            for w in dock.path.points.windows(2) {
                let n = (w[0].distance(w[1]) / STREET_STEP_M).ceil().max(1.0) as u32;
                points.extend((0..=n).map(|i| w[0].lerp(w[1], f64::from(i) / f64::from(n))));
            }
            points.dedup_by(|a, b| a.distance(*b) < 0.5);
            let last = points.len() - 1;
            self.streets.push(Street { over: vec![false; points.len()], points, least: 0, way_out: false, in_field: true, leaves: Some(dock.path.leaves), banks: Vec::new(), reach: 0, drawn: 0.0 });
            let cluster = self.parcels.last().map_or(0, |p| p.cluster) + 1;
            let green = &self.parcels[0];
            let mut p = Parcel::new(dock.stage.rect(2.3), Purpose::Residential, 1.0, cluster, green.seed ^ k.wrapping_mul(0x5851_F42D));
            p.village = green.village;
            p.street = Some((self.streets.len() - 1, last));
            p.dock = Some((dock.stage.at, dock.stage.yaw));
            p.build();
            sites.push(super::Site { parcel: self.parcels.len(), kind: SiteKind::Shore, within: None, middle: dock.stage.at, outline: dock.outline(), spare_m2: 0.0 });
            self.parcels.push(p);
        }
        sites
    }
}
