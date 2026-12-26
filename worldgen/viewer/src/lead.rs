//! How the player leads a party on foot: what a click or a drag on the map would do to its journey,
//! shown before anybody goes, and the way it is on. A band (band.rs) and scouts (town/scouts.rs)
//! are led alike. Whoever owns the party gives it the orders that come out of this.

use std::cell::RefCell;

use eframe::egui;
use glam::DVec2;
use sim::town::band::{Band, PARTS};

use crate::journey::{Change, Foreseen, Journey, foresee, point};
use crate::style::{Face, Pen, Tone};
use crate::town::label;
use crate::walk::{Barrier, How, Land};

/// A click this near (points on screen) to the party is on it.
const NEAR: f32 = 28.0;
/// This near (points on screen) to the way, the player can take hold of it.
const GRIP: f32 = 8.0;
const LINE: egui::Color32 = egui::Color32::from_rgb(250, 235, 180);
const OTHER: egui::Color32 = egui::Color32::from_rgb(190, 235, 190);
const FORD: egui::Color32 = egui::Color32::from_rgb(120, 200, 255);
/// The way to where the player points is found again once that, or the party, has moved so far (m).
const MOVED_M: f64 = 15.0;

/// What on the screen is under the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Over {
    #[default]
    Ground,
    Party,
    /// A place that they go by, or the last, where they are going.
    Stop(usize),
    /// The way to one of those.
    Line(usize),
    /// The other way that there is.
    Other,
}

/// A change to the journey that the player has not made yet, and what comes of it.
pub struct Look {
    /// Where the party was.
    from: DVec2,
    /// The day it was then: which turn they are somewhere in goes by that.
    day: u64,
    at: DVec2,
    change: Change,
    pub found: Result<Found, Barrier>,
}

pub struct Found {
    pub journey: Journey,
    /// How many legs of the party's way stay as they were.
    pub kept: usize,
    pub foreseen: Foreseen,
}

/// The party, as things stand.
#[derive(Clone, Copy)]
pub struct Led<'a> {
    pub party: &'a Band,
    /// Where they are drawn, on their way from one part of a day to the next.
    pub at: DVec2,
    pub land: &'a Land,
    /// How many days a turn has, if there are turns.
    pub turn_days: Option<u32>,
    /// Days go by.
    pub runs: bool,
    /// The player can send them somewhere now.
    pub free: bool,
}

/// What the other click means.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Away {
    Change(Change),
    Halt,
    PutAway,
}

#[derive(Default)]
pub struct Lead {
    /// Where they are going: as many legs as the party has yet to go.
    pub journey: Journey,
    pub foreseen: Foreseen,
    /// The way they would take if the player looked for the other thing in it, if that spares
    /// them a river or saves them the time of keeping out of one.
    other: Option<Found>,
    /// How far they get in the next turn, as lines.
    pub reach: Vec<[DVec2; 2]>,
    /// The two above are of how things stand.
    fresh: bool,
    /// How they go when they are sent somewhere.
    pub how: How,
    pub look: Option<Look>,
    pub over: Over,
    /// The player has hold of what is under the pointer.
    held: bool,
    pub selected: bool,
}

impl Lead {
    /// For a party that the player has picked already.
    pub fn picked() -> Self {
        Self { selected: true, ..Self::default() }
    }

    /// Things have changed: what there is to know is worked out again.
    pub fn stir(&mut self) {
        self.fresh = false;
    }

    /// Works out what the player may want to know while no days go by, if that is not done yet.
    pub fn think(&mut self, l: Led) {
        if self.fresh || self.held {
            return;
        }
        self.fresh = true;
        self.foreseen = foresee(l.party, &self.journey, l.turn_days);
        self.reach = match l.turn_days {
            Some(n) => l.land.edge(point(l.party.at()), f64::from(l.party.reach() * PARTS * n)),
            None => Vec::new(),
        };
        let other = self.try_out(l, Change::How(self.journey.how().other())).ok();
        self.other = other.filter(|o| o.journey.fords().count() != self.journey.fords().count());
    }

    /// A day has gone by: what is ahead may be otherwise than it was.
    pub fn look_ahead(&mut self, l: Led) {
        self.journey.walked(l.party.way().count());
        self.foreseen = foresee(l.party, &self.journey, l.turn_days);
    }

