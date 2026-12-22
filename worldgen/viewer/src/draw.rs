//! The hand that draws a canal: pins put down one after another, the last one following the
//! pointer until it is put down too. What runs between the pins, and what the land asks for on
//! the way, is found by `cdlod::canal` and dug at once, so what is seen is the thing itself.

use glam::DVec2;

use crate::cdlod::canal::Class;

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
}
