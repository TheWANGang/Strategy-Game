//! The hand that draws a canal: pins put down one after another, the last one following the
//! pointer until it is put down too. Up to the pointer the way is only staked out, and glides
//! after it. A pin put down has the stretch behind it dug, from where the digging stood; what
//! is dug already stays as it is, line and locks. The last bit before the pin waits, staked
//! out, until it is known which way it goes on.

use glam::DVec2;

use crate::cdlod::CdlodRenderer;
use crate::cdlod::canal::{Class, Sketch, Trouble};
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

/// Points the staked line is kept in.
const STAKES: usize = 96;

/// A canal in the making: the hand, the line staked out before it and the digging behind it.
pub struct Build {
    pub hand: Hand,
    /// The staked line as shown, and as it is meant to become.
    stakes: Vec<DVec2>,
    aim: Vec<DVec2>,
    /// The canal by the first two pins, the first three and so on: None where it could not be dug.
    laid: Vec<Option<Sketch>>,
    pins: Vec<DVec2>,
    /// How far it is dug (m along).
    dug: f64,
    /// From where to where the digging goes (m along), and for how long it has (s).
    digging: Option<(f64, f64, f64)>,
    closing: bool,
    pub trouble: Option<Trouble>,
}

/// Where the renderer digs.
pub struct Ground<'a> {
    pub cdlod: &'a mut CdlodRenderer,
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub world: &'a World,
}

impl Build {
    pub fn new(class: Class) -> Self {
        Self {
            hand: Hand::new(class),
            stakes: Vec::new(),
            aim: Vec::new(),
            laid: Vec::new(),
            pins: Vec::new(),
            dug: 0.0,
            digging: None,
            closing: false,
            trouble: None,
        }
    }

    /// Lets `dt` seconds go by. `others`: the canals drawn before.
    pub fn step(&mut self, on: &mut Ground, others: &[Sketch], dt: f64) {
        if !self.hand.is_holding() && self.hand.pins() != self.pins {
            self.dig(on, others);
        }
        if let Some(pins) = self.hand.draft(false) {
            let ahead = pins.len() > self.hand.pins().len();
            if ahead || self.hand.is_holding() {
                self.aim.clear();
            }
            if pins.len() > 1 && (ahead || self.hand.is_holding()) {
                let found = on.cdlod.find_canal(
                    on.world,
                    &pins,
                    self.hand.class,
                    self.laid.last().and_then(Option::as_ref).filter(|_| ahead),
                );
                self.trouble = found.as_ref().err().copied();
                // Only what is not dug yet; a straight line where there is no way.
                self.aim = match (found, ahead) {
                    (Ok(s), false) => s.points(),
                    (Ok(s), true) => {
                        let line = s.points();
                        let from = (self.dug / 8.0) as usize;
                        line[from.min(line.len() - 2)..].to_vec()
                    }
                    (Err(_), _) => {
                        let front = self
                            .laid
                            .last()
                            .and_then(Option::as_ref)
                            .map(|s| s.points()[(self.dug / 8.0) as usize]);
                        front
                            .into_iter()
                            .chain(pins[pins.len() - 2..].iter().copied())
                            .collect()
                    }
                };
            }
        }
        self.glide(dt);
        if let Some((from, to, t)) = &mut self.digging {
            *t += dt;
            let x = (*t / ((*to - *from) / 260.0).clamp(0.8, 4.0)).min(1.0);
            self.dug = *from + (*to - *from) * x * x * (3.0 - 2.0 * x);
            on.cdlod.dig_to(on.device, on.queue, self.dug);
            if x >= 1.0 {
                self.digging = None;
            }
        }
    }

    /// Digs by the pins as they now are, going on from as many as were there before.
    fn dig(&mut self, on: &mut Ground, others: &[Sketch]) {
        let now = self.hand.pins().to_vec();
        let same = now
            .iter()
            .zip(&self.pins)
            .take_while(|(a, b)| a == b)
            .count();
        self.laid.truncate(same.saturating_sub(1));
        self.pins = now;
        // Where the digging stood, if that is still part of it.
        let stood = self
            .laid
            .iter()
            .rev()
            .flatten()
            .next()
            .map_or(0.0, Sketch::settled)
            .min(self.dug);
        self.trouble = None;
        let show = |on: &mut Ground, s: Option<&Sketch>| {
            on.cdlod.set_drawn_canals(
                on.device,
                on.queue,
                on.world,
                others.iter().chain(s).cloned().collect(),
            );
        };
        while self.laid.len() + 1 < self.pins.len() {
            let pins = &self.pins[..self.laid.len() + 2];
            let before = self.laid.last().and_then(Option::as_ref);
            let found = on.cdlod.find_canal(on.world, pins, self.hand.class, before);
            self.trouble = found.as_ref().err().copied();
            let mut dug = None;
            if let Ok(s) = found {
                show(on, Some(&s));
                self.trouble = on.cdlod.canal_trouble();
                dug = if self.trouble.is_none() {
                    on.cdlod.settled_canal()
                } else {
                    None
                };
            }
            self.laid.push(dug);
        }
        // What cannot be led on stays as it was.
        let last = self.laid.iter().rev().flatten().next();
        show(on, last);
        self.digging = None;
        self.dug = stood;
        if let Some(s) = last {
            on.cdlod.dig_to(on.device, on.queue, stood);
            if s.settled() > stood + 1.0 {
                self.digging = Some((stood, s.settled(), 0.0));
            }
        }
        // The rest of the way to the last pin stays staked out.
        self.aim = last
            .map(|s| s.points()[(s.settled() / 8.0) as usize..].to_vec())
            .unwrap_or_default();
    }