    /// The party has gone on along its way.
    pub fn walked(&mut self, l: Led) {
        self.fresh = false;
        self.journey.walked(l.party.way().count());
        let now = l.party.parts();
        self.foreseen.turns.retain(|t| t.part > now);
        if now % u64::from(PARTS) == 0 {
            self.foreseen = foresee(l.party, &self.journey, l.turn_days);
        }
    }

    /// What would come of a change to the journey.
    pub fn try_out(&self, l: Led, change: Change) -> Result<Found, Barrier> {
        // Sent elsewhere, they go as they always do.
        let journey = if matches!(change, Change::Go(_)) || self.journey.is_empty() { &Journey::new(self.how) } else { &self.journey };
        let (journey, kept) = journey.with(l.land, point(l.party.at()), change)?;
        let mut party = l.party.clone();
        journey.send(&mut party, kept);
        let foreseen = foresee(&party, &journey, l.turn_days);
        Ok(Found { journey, kept, foreseen })
    }

    /// The party has been sent on this journey.
    pub fn take(&mut self, found: Found) {
        (self.journey, self.foreseen) = (found.journey, found.foreseen);
        (self.look, self.other, self.fresh) = (None, None, false);
    }

    /// More of the land is known, and the party has been sent on by the same places again.
    pub fn found_again(&mut self, journey: Journey) {
        (self.journey, self.other, self.look, self.fresh) = (journey, None, None, false);
    }

    /// The party has stopped.
    pub fn halted(&mut self) {
        (self.journey, self.foreseen) = (Journey::new(self.how), Foreseen::default());
        (self.look, self.other, self.fresh) = (None, None, false);
    }

    /// They go round rivers from now on, or no longer: what that does to where they are going.
    pub fn go_by(&mut self, how: How) -> Option<Change> {
        self.how = how;
        (!self.journey.is_empty() && self.journey.how() != how).then_some(Change::How(how))
    }

    /// The pointer is at a place on the screen, and on the ground there: shows what a click or
    /// letting go would do, before anybody goes. `pressed` while the player holds it down.
    pub fn point_at(&mut self, l: Led, pointer: Option<(egui::Pos2, DVec2)>, then: bool, pressed: bool, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        let Some((pos, at)) = pointer.filter(|_| l.free) else {
            if !self.held {
                (self.look, self.over) = (None, Over::Ground);
            }
            return;
        };
        if !self.held && !pressed {
            self.over = self.under(l, pos, to_screen);
        }
        let change = match self.over {
            _ if !self.selected => None,
            Over::Stop(k) if self.held => Some(Change::Move(k, at)),
            Over::Line(k) if self.held => Some(Change::By(k, at)),
            Over::Ground if then && !self.journey.is_empty() => Some(Change::Then(at)),
            Over::Ground if !pressed => Some(Change::Go(at)),
            _ => None,
        };
        let Some(change) = change else {
            self.look = None;
            return;
        };
        let from = point(l.party.at());
        let day = l.party.day();
        let near = |l: &Look| l.change.at(at) == change && l.at.distance(at) < MOVED_M && l.from.distance(from) < MOVED_M && l.day == day;
        // (Letting go puts it just where the pointer is.)
        if (self.held && !pressed) || !self.look.as_ref().is_some_and(near) {
            self.look = Some(Look { from, day, at, change, found: self.try_out(l, change) });
        }
    }

    /// The pointer is somewhere else now, or for something else.
    pub fn look_away(&mut self) {
        (self.look, self.over, self.held) = (None, Over::Ground, false);
    }

    /// Whether a drag that starts now is the player's hold on the way, not on the map.
    pub fn can_hold(&self) -> bool {
        self.selected && matches!(self.over, Over::Stop(_) | Over::Line(_))
    }

    pub fn hold(&mut self) {
        self.held = self.can_hold();
    }

    pub fn holds(&self) -> bool {
        self.held
    }

    /// The player lets go of the way where they pointed last.
    pub fn let_go(&mut self) -> Option<Change> {
        if !std::mem::take(&mut self.held) {
            return None;
        }
        self.over = Over::Ground;
        // The party may have come further since; a stretch they have finished has no more places.
        let change = self.look.take()?.change;
        let n = self.journey.stops().len();
        matches!(change, Change::By(k, _) | Change::Move(k, _) if k < n).then_some(change)
    }

