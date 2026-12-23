//! The hand that draws a canal, in two steps. First the whole route is laid: pins put down one
//! after another, the last one following the pointer. The line shows at once where the canal
//! would run and what it would do to the land; nothing is touched yet. Then, on the player's
//! word, all of it is dug from one end to the other.

use glam::DVec2;

use crate::cdlod::CdlodRenderer;
use crate::cdlod::canal::{Class, Draft, Meets, Sketch, Stop, Trouble};
use crate::world::World;

/// The pointer has to come this much further before the way is found again (m).
const MOVED_M: f64 = 6.0;

pub struct Hand {
    pub class: Class,
    pins: Vec<DVec2>,
    /// The pin being moved.
    held: Option<usize>,
    pointer: Option<DVec2>,
    /// What was last given out by `draft`.
    given: Vec<DVec2>,
}

impl Hand {
    pub fn new(class: Class) -> Self {
        Self { class, pins: Vec::new(), held: None, pointer: None, given: Vec::new() }
    }

    pub fn pins(&self) -> &[DVec2] {
        &self.pins
    }

    /// The pin within `reach_m` of a place.
    pub fn pin_at(&self, p: DVec2, reach_m: f64) -> Option<usize> {
        let near = (0..self.pins.len()).min_by(|a, b| self.pins[*a].distance(p).total_cmp(&self.pins[*b].distance(p)))?;
        (self.pins[near].distance(p) < reach_m).then_some(near)
    }

    /// The pointer is over `p`, or off the picture.
    pub fn point(&mut self, p: Option<DVec2>) {
        self.pointer = p;
        if let (Some(k), Some(p)) = (self.held, p) {
            self.pins[k] = p;
        }
    }

    pub fn put(&mut self, p: DVec2) {
        self.pins.push(p);
    }

    pub fn hold(&mut self, pin: Option<usize>) {
        self.held = pin;
    }

    pub fn is_holding(&self) -> bool {
        self.held.is_some()
    }

    /// Takes the last pin up again. False if there was none.
    pub fn take_back(&mut self) -> bool {
        self.held = None;
        self.pins.pop().is_some()
    }

    /// The pins the way goes by now: those put down, and the pointer unless a pin is being
    /// moved or `closed`. None while they are as good as unchanged.
    pub fn draft(&mut self, closed: bool) -> Option<Vec<DVec2>> {
        let mut now = self.pins.clone();
        if !closed && self.held.is_none() && !now.is_empty() {
            now.extend(self.pointer);
        }
        let same = now.len() == self.given.len() && now.iter().zip(&self.given).all(|(a, b)| a.distance(*b) < MOVED_M);
        if same {
            return None;
        }
        self.given.clone_from(&now);
        Some(now)
    }
}

/// How fast the digging goes along (m/s), and how long it takes at least and at most (s).
const DIG_MPS: f64 = 220.0;
const DIG_S: [f64; 2] = [1.5, 8.0];

/// A canal in the making.
pub struct Build {
    pub hand: Hand,
    /// The route by the pins as they are now, with the pointer's; none while there is only one.
    laid: Option<Result<Draft, Stop>>,
    /// The land there is still being read.
    waits: bool,
    /// The player has given the word.
    word: bool,
    digging: Option<(Draft, f64)>,
    done: Option<Sketch>,
}

/// Where the renderer digs.
pub struct Ground<'a> {
    pub cdlod: &'a mut CdlodRenderer,
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub world: &'a World,
}

/// A piece of the line to show, and what the canal does there.
pub struct Mark {
    pub line: [DVec2; 2],
    pub meets: Option<Meets>,
}

impl Mark {
    /// Pale where the land lies right, warm where it is dug down, blue where it is banked up. Locks stand
    /// out from all of it.
    pub fn colour(meets: Option<Meets>) -> [u8; 3] {
        match meets {
            None => [226, 52, 44],
            Some(Meets::Level) => [246, 238, 214],
            Some(Meets::Cut) => [242, 146, 52],
            Some(Meets::Bank) => [96, 206, 255],
            Some(Meets::Arches) => [206, 140, 255],
            Some(Meets::Lock) => [255, 70, 150],
            Some(Meets::Open) => [150, 200, 230],
        }
    }
}

/// One column of the side view: heights from 0 (bottom) to 1.
pub struct Column {
    pub land: f32,
    pub water: f32,
    pub meets: Meets,
}

impl Build {
    pub fn new(class: Class) -> Self {
        Self { hand: Hand::new(class), laid: None, waits: false, word: false, digging: None, done: None }
    }

    /// Whether the whole route is laid and can be dug.
    pub fn is_ready(&self) -> bool {
        self.digging.is_none() && self.hand.pins().len() > 1 && !self.waits && matches!(self.laid, Some(Ok(_)))
    }

    pub fn is_digging(&self) -> bool {
        self.digging.is_some()
    }

    pub fn draft(&self) -> Option<&Draft> {
        self.digging.as_ref().map(|d| &d.0).or(self.laid.as_ref()?.as_ref().ok())
    }

    /// What is in the way, and where. A line only just begun is not in trouble yet.
    pub fn stop(&self) -> Option<Stop> {
        self.laid.as_ref()?.as_ref().err().copied().filter(|s| s.why != Trouble::Short || self.hand.pins().len() > 1)
    }