    /// The staked line goes a part of the way to where it should be; its end is always at the
    /// pointer.
    fn glide(&mut self, dt: f64) {
        if self.aim.len() < 2 {
            self.stakes.clear();
            return;
        }
        let aim = evenly(&self.aim, STAKES);
        if self.stakes.is_empty() {
            self.stakes = vec![aim[0]; STAKES];
        }
        let k = 1.0 - (-dt * 8.0).exp();
        self.stakes
            .iter_mut()
            .zip(&aim)
            .for_each(|(s, a)| *s = s.lerp(*a, k));
        if let (Some(p), false) = (
            self.hand.pointer,
            self.hand.is_holding() || self.hand.given.len() <= self.hand.pins.len(),
        ) {
            let off = p - self.stakes[STAKES - 1];
            for (i, s) in self.stakes.iter_mut().enumerate() {
                let t = i as f64 / (STAKES - 1) as f64;
                *s += off * t * t * t;
            }
        }
    }

    /// The staked line as dashes `dash_m` long.
    pub fn dashes(&self, dash_m: f64) -> Vec<[DVec2; 2]> {
        let long: f64 = self.stakes.windows(2).map(|w| w[0].distance(w[1])).sum();
        let n = (long / dash_m).floor() as usize;
        if n < 2 {
            return Vec::new();
        }
        let p = evenly(&self.stakes, n + 1);
        p.windows(2).step_by(2).map(|w| [w[0], w[1]]).collect()
    }

    /// No more pins: the rest is dug too, and then `done` gives it away.
    pub fn close(&mut self) {
        self.closing = true;
        self.stakes.clear();
        self.aim.clear();
        self.hand.point(None);
        if let (None, Some(s)) = (self.digging, self.laid.iter().rev().flatten().next()) {
            let to = (s.points().len() - 1) as f64 * 8.0;
            self.digging = (to > self.dug + 1.0).then_some((self.dug, to, 0.0));
        }
    }

    /// The canal, once it is closed and dug to its end.
    pub fn done(&mut self, on: &mut Ground) -> Option<Sketch> {
        if !self.closing {
            return None;
        }
        let Some(done) = self.laid.iter().rev().flatten().next().cloned() else {
            self.closing = false;
            return None;
        };
        if self.digging.is_some() {
            return None;
        }
        if self.dug + 9.0 < (done.points().len() - 1) as f64 * 8.0 {
            self.close();
            return None;
        }
        on.cdlod.dig_to(on.device, on.queue, f64::MAX);
        *self = Self::new(self.hand.class);
        Some(done)
    }
}

/// `n` points at even distances along a line.
fn evenly(line: &[DVec2], n: usize) -> Vec<DVec2> {
    let mut far = vec![0.0];
    line.windows(2)
        .for_each(|w| far.push(far[far.len() - 1] + w[0].distance(w[1])));
    let long = far[far.len() - 1].max(1e-6);
    let mut k = 0;
    (0..n)
        .map(|i| {
            let s = long * i as f64 / (n - 1) as f64;
            while k + 2 < far.len() && far[k + 1] < s {
                k += 1;
            }
            line[k].lerp(
                line[k + 1],
                ((s - far[k]) / (far[k + 1] - far[k]).max(1e-6)).clamp(0.0, 1.0),
            )
        })
        .collect()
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
    fn the_staked_line_glides_and_ends_at_the_pointer() {
        let mut b = Build::new(Class::Narrow);
        let to = DVec2::new(600.0, 0.0);
        b.aim = vec![DVec2::ZERO, DVec2::new(300.0, 80.0), to];
        b.hand.put(DVec2::ZERO);
        b.hand.point(Some(to));
        b.hand.draft(false);
        b.glide(0.03);
        let first = b.stakes.clone();
        b.glide(0.03);
        assert_eq!(b.stakes[STAKES - 1], to);
        assert!(
            first
                .iter()
                .zip(&b.stakes)
                .all(|(p, q)| p.distance(*q) < 90.0),
            "no jumps"
        );
        (0..200).for_each(|_| b.glide(0.03));
        assert!(b.stakes[STAKES / 2].distance(DVec2::new(300.0, 80.0)) < 12.0);
        assert!(b.dashes(20.0).len() > 10);
    }
}