    /// A click where the pointer is, on the ground at `at`: where to send them, if anywhere.
    pub fn click(&mut self, at: DVec2, then: bool) -> Option<Change> {
        match self.over {
            Over::Party => {
                self.selected = !self.selected;
                None
            }
            _ if !self.selected => None,
            Over::Other => self.other.take().map(|o| Change::How(o.journey.how())),
            Over::Ground if then && !self.journey.is_empty() => Some(Change::Then(at)),
            Over::Ground => Some(Change::Go(at)),
            Over::Stop(_) | Over::Line(_) => None,
        }
    }

    /// The other click: leaves out a place on the way, or puts the party away.
    pub fn click_away(&mut self) -> Away {
        match self.over {
            Over::Stop(k) if self.can_hold() && k < self.journey.stops().len() => {
                self.over = Over::Ground;
                if self.journey.stops().len() == 1 { Away::Halt } else { Away::Change(Change::Drop(k)) }
            }
            _ => Away::PutAway,
        }
    }

    fn under(&self, l: Led, pos: egui::Pos2, to_screen: impl Fn(DVec2) -> egui::Pos2) -> Over {
        if is_on(l.at, pos, &to_screen) {
            return Over::Party;
        }
        if !self.selected {
            return Over::Ground;
        }
        let on = |line: &[DVec2]| line.windows(2).any(|ab| off(pos, to_screen(ab[0]), to_screen(ab[1])) < GRIP);
        if let Some(k) = self.journey.stops().position(|s| to_screen(s).distance(pos) < GRIP + 4.0) {
            return Over::Stop(k);
        }
        if let Some(k) = self.journey.lines(l.at).iter().position(|l| on(l)) {
            return Over::Line(k);
        }
        if self.offered(l).is_some_and(|o| o.journey.lines(l.at).iter().any(|l| on(l))) {
            return Over::Other;
        }
        Over::Ground
    }

    /// The other way, while the player can think about it.
    pub fn offered(&self, l: Led) -> Option<&Found> {
        self.other.as_ref().filter(|_| self.selected && !l.runs && self.fresh && l.free)
    }