    /// The word to dig the route as it is laid: by the pins, not on to the pointer.
    pub fn dig(&mut self) {
        self.word = self.digging.is_none() && self.hand.pins().len() > 1;
    }

    /// Lets `dt` seconds go by. `others`: the canals drawn before.
    pub fn step(&mut self, on: &mut Ground, others: &[Sketch], dt: f64) {
        if let Some((draft, t)) = &mut self.digging {
            *t += dt;
            let long = draft.sketch.long_m();
            let x = *t / (long / DIG_MPS).clamp(DIG_S[0], DIG_S[1]);
            on.cdlod.dig_to(on.device, on.queue, if x < 1.0 { long * x } else { f64::MAX });
            if x >= 1.0 {
                self.done = self.digging.take().map(|d| d.0.sketch);
            }
            return;
        }
        if let Some(pins) = self.hand.draft(self.word) {
            self.waits = true;
            if pins.len() < 2 {
                (self.laid, self.waits) = (None, false);
            }
        }
        if self.waits
            && let Some(laid) = on.cdlod.lay_canal(on.device, on.queue, on.world, &self.hand.given, self.hand.class)
        {
            (self.laid, self.waits) = (Some(laid), false);
        }
        if !self.word || self.waits {
            return;
        }
        self.word = false;
        let Some(Ok(draft)) = &self.laid else { return };
        let draft = draft.clone();
        let all = others.iter().chain([&draft.sketch]).cloned().collect();
        on.cdlod.set_drawn_canals(on.device, on.queue, on.world, all);
        if let Some(why) = on.cdlod.canal_trouble() {
            on.cdlod.set_drawn_canals(on.device, on.queue, on.world, others.to_vec());
            self.laid = Some(Err(Stop { why, at: self.hand.given[self.hand.given.len() - 1] }));
            return;
        }
        on.cdlod.dig_to(on.device, on.queue, 0.0);
        self.digging = Some((draft, 0.0));
    }

    /// The canal, once it is dug to its end.
    pub fn done(&mut self) -> Option<Sketch> {
        let done = self.done.take()?;
        *self = Self::new(self.hand.class);
        Some(done)
    }

    /// The line to show while the route is being laid.
    pub fn marks(&self) -> Vec<Mark> {
        match &self.laid {
            _ if self.digging.is_some() => Vec::new(),
            Some(Ok(d)) => d.crosses.windows(2).map(|w| Mark { line: [w[0].at, w[1].at], meets: Some(w[1].meets) }).collect(),
            // As it was drawn, in red where something is in the way.
            Some(Err(_)) => {
                let meets = self.stop().is_none().then_some(Meets::Level);
                self.hand.given.windows(2).map(|w| Mark { line: [w[0], w[1]], meets }).collect()
            }
            None => Vec::new(),
        }
    }

    /// The canal from the side, `n` columns wide: how the land and the water lie along it.
    pub fn side(&self, n: usize) -> Vec<Column> {
        let Some(d) = self.draft().filter(|_| n > 1) else { return Vec::new() };
        let all = d.crosses.iter().flat_map(|c| [c.land, c.water]);
        let (lo, hi) = all.fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(y), b.max(y)));
        // Small canals on flat land do not look like mountain railways.
        let tall = (hi - lo).max(16.0);
        let up = |y: f64| (0.12 + 0.76 * (y - lo) / tall) as f32;
        (0..n)
            .map(|i| {
                let q = i as f64 / (n - 1) as f64 * (d.crosses.len() - 1) as f64;
                let (a, b) = (&d.crosses[q as usize], &d.crosses[(q as usize + 1).min(d.crosses.len() - 1)]);
                let c = if q.fract() < 0.5 { a } else { b };
                Column { land: up(a.land + (b.land - a.land) * q.fract()), water: up(c.water), meets: c.meets }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_follows_the_pointer_until_it_is_put_down() {
        let mut hand = Hand::new(Class::Narrow);
        let (a, b, c) = (DVec2::ZERO, DVec2::new(500.0, 0.0), DVec2::new(500.0, 300.0));
        hand.point(Some(a));
        assert_eq!(hand.draft(false), None, "nothing is begun");
        hand.put(a);
        hand.point(Some(b));
        assert_eq!(hand.draft(false), Some(vec![a, b]));
        hand.point(Some(b + 1.0));
        assert_eq!(hand.draft(false), None, "hardly moved");
        hand.put(b);
        hand.point(Some(c));
        assert_eq!(hand.draft(false), Some(vec![a, b, c]));
        assert_eq!(hand.draft(true), Some(vec![a, b]));
        // A pin that is held goes with the pointer, and nothing new trails after it.
        hand.hold(hand.pin_at(b, 20.0));
        hand.point(Some(c));
        assert_eq!(hand.draft(false), Some(vec![a, c]));
        assert!(hand.take_back() && hand.take_back() && !hand.take_back());
    }

    #[test]
    fn nothing_can_be_dug_before_the_route_is_laid() {
        let mut b = Build::new(Class::Narrow);
        assert!(!b.is_ready());
        b.hand.put(DVec2::ZERO);
        b.dig();
        assert!(!b.is_ready() && !b.is_digging());
    }
}