    /// The party with its number of people, where it is going, and what the player points at.
    pub fn overlay(&self, l: Led, name: &str, painter: &egui::Painter, pen: Pen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        let (at, ring, up) = mark(l.at, &to_screen);
        let slips = Slips::default();
        let tone = if l.party.is_hungry() { Tone::Poor } else { Tone::Plain };
        slips.put(painter, pen, at - egui::vec2(0.0, up), format!("{name} · {}", l.party.people()), tone);
        let on_screen = |line: Vec<DVec2>| line.into_iter().map(&to_screen).collect::<Vec<_>>();
        let mark_fords = |j: &Journey| {
            for f in j.fords() {
                painter.circle(to_screen(point(f)), 4.0, FORD, egui::Stroke::new(1.5, egui::Color32::from_black_alpha(160)));
            }
        };
        if self.selected && !l.runs && l.free && self.fresh {
            for ab in &self.reach {
                painter.line_segment(ab.map(&to_screen), egui::Stroke::new(5.0, egui::Color32::from_black_alpha(100)));
                painter.line_segment(ab.map(&to_screen), egui::Stroke::new(2.5, egui::Color32::from_white_alpha(220)));
            }
        }
        if let Some(o) = self.offered(l) {
            let lines = o.journey.lines(l.at);
            let hot = self.over == Over::Other;
            for line in &lines {
                let line = on_screen(line.clone());
                painter.line(line.clone(), egui::Stroke::new(5.0, egui::Color32::from_black_alpha(80)));
                painter.line(line, egui::Stroke::new(if hot { 4.5 } else { 3.0 }, OTHER));
            }
            // Where it is furthest from the other, so that the two are not taken for each other.
            let theirs: Vec<DVec2> = self.journey.lines(l.at).concat();
            let away = |p: DVec2| theirs.windows(2).map(|ab| off_m(p, ab[0], ab[1])).fold(f64::INFINITY, f64::min);
            let halfway = lines.iter().flat_map(|l| l.windows(2)).map(|ab| (ab[0] + ab[1]) * 0.5);
            if let Some(p) = halfway.max_by(|a, b| away(*a).total_cmp(&away(*b))) {
                let text = format!("Or: {}", what_it_takes(l.turn_days, &o.journey, &o.foreseen));
                slips.put(painter, pen, to_screen(p) - egui::vec2(0.0, 18.0), text, if hot { Tone::Good } else { Tone::Plain });
            }
        }
        // While it is being pulled about, only what would come of that.
        let pulled = self.look.as_ref().filter(|_| self.held).and_then(|l| l.found.as_ref().ok());
        let now = pulled.map_or((&self.journey, &self.foreseen), |f| (&f.journey, &f.foreseen));
        let end = now.0.end().map(&to_screen);
        if let Some(end) = end.filter(|_| l.free) {
            for line in now.0.lines(l.at) {
                route_line(painter, &on_screen(line), 10.0);
            }
            mark_fords(now.0);
            for (k, s) in now.0.stops().enumerate() {
                let hot = self.selected && self.over == Over::Stop(k);
                let last = k + 1 == now.0.stops().len();
                painter.circle(to_screen(s), if last { 6.0 } else { 4.5 } + if hot { 2.0 } else { 0.0 }, LINE.gamma_multiply(if last { 0.5 } else { 1.0 }), egui::Stroke::new(2.0, if last { LINE } else { egui::Color32::BLACK }));
            }
            mark_turns(painter, pen, &slips, now.1, &to_screen);
            let tone = if now.1.hungry { Tone::Poor } else { Tone::Trade };
            slips.put(painter, pen, end - egui::vec2(0.0, 24.0), what_it_takes(l.turn_days, now.0, now.1), tone);
        }
        if let Some(look) = &self.look {
            let at = to_screen(look.at);
            match &look.found {
                Err(b) => slips.put(painter, pen, at - egui::vec2(0.0, 24.0), in_the_way(*b).to_string(), Tone::Poor),
                // Not over the place they are going to already.
                Ok(f) if !self.held && end.is_none_or(|e| e.distance(at) > NEAR) => {
                    for line in f.journey.lines(l.at) {
                        route_line(painter, &on_screen(line), 4.0);
                    }
                    mark_fords(&f.journey);
                    mark_turns(painter, pen, &slips, &f.foreseen, &to_screen);
                    let tone = if f.foreseen.hungry { Tone::Poor } else { Tone::Plain };
                    slips.put(painter, pen, at - egui::vec2(0.0, 24.0), what_it_takes(l.turn_days, &f.journey, &f.foreseen), tone);
                }
                Ok(_) => {}
            }
        }
        if self.selected {
            painter.add(egui::Shape::ellipse_stroke(at, ring, egui::Stroke::new(2.5, LINE)));
        }
    }

    /// Shows by the pointer what it can do.
    pub fn show_pointer(&self, ctx: &egui::Context) {
        match self.over {
            _ if self.held => ctx.set_cursor_icon(egui::CursorIcon::Grabbing),
            _ if ctx.is_pointer_over_egui() => {}
            Over::Stop(_) | Over::Line(_) if self.can_hold() => ctx.set_cursor_icon(egui::CursorIcon::Grab),
            Over::Other | Over::Party => ctx.set_cursor_icon(egui::CursorIcon::PointingHand),
            _ => {}
        }
    }
}

/// Whether a place on screen is on the party that is at `party`, or on the slip with its number.
pub fn is_on(party: DVec2, at: egui::Pos2, to_screen: impl Fn(DVec2) -> egui::Pos2) -> bool {
    let (on, ring, up) = mark(party, to_screen);
    at.distance(on) < ring.x.max(NEAR) || at.distance(on - egui::vec2(0.0, up)) < NEAR
}

/// Where a party is on screen, the size of the ring round it, and how far above it the slip
/// with its number is: clear of the people from close by.
fn mark(party: DVec2, to_screen: impl Fn(DVec2) -> egui::Pos2) -> (egui::Pos2, egui::Vec2, f32) {
    let at = to_screen(party);
    let px_m = at.distance(to_screen(party + DVec2::X)).max(at.distance(to_screen(party + DVec2::Y)));
    let ring = egui::vec2(24.0, 14.0).max(egui::vec2(1.0, 0.6) * px_m * 5.0);
    (at, ring, 34.0_f32.max(ring.y + 3.0 * px_m))
}

/// Where they are when each turn ends, by number: from now on it is the first.
fn mark_turns(painter: &egui::Painter, pen: Pen, slips: &Slips, f: &Foreseen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
    for (k, t) in f.turns.iter().enumerate() {
        let at = to_screen(t.at);
        painter.circle(at, 9.0, if t.wading { FORD } else { LINE }, egui::Stroke::new(1.5, egui::Color32::BLACK));
        pen.text(painter, at, egui::Align2::CENTER_CENTER, k + 1, Face::Bold, 13.0, egui::Color32::BLACK);
        if t.wading {
            slips.put(painter, pen, at - egui::vec2(0.0, 24.0), "The turn ends in the river".into(), Tone::Poor);
        }
    }
}

/// How long a journey takes, and what is on the way.
pub fn what_it_takes(turn_days: Option<u32>, j: &Journey, f: &Foreseen) -> String {
    let mut text = days(f.days);
    if turn_days.is_some() && !f.turns.is_empty() {
        text += &format!(", {} turns", f.turns.len() + 1);
    }
    match j.fords().count() {
        0 if j.how() == How::Dry => text += " · dry",
        0 => {}
        1 => text += " · 1 river to wade",
        n => text += &format!(" · {n} rivers to wade"),
    }
    if j.passes() > 0 {
        text += " · over a pass";
    }
    if f.hungry {
        text += " · the food runs out";
    }
    text
}

pub fn days(n: u32) -> String {
    if n == 1 { "1 day".into() } else { format!("{n} days") }
}

pub fn in_the_way(b: Barrier) -> &'static str {
    match b {
        Barrier::Water => "Nobody can walk there: open water",
        Barrier::River => "A river too wide to wade is in the way",
        Barrier::Cliff => "Cliffs are in the way",
    }
}

/// The same, once they have come to see it.
pub fn no_further(b: Barrier) -> &'static str {
    match b {
        Barrier::Water => "open water is in the way",
        Barrier::River => "a river too wide to wade is in the way",
        Barrier::Cliff => "cliffs are in the way",
    }
}

/// A way over the land, in dashes this long: dark behind, so that it shows on any ground.
fn route_line(painter: &egui::Painter, line: &[egui::Pos2], dash: f32) {
    painter.line(line.to_vec(), egui::Stroke::new(5.0, egui::Color32::from_black_alpha(110)));
    painter.extend(egui::Shape::dashed_line(line, egui::Stroke::new(2.5, LINE), dash, 5.0));
}

/// The slips with words on the map, none of which lies over another.
#[derive(Default)]
struct Slips(RefCell<Vec<egui::Rect>>);

impl Slips {
    fn put(&self, painter: &egui::Painter, pen: Pen, at: egui::Pos2, text: String, tone: Tone) {
        let size = painter.layout_no_wrap(text.clone(), pen.font(Face::Text, 16.0), egui::Color32::BLACK).size() + egui::vec2(16.0, 6.0);
        let at = self.room(at, size);
        label(painter, pen, at, text, tone);
    }

    /// The nearest place above or below where there is room, which is then taken.
    fn room(&self, at: egui::Pos2, size: egui::Vec2) -> egui::Pos2 {
        let mut taken = self.0.borrow_mut();
        let places = (1..=12).flat_map(|k| [-1.0, 1.0].map(|way| at + egui::vec2(0.0, way * k as f32 * size.y * 0.25)));
        let free = |p: &egui::Pos2| taken.iter().all(|t| !t.intersects(egui::Rect::from_center_size(*p, size)));
        let at = std::iter::once(at).chain(places).find(free).unwrap_or(at);
        taken.push(egui::Rect::from_center_size(at, size));
        at
    }
}

/// How far a place is from a line between two others.
fn off_m(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let u = ((p - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
    p.distance(a + ab * u)
}

fn off(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let of = |p: egui::Pos2| DVec2::new(f64::from(p.x), f64::from(p.y));
    off_m(of(p), of(a), of(b)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slips_never_lie_over_each_other() {
        let slips = Slips::default();
        let size = egui::vec2(180.0, 26.0);
        for k in 0..5 {
            let at = egui::pos2(100.0 + 20.0 * k as f32, 100.0 + 5.0 * k as f32);
            assert!(slips.room(at, size).distance(at) < 80.0);
        }
        let all = slips.0.borrow();
        for (k, a) in all.iter().enumerate() {
            assert!(all[k + 1..].iter().all(|b| !a.intersects(*b)));
        }
    }
}
