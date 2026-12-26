//! Starting as a band (ADR 0027's first tier): a few people who walk the land until they settle.
//! The rules are `sim::town::band`'s; this finds their way, shows them and takes the player's
//! orders. Once they settle, the village demo (town.rs) goes on from there.

use std::cell::RefCell;
use std::collections::BTreeMap;

use eframe::egui;
use glam::DVec2;
use sim::town::band::{Band, BandEvent, FOOD, PARTS};
use sim::town::{Good, Resources};

use crate::cdlod::{Act, Citizen, Dress, Footing, Lies, Load, NoRoom};
use crate::journey::{Change, Foreseen, Journey, foresee, point};
use crate::style::{Face, Pen, Tone};
use crate::town::{DAY_S, PACES, RUSHES, SPEEDS, Spot, TURN_PACES, TURN_SPEEDS, Tempo, label, no_room, plan, rated_ground, resource_names};
use crate::walk::{Barrier, How, Land};

/// How many days a turn has while the player leads a band. (ADR 0027 has one, but in a day they
/// come only 200 m; this many are a turn of a village's at its slowest speed.)
pub const TURN_DAYS: u32 = 4;
/// No more parts of a day than this in one frame, however long it took.
const MOST_PARTS: u32 = 5 * PARTS;
/// A click this near (points on screen) to the band is on it.
const NEAR: f32 = 28.0;
/// This near (points on screen) to the way, the player can take hold of it.
const GRIP: f32 = 8.0;
/// From one to the next in a line (m), and how far they stand from each other's middle in camp.
const APART_M: f64 = 2.6;
const CAMP_M: f64 = 3.0;
const LINE: egui::Color32 = egui::Color32::from_rgb(250, 235, 180);
const OTHER: egui::Color32 = egui::Color32::from_rgb(190, 235, 190);
const FORD: egui::Color32 = egui::Color32::from_rgb(120, 200, 255);
/// The way to where the player points is found again once that, or the band, has moved so far (m).
const MOVED_M: f64 = 15.0;

/// What on the screen is under the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Over {
    #[default]
    Ground,
    Band,
    /// A place that they go by, or the last, where they are going.
    Stop(usize),
    /// The way to one of those.
    Line(usize),
    /// The other way that there is.
    Other,
}

/// A change to the journey that the player has not made yet, and what comes of it.
struct Look {
    /// Where the band was.
    from: DVec2,
    /// The day it was then: which turn they are somewhere in goes by that.
    day: u64,
    at: DVec2,
    change: Change,
    found: Result<Found, Barrier>,
}

struct Found {
    journey: Journey,
    kept: usize,
    foreseen: Foreseen,
}

/// The turn that is under way.
struct Playing {
    /// The part of a day it ends with.
    to: u64,
    /// The player has ended it: what is left goes by in a moment.
    ended: bool,
}

/// The village there would be where the band stands, while the player thinks about it.
struct Asking {
    at: DVec2,
    /// What came of it (`BandPlay::tried`), once it is known.
    answer: Option<(Option<Spot>, Option<NoRoom>)>,
    ratings: Vec<(DVec2, Lies)>,
}

/// What the player asks of the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asks {
    /// Settle where a village was tried.
    pub settle: bool,
    pub end: bool,
}

pub struct BandPlay {
    band: Band,
    land: Land,
    /// Where they are going: as many legs as the band has yet to go.
    journey: Journey,
    foreseen: Foreseen,
    /// The way they would take if the player looked for the other thing in it, if that spares
    /// them a river or saves them the time of keeping out of one.
    other: Option<Found>,
    /// How far they get in the next turn, as lines.
    reach: Vec<[DVec2; 2]>,
    /// The two above are not of how things stand.
    stale: bool,
    /// How they go when they are sent somewhere.
    how: How,
    look: Option<Look>,
    over: Over,
    /// The player has hold of what is under the pointer.
    held: bool,
    tempo: Tempo,
    playing: Option<Playing>,
    /// Turns follow each other till they are there, or something happens.
    travelling: bool,
    paused: bool,
    speed: usize,
    /// Parts of a day that have passed on the clock but not yet in the sim.
    owed: f32,
    /// The clock that people on screen go by (s).
    people_s: f64,
    selected: bool,
    /// The way they face, which turns with them.
    ahead: DVec2,
    /// What the parcels they have been to have.
    known: BTreeMap<u32, Resources>,
    here: Option<u32>,
    asking: Option<Asking>,
    /// What happened last, or why an order was refused.
    said: Option<(String, Tone)>,
}

impl BandPlay {
    pub fn new(at: DVec2, land: Land) -> Self {
        let at = at.round();
        Self {
            band: Band::new((at.x as i32, at.y as i32)),
            land,
            journey: Journey::default(),
            foreseen: Foreseen::default(),
            other: None,
            reach: Vec::new(),
            stale: true,
            how: How::default(),
            look: None,
            over: Over::default(),
            held: false,
            tempo: Tempo::default(),
            playing: None,
            travelling: false,
            paused: true,
            speed: 0,
            owed: 0.0,
            people_s: 0.0,
            selected: true,
            ahead: DVec2::Y,
            known: BTreeMap::new(),
            here: None,
            asking: None,
            said: None,
        }
    }

    pub fn band(&self) -> &Band {
        &self.band
    }

    pub fn people_s(&self) -> f64 {
        self.people_s
    }

    /// Where they are now, between one part of a day and the next.
    pub fn at(&self) -> DVec2 {
        let mut next = self.band.clone();
        next.step();
        point(self.band.at()).lerp(point(next.at()), f64::from(self.owed.clamp(0.0, 1.0)))
    }

    fn set_tempo(&mut self, tempo: Tempo) {
        if std::mem::replace(&mut self.tempo, tempo) != tempo {
            self.end_turn();
            (self.paused, self.speed, self.travelling, self.stale) = (true, 0, false, true);
            self.foreseen = foresee(&self.band, &self.journey, self.turn_days());
        }
    }

    fn turn_days(&self) -> Option<u32> {
        (self.tempo != Tempo::RealTime).then_some(TURN_DAYS)
    }

    fn speeds(&self) -> &'static [f32] {
        if self.turn_days().is_some() { &TURN_SPEEDS } else { &SPEEDS }
    }

    /// Whether days go by. (Nobody walks off while the player looks at where to settle.)
    pub fn is_running(&self) -> bool {
        !self.paused && self.asking.is_none() && (self.turn_days().is_none() || self.playing.is_some())
    }

    /// Lets days go by at one of the `speeds`: starts a turn, if none is under way.
    fn go_on(&mut self, speed: usize) {
        (self.speed, self.paused) = (speed, false);
        let turn = u64::from(TURN_DAYS * PARTS);
        if self.turn_days().is_some() && self.playing.is_none() {
            self.asking = None;
            self.playing = Some(Playing { to: (self.band.parts() / turn + 1) * turn, ended: false });
        }
    }

    fn pause_or_go_on(&mut self) {
        if self.is_running() {
            self.paused = true;
        } else {
            self.go_on(self.speed);
        }
    }

    /// Starts the next turn, or ends the one under way.
    fn next(&mut self) {
        match &mut self.playing {
            Some(turn) => (turn.ended, self.paused, self.travelling) = (true, false, false),
            None => {
                self.said = None;
                self.go_on(self.speed);
            }
        }
    }

    /// One turn after another, till they are there or something happens.
    fn travel(&mut self) {
        self.travelling = self.band.is_walking();
        if self.playing.is_none() {
            self.next();
        }
    }

    fn end_turn(&mut self) {
        if self.playing.take().is_some() {
            (self.owed, self.stale) = (0.0, true);
        }
    }

    /// Lets `dt` seconds pass.
    pub fn advance(&mut self, dt: f32) {
        if !self.is_running() {
            if self.stale && !self.held {
                self.think();
            }
            return;
        }
        self.stale = true;
        let by_turns = self.turn_days().is_some();
        let paces: &[f32] = if by_turns { &TURN_PACES } else { &PACES };
        let (days, pace) = if self.playing.as_ref().is_some_and(|t| t.ended) {
            (RUSHES, paces[paces.len() - 1])
        } else {
            (self.speeds()[self.speed] / DAY_S, paces[self.speed])
        };
        self.people_s += f64::from(dt.min(0.25) * pace);
        self.owed += dt * days * PARTS as f32;
        let before = self.at();
        for _ in 0..MOST_PARTS {
            if self.owed < 1.0 {
                break;
            }
            self.owed -= 1.0;
            self.step();
            if self.playing.as_ref().is_some_and(|t| self.band.parts() >= t.to) {
                self.end_turn();
                if !self.travelling {
                    break;
                }
                self.go_on(self.speed);
            }
        }
        self.owed = self.owed.min(1.0);
        let moved = (self.at() - before).normalize_or_zero();
        let turned = self.ahead + moved * f64::from((dt * 6.0).min(1.0));
        self.ahead = turned.normalize_or(moved);
    }

    fn step(&mut self) {
        for e in self.band.step() {
            self.travelling = false;
            self.said = match e {
                // Hunger is worth more than having arrived.
                BandEvent::Arrived => self.said.take().filter(|s| s.1 == Tone::Poor).or(Some(("They are there".into(), Tone::Good))),
                BandEvent::Hungry => Some(("Out of food: they go at half the pace. Stop, and they will find some".into(), Tone::Poor)),
                BandEvent::Left => Some(("Somebody left, for want of food".into(), Tone::Poor)),
            };
        }
        self.journey.walked(self.band.way().count());
        let now = self.band.parts();
        self.foreseen.turns.retain(|t| t.part > now);
        if now % u64::from(PARTS) == 0 {
            self.foreseen = foresee(&self.band, &self.journey, self.turn_days());
        }
    }

    /// Works out what the player may want to know before the days go on.
    fn think(&mut self) {
        self.stale = false;
        let from = point(self.band.at());
        self.foreseen = foresee(&self.band, &self.journey, self.turn_days());
        self.reach = match self.turn_days() {
            Some(n) => self.land.edge(from, f64::from(self.band.reach() * PARTS * n)),
            None => Vec::new(),
        };
        let other = self.try_out(Change::How(self.journey.how().other())).ok();
        self.other = other.filter(|o| o.journey.fords().count() != self.journey.fords().count());
    }

    /// What would come of a change to the journey.
    fn try_out(&self, change: Change) -> Result<Found, Barrier> {
        // Sent elsewhere, they go as they always do.
        let journey = if matches!(change, Change::Go(_)) || self.journey.is_empty() { &Journey::new(self.how) } else { &self.journey };
        let (journey, kept) = journey.with(&self.land, point(self.band.at()), change)?;
        let mut band = self.band.clone();
        journey.send(&mut band, kept);
        let foreseen = foresee(&band, &journey, self.turn_days());
        Ok(Found { journey, kept, foreseen })
    }

    fn take(&mut self, found: Found) {
        found.journey.send(&mut self.band, found.kept);
        // Those who start anew do so from where the rules have them.
        if found.kept == 0 {
            self.owed = 0.0;
        }
        (self.journey, self.foreseen) = (found.journey, found.foreseen);
        (self.look, self.other, self.said, self.stale) = (None, None, None, true);
        self.travelling &= self.band.is_walking();
    }

    fn change(&mut self, change: Change) {
        self.asking = None;
        match self.try_out(change) {
            Ok(found) => self.take(found),
            Err(b) => self.said = Some((in_the_way(b).into(), Tone::Poor)),
        }
    }

    fn halt(&mut self) {
        self.band.halt();
        (self.journey, self.foreseen) = (Journey::new(self.how), Foreseen::default());
        (self.look, self.other, self.travelling, self.stale) = (None, None, false, true);
    }

    /// Goes round rivers from now on, or no longer.
    fn go_by(&mut self, how: How) {
        self.how = how;
        if !self.journey.is_empty() && self.journey.how() != how {
            self.change(Change::How(how));
        }
    }

    /// The parcel they are in, if nothing is known of it yet. Answer with `learn`.
    pub fn new_parcel(&mut self, parcel: Option<u32>) -> Option<u32> {
        self.here = parcel;
        parcel.filter(|p| !self.known.contains_key(p))
    }

    pub fn learn(&mut self, parcel: u32, has: Resources) {
        self.known.insert(parcel, has);
        let names = resource_names(has);
        if self.band.parts() > 0 && !names.is_empty() {
            self.travelling = false;
            self.said = Some((format!("They have come to land with {names}"), Tone::Good));
        }
    }

    /// The pointer is at a place on the screen, and on the ground there: shows what a click or
    /// letting go would do, before anybody goes. `pressed` while the player holds it down.
    pub fn point_at(&mut self, pointer: Option<(egui::Pos2, DVec2)>, then: bool, pressed: bool, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        let Some((pos, at)) = pointer.filter(|_| self.asking.is_none()) else {
            if !self.held {
                (self.look, self.over) = (None, Over::Ground);
            }
            return;
        };
        if !self.held && !pressed {
            self.over = self.under(pos, to_screen);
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
        let from = point(self.band.at());
        let day = self.band.day();
        let near = |l: &Look| l.change.at(at) == change && l.at.distance(at) < MOVED_M && l.from.distance(from) < MOVED_M && l.day == day;
        // (Letting go puts it just where the pointer is.)
        if (self.held && !pressed) || !self.look.as_ref().is_some_and(near) {
            self.look = Some(Look { from, day, at, change, found: self.try_out(change) });
        }
    }

    /// Whether a drag that starts now is the player's hold on the way, not on the map.
    pub fn can_hold(&self) -> bool {
        self.selected && self.asking.is_none() && matches!(self.over, Over::Stop(_) | Over::Line(_))
    }

    pub fn hold(&mut self) {
        self.held = self.can_hold();
    }

    pub fn holds(&self) -> bool {
        self.held
    }

    /// The player lets go of the way where they pointed last.
    pub fn let_go(&mut self) {
        if !std::mem::take(&mut self.held) {
            return;
        }
        self.over = Over::Ground;
        // The band may have come further since; a stretch they have finished has no more places.
        let Some(l) = self.look.take() else { return };
        let n = self.journey.stops().len();
        if matches!(l.change, Change::By(k, _) | Change::Move(k, _) if k < n) {
            self.change(l.change);
        }
    }

    /// A click where the pointer is, on the ground at `at`.
    pub fn click(&mut self, at: DVec2, then: bool) {
        match self.over {
            Over::Band => self.selected = !self.selected,
            _ if !self.selected => {}
            Over::Other => {
                if let Some(o) = self.other.take() {
                    self.change(Change::How(o.journey.how()));
                }
            }
            Over::Ground if then && !self.journey.is_empty() => self.change(Change::Then(at)),
            Over::Ground => self.change(Change::Go(at)),
            Over::Stop(_) | Over::Line(_) => {}
        }
    }

    /// The other click: leaves out a place on the way, or puts the band away.
    pub fn click_away(&mut self) {
        match self.over {
            Over::Stop(k) if self.can_hold() && k < self.journey.stops().len() => {
                self.over = Over::Ground;
                if self.journey.stops().len() == 1 { self.halt() } else { self.change(Change::Drop(k)) }
            }
            _ => self.put_away(),
        }
    }

    fn under(&self, pos: egui::Pos2, to_screen: impl Fn(DVec2) -> egui::Pos2) -> Over {
        if self.is_on(pos, &to_screen) {
            return Over::Band;
        }
        if !self.selected {
            return Over::Ground;
        }
        let on = |line: &[DVec2]| line.windows(2).any(|ab| off(pos, to_screen(ab[0]), to_screen(ab[1])) < GRIP);
        if let Some(k) = self.journey.stops().position(|s| to_screen(s).distance(pos) < GRIP + 4.0) {
            return Over::Stop(k);
        }
        if let Some(k) = self.journey.lines(self.at()).iter().position(|l| on(l)) {
            return Over::Line(k);
        }
        if self.offered().is_some_and(|o| o.journey.lines(self.at()).iter().any(|l| on(l))) {
            return Over::Other;
        }
        Over::Ground
    }

    /// The other way, while the player can think about it.
    fn offered(&self) -> Option<&Found> {
        self.other.as_ref().filter(|_| self.selected && !self.is_running() && !self.stale && self.asking.is_none())
    }

    /// The camera keeps up with them while days go by.
    pub fn leads(&self) -> bool {
        self.selected && self.is_running() && !self.held
    }

    /// How many rivers they have yet to wade, and whether they are in one.
    fn rivers_to_go(&self) -> (usize, bool) {
        let first = self.band.way().next().map(|l| l.to);
        (self.journey.fords().count(), first.is_some_and(|to| self.journey.fords().any(|f| f == to)))
    }

    /// Whether a place on screen is on the band or on the slip with their number.
    pub fn is_on(&self, at: egui::Pos2, to_screen: impl Fn(DVec2) -> egui::Pos2) -> bool {
        let (band, ring, up) = self.mark(to_screen);
        at.distance(band) < ring.x.max(NEAR) || at.distance(band - egui::vec2(0.0, up)) < NEAR
    }

    /// Where the band is on screen, the size of the ring round it, and how far above it the slip
    /// with their number is: clear of the people from close by.
    fn mark(&self, to_screen: impl Fn(DVec2) -> egui::Pos2) -> (egui::Pos2, egui::Vec2, f32) {
        let at = to_screen(self.at());
        let px_m = at.distance(to_screen(self.at() + DVec2::X)).max(at.distance(to_screen(self.at() + DVec2::Y)));
        let ring = egui::vec2(24.0, 14.0).max(egui::vec2(1.0, 0.6) * px_m * 5.0);
        (at, ring, 34.0_f32.max(ring.y + 3.0 * px_m))
    }

    pub fn put_away(&mut self) {
        if self.asking.take().is_none() {
            self.selected = false;
        }
    }

    pub fn keys(&mut self, i: &egui::InputState) {
        if i.key_pressed(egui::Key::Space) {
            self.pause_or_go_on();
        }
        if self.turn_days().is_some() && i.key_pressed(egui::Key::Enter) {
            if i.modifiers.shift { self.travel() } else { self.next() }
        }
        let keys = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4];
        for (k, key) in keys.into_iter().enumerate().take(self.speeds().len()) {
            if i.key_pressed(key) {
                self.go_on(k);
            }
        }
        if i.key_pressed(egui::Key::Escape) {
            if self.held {
                (self.held, self.look, self.over) = (false, None, Over::Ground);
            } else {
                self.put_away();
            }
        }
        if i.key_pressed(egui::Key::X) {
            self.halt();
        }
        if i.key_pressed(egui::Key::K) {
            self.go_by(self.how.other());
        }
        if i.key_pressed(egui::Key::F) {
            self.ask();
        }
    }

    /// Stops them, to see what village there would be here.
    fn ask(&mut self) {
        self.halt();
        self.owed = 0.0;
        self.asking = Some(Asking { at: self.at(), answer: None, ratings: Vec::new() });
    }

    /// Where a village should be tried out. Answer with `tried`.
    pub fn wants_trial(&self) -> Option<DVec2> {
        self.asking.as_ref().filter(|a| a.answer.is_none()).map(|a| a.at)
    }

    /// The village there would be, why there can be none, and how one would lie round about.
    pub fn tried(&mut self, spot: Option<Spot>, why_not: Option<NoRoom>, ratings: Vec<(DVec2, Lies)>) {
        if let Some(a) = &mut self.asking {
            a.answer = Some((spot, why_not));
            a.ratings = ratings;
        }
    }

    /// The people, for the renderer: in a loose line on the way, in a ring in camp.
    pub fn people(&self) -> Vec<Citizen> {
        let (at, n) = (self.at(), self.band.people());
        let walking = self.band.is_walking();
        let side = self.ahead.perp();
        let person = |k: u32| {
            let (pos, ahead) = if walking {
                let row = f64::from(k) - f64::from(n - 1) * 0.5;
                let aside = if k % 2 == 0 { 0.9 } else { -0.7 };
                (at - self.ahead * row * APART_M + side * aside, self.ahead)
            } else {
                let out = DVec2::from_angle(f64::from(k) * std::f64::consts::TAU / f64::from(n));
                (at + out * CAMP_M, -out)
            };
            Citizen {
                id: 7_300 + k,
                pos,
                ahead,
                footing: Footing::Ground,
                act: match k % 3 {
                    _ if walking => Act::Walk,
                    0 => Act::Talk,
                    _ => Act::Stand,
                },
                load: match k % 4 {
                    _ if !walking => Load::None,
                    0 => Load::Staff,
                    1 => Load::Pack,
                    2 => Load::Sack,
                    _ => Load::Basket,
                },
                dress: if k == 0 { Dress::Pedlar } else { Dress::Wayfarer },
                child: false,
                walked: 1.4 * self.people_s,
                pace: 1.0,
            }
        };
        (0..n).map(person).collect()
    }

    pub fn overlay(&self, painter: &egui::Painter, pen: Pen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        let (at, ring, up) = self.mark(&to_screen);
        if let Some(a) = &self.asking {
            rated_ground(painter, &a.ratings, &to_screen);
            if let Some((Some(s), why)) = &a.answer {
                plan(painter, s, why.is_none(), &to_screen);
            }
        }
        let slips = Slips::default();
        let tone = if self.band.is_hungry() { Tone::Poor } else { Tone::Plain };
        slips.put(painter, pen, at - egui::vec2(0.0, up), format!("Band · {}", self.band.people()), tone);
        let on_screen = |line: Vec<DVec2>| line.into_iter().map(&to_screen).collect::<Vec<_>>();
        let mark_fords = |j: &Journey| {
            for f in j.fords() {
                painter.circle(to_screen(point(f)), 4.0, FORD, egui::Stroke::new(1.5, egui::Color32::from_black_alpha(160)));
            }
        };
        let resting = !self.is_running() && self.asking.is_none();
        if self.selected && resting && !self.stale {
            for ab in &self.reach {
                painter.line_segment(ab.map(&to_screen), egui::Stroke::new(5.0, egui::Color32::from_black_alpha(100)));
                painter.line_segment(ab.map(&to_screen), egui::Stroke::new(2.5, egui::Color32::from_white_alpha(220)));
            }
        }
        if let Some(o) = self.offered() {
            let lines = o.journey.lines(self.at());
            let hot = self.over == Over::Other;
            for line in &lines {
                let line = on_screen(line.clone());
                painter.line(line.clone(), egui::Stroke::new(5.0, egui::Color32::from_black_alpha(80)));
                painter.line(line, egui::Stroke::new(if hot { 4.5 } else { 3.0 }, OTHER));
            }
            // Where it is furthest from the other, so that the two are not taken for each other.
            let theirs: Vec<DVec2> = self.journey.lines(self.at()).concat();
            let away = |p: DVec2| theirs.windows(2).map(|ab| off_m(p, ab[0], ab[1])).fold(f64::INFINITY, f64::min);
            let halfway = lines.iter().flat_map(|l| l.windows(2)).map(|ab| (ab[0] + ab[1]) * 0.5);
            if let Some(p) = halfway.max_by(|a, b| away(*a).total_cmp(&away(*b))) {
                let text = format!("Or: {}", self.what_it_takes(&o.journey, &o.foreseen));
                slips.put(painter, pen, to_screen(p) - egui::vec2(0.0, 18.0), text, if hot { Tone::Good } else { Tone::Plain });
            }
        }
        // While it is being pulled about, only what would come of that.
        let pulled = self.look.as_ref().filter(|_| self.held).and_then(|l| l.found.as_ref().ok());
        let now = pulled.map_or((&self.journey, &self.foreseen), |f| (&f.journey, &f.foreseen));
        let end = now.0.end().map(&to_screen);
        if let (Some(end), None) = (end, &self.asking) {
            for line in now.0.lines(self.at()) {
                route_line(painter, &on_screen(line), 10.0);
            }
            mark_fords(now.0);
            for (k, s) in now.0.stops().enumerate() {
                let hot = self.selected && self.over == Over::Stop(k);
                let last = k + 1 == now.0.stops().len();
                painter.circle(to_screen(s), if last { 6.0 } else { 4.5 } + if hot { 2.0 } else { 0.0 }, LINE.gamma_multiply(if last { 0.5 } else { 1.0 }), egui::Stroke::new(2.0, if last { LINE } else { egui::Color32::BLACK }));
            }
            self.mark_turns(painter, pen, &slips, now.1, &to_screen);
            let tone = if now.1.hungry { Tone::Poor } else { Tone::Trade };
            slips.put(painter, pen, end - egui::vec2(0.0, 24.0), self.what_it_takes(now.0, now.1), tone);
        }
        if let Some(l) = &self.look {
            let at = to_screen(l.at);
            match &l.found {
                Err(b) => slips.put(painter, pen, at - egui::vec2(0.0, 24.0), in_the_way(*b).to_string(), Tone::Poor),
                // Not over the place they are going to already.
                Ok(f) if !self.held && end.is_none_or(|e| e.distance(at) > NEAR) => {
                    for line in f.journey.lines(self.at()) {
                        route_line(painter, &on_screen(line), 4.0);
                    }
                    mark_fords(&f.journey);
                    self.mark_turns(painter, pen, &slips, &f.foreseen, &to_screen);
                    let tone = if f.foreseen.hungry { Tone::Poor } else { Tone::Plain };
                    slips.put(painter, pen, at - egui::vec2(0.0, 24.0), self.what_it_takes(&f.journey, &f.foreseen), tone);
                }
                Ok(_) => {}
            }
        }
        if self.selected {
            painter.add(egui::Shape::ellipse_stroke(at, ring, egui::Stroke::new(2.5, LINE)));
        }
    }

    /// Where they are when each turn ends, by number: from now on it is the first.
    fn mark_turns(&self, painter: &egui::Painter, pen: Pen, slips: &Slips, f: &Foreseen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        for (k, t) in f.turns.iter().enumerate() {
            let at = to_screen(t.at);
            painter.circle(at, 9.0, if t.wading { FORD } else { LINE }, egui::Stroke::new(1.5, egui::Color32::BLACK));
            pen.text(painter, at, egui::Align2::CENTER_CENTER, k + 1, Face::Bold, 13.0, egui::Color32::BLACK);
            if t.wading {
                slips.put(painter, pen, at - egui::vec2(0.0, 24.0), "The turn ends in the river".into(), Tone::Poor);
            }
        }
    }

    /// How long it takes, and what is on the way.
    fn what_it_takes(&self, j: &Journey, f: &Foreseen) -> String {
        let mut text = days(f.days);
        if self.turn_days().is_some() && !f.turns.is_empty() {
            text += &format!(", {} turns", f.turns.len() + 1);
        }
        match j.fords().count() {
            0 if j.how() == How::Dry => text += " · dry",
            0 => {}
            n => text += &format!(" · {}", fords(n)),
        }
        if j.passes() > 0 {
            text += " · over a pass";
        }
        if f.hungry {
            text += " · the food runs out";
        }
        text
    }

    pub fn show(&mut self, ctx: &egui::Context, pen: Pen, tempo: Tempo) -> Asks {
        self.set_tempo(tempo);
        let mut asks = Asks::default();
        egui::Window::new("The time of the band")
            .title_bar(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_TOP, [-12.0, 12.0])
            .show(ctx, |ui| self.clock(ui, pen));
        match self.over {
            _ if self.held => ctx.set_cursor_icon(egui::CursorIcon::Grabbing),
            _ if ctx.is_pointer_over_egui() => {}
            Over::Stop(_) | Over::Line(_) if self.can_hold() => ctx.set_cursor_icon(egui::CursorIcon::Grab),
            Over::Other | Over::Band => ctx.set_cursor_icon(egui::CursorIcon::PointingHand),
            _ => {}
        }
        egui::Window::new("The band")
            .title_bar(false)
            .resizable(false)
            .default_pos([12.0, 12.0])
            .show(ctx, |ui| {
                ui.set_width(300.0);
                self.contents(ui, pen, &mut asks);
            });
        asks
    }

    /// The days, and what makes them go by.
    fn clock(&mut self, ui: &mut egui::Ui, pen: Pen) {
        ui.horizontal(|ui| {
            let day = self.band.day() + 1;
            let turn = self.band.parts() / u64::from(TURN_DAYS * PARTS) + 1;
            ui.label(pen.rich(if self.turn_days().is_some() { format!("Turn {turn} · day {day}") } else { format!("Day {day}") }, Face::Title, 20.0));
            if ui.button(if self.is_running() { "Pause" } else { "Go on" }).on_hover_text("Space").clicked() {
                self.pause_or_go_on();
            }
            for (k, speed) in self.speeds().iter().enumerate() {
                if ui.selectable_label(self.speed == k, format!("{speed:.0}×")).on_hover_text(format!("{}", k + 1)).clicked() {
                    if self.is_running() { self.go_on(k) } else { self.speed = k }
                }
            }
        });
        if self.turn_days().is_none() {
            return;
        }
        ui.horizontal(|ui| {
            let (text, hint) = if self.playing.is_some() { ("End turn", "What is left of the turn goes by in a moment (Enter)") } else { ("Next turn", "Start the next turn (Enter)") };
            if ui.button(pen.rich(text, Face::Bold, 18.0)).on_hover_text(hint).clicked() {
                self.next();
            }
            let hint = "One turn after another till they are there, unless something happens (Shift+Enter)";
            if self.travelling {
                if ui.button("Stop after this turn").clicked() {
                    self.travelling = false;
                }
            } else if ui.add_enabled(self.band.is_walking(), egui::Button::new("Travel on")).on_hover_text(hint).clicked() {
                self.travel();
            }
        });
    }

    fn contents(&mut self, ui: &mut egui::Ui, pen: Pen, asks: &mut Asks) {
        let say = |ui: &mut egui::Ui, text: String, tone: Tone| ui.label(egui::RichText::new(text).color(pen.p.tone(tone)));
        ui.label(pen.rich("The band", Face::Title, 24.0));
        ui.separator();
        let food = self.band.food();
        let lasts = food / self.band.people().max(1);
        ui.label(format!("{} people", self.band.people()));
        let tone = if lasts < 5 { Tone::Poor } else { Tone::Plain };
        let kinds: Vec<String> = FOOD.iter().filter(|g| self.band.stock().get(**g) > 0).map(|g| format!("{} {}", self.band.stock().get(*g), food_name(*g))).collect();
        say(ui, format!("Food for {} of walking", days(lasts)), tone).on_hover_text(if kinds.is_empty() { "Nothing left".into() } else { kinds.join(", ") });
        ui.label(format!("{} wood, to build with", self.band.stock().get(Good::Wood)));
        ui.label(match self.here.and_then(|p| self.known.get(&p)).map(|h| resource_names(*h)) {
            Some(names) if !names.is_empty() => format!("This land has {names}"),
            Some(_) => "Nothing special about this land".into(),
            None => "Nobody knows this land yet".into(),
        });
        let to_go = self.what_it_takes(&self.journey, &self.foreseen);
        ui.label(match (self.band.is_walking(), self.rivers_to_go().1) {
            (false, _) => "In camp, living off the land".into(),
            (_, true) => format!("Wading a river: {to_go}"),
            _ => format!("On the way: {to_go}"),
        });
        if let Some((text, tone)) = &self.said {
            say(ui, text.clone(), *tone);
        }
        ui.separator();
        if let Some(a) = &self.asking {
            match &a.answer {
                None => _ = ui.label("Looking round…"),
                Some((_, Some(why))) => {
                    say(ui, no_room(*why), Tone::Poor);
                    ui.label("Green land nearby has room for a village");
                }
                Some((spot, None)) => {
                    if let Some(s) = spot {
                        ui.label(s.land());
                    }
                    if ui.button("Found the village here").clicked() {
                        asks.settle = true;
                    }
                }
            }
            if ui.button("Go on wandering").on_hover_text("Esc").clicked() {
                self.asking = None;
            }
        } else {
            ui.horizontal(|ui| {
                if ui.button("Settle here…").on_hover_text("See what village there would be (F)").clicked() {
                    self.ask();
                }
                if ui.add_enabled(self.band.is_walking(), egui::Button::new("Stop")).on_hover_text("X").clicked() {
                    self.halt();
                }
            });
            let mut dry = self.how == How::Dry;
            if ui.checkbox(&mut dry, "Keep dry").on_hover_text("Go round rivers where there is a way round (K)").changed() {
                self.go_by(if dry { How::Dry } else { How::Quickest });
            }
        }
        ui.label(egui::RichText::new("Click the ground to send them · Drag the way to go by somewhere else · Shift-click to go on from there · Right-click a place to leave it out · R: find them").weak().small());
        if ui.small_button("End").on_hover_text("Back to the world as it was").clicked() {
            asks.end = true;
        }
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

fn days(n: u32) -> String {
    if n == 1 { "1 day".into() } else { format!("{n} days") }
}

fn fords(n: usize) -> String {
    if n == 1 { "1 river to wade".into() } else { format!("{n} rivers to wade") }
}

fn in_the_way(b: Barrier) -> &'static str {
    match b {
        Barrier::Water => "Nobody can walk there: open water",
        Barrier::River => "A river too wide to wade is in the way",
        Barrier::Cliff => "Cliffs are in the way",
    }
}

fn food_name(g: Good) -> &'static str {
    match g {
        Good::Fruit => "berries",
        Good::Meat => "meat",
        _ => "grain",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walk::tests::land_of;
    use crate::world::{self, World};

    const CELL: f64 = 100.0;

    fn world_42() -> World {
        world::generate("continents", 42, 4, 0, &world::Shape::default()).expect("a world")
    }

    fn start(w: &World) -> DVec2 {
        let s = &w.manifest.starts[0];
        DVec2::new(f64::from(s.x) + 0.5, f64::from(s.y) + 0.5) * CELL
    }

    /// The ground as a screen, 1 m a point.
    fn flat(p: DVec2) -> egui::Pos2 {
        egui::pos2(p.x as f32, p.y as f32)
    }

    fn points(p: &mut BandPlay, at: DVec2, then: bool, pressed: bool) {
        p.point_at(Some((flat(at), at)), then, pressed, flat);
    }

    fn clicks(p: &mut BandPlay, at: DVec2, then: bool) {
        points(p, at, then, false);
        p.click(at, then);
    }

    fn drags(p: &mut BandPlay, from: DVec2, to: DVec2) {
        points(p, from, false, false);
        assert!(p.can_hold());
        points(p, from, false, true);
        p.hold();
        points(p, to - 5.0, false, true);
        points(p, to, false, false);
        p.let_go();
    }

    /// Places round the start that can be walked to.
    fn round(p: &BandPlay, from: DVec2, m: f64) -> Vec<DVec2> {
        let all = (0..12).map(|k| (from + DVec2::from_angle(f64::from(k) * 0.52) * m).round());
        all.filter(|to| p.land.way(from, *to, How::Quickest).is_ok()).collect()
    }

    fn run(p: &mut BandPlay, s: f32) {
        (0..(s * 60.0) as u32).for_each(|_| p.advance(1.0 / 60.0));
    }

    /// Bare level land, with rivers through these places.
    fn on_flat(river: &[(f64, f64, f64)]) -> BandPlay {
        let mut p = BandPlay::new(DVec2::new(1_030.0, 2_020.0), crate::walk::tests::land(|_| 0.0, river));
        p.set_tempo(Tempo::STANDARD);
        p
    }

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

    #[test]
    fn nobody_walks_into_the_sea_or_off_the_map() {
        let w = world_42();
        let (t, from) = (&w.terrain, start(&w));
        let sea = (0..t.flags.len()).find(|i| !t.is_land(*i)).expect("a sea");
        let at = DVec2::new((sea % t.width) as f64 + 0.5, (sea / t.width) as f64 + 0.5) * CELL;
        let mut p = BandPlay::new(from, land_of(&w));
        points(&mut p, at, false, false);
        assert!(p.look.as_ref().is_some_and(|l| l.found.as_ref().is_err_and(|b| *b == Barrier::Water)));
        p.click(at, false);
        assert!(!p.band.is_walking() && p.said.is_some());
    }

    #[test]
    fn a_picked_band_walks_where_the_player_clicks_and_never_jumps() {
        let w = world_42();
        let from = start(&w).round();
        let mut p = BandPlay::new(from, land_of(&w));
        p.set_tempo(Tempo::RealTime);
        let to = round(&p, from, 1_500.0)[0];
        clicks(&mut p, from, false);
        clicks(&mut p, to, false);
        assert!(!p.band.is_walking(), "it was not picked");
        clicks(&mut p, from, false);
        clicks(&mut p, to, false);
        assert!(p.band.is_walking());
        p.advance(1.0);
        assert_eq!(point(p.band.at()), from, "it starts paused");
        p.pause_or_go_on();
        let mut last = p.at();
        for k in 0..6_000 {
            p.advance(1.0 / 60.0);
            if k == 90 {
                p.change(Change::Go(from));
                p.change(Change::Then(to));
            }
            let now = p.at();
            assert!(now.distance(last) < 12.0, "{} m in a frame", now.distance(last));
            last = now;
        }
        assert!(!p.band.is_walking() && p.journey.is_empty());
        assert!(p.at().distance(to) < 1.0);
        assert_eq!(p.people().len(), 8);
    }

    #[test]
    fn pointing_shows_what_a_click_then_does_and_sends_nobody() {
        let w = world_42();
        let from = start(&w);
        let mut p = BandPlay::new(from, land_of(&w));
        let all = round(&p, from.round(), 2_500.0);
        assert!(all.len() >= 4);
        for to in all {
            p.halt();
            points(&mut p, to, false, false);
            assert!(!p.band.is_walking());
            let shown = p.look.as_ref().and_then(|l| l.found.as_ref().ok()).map(|f| (f.journey.clone(), f.foreseen.clone()));
            p.click(to, false);
            assert_eq!(Some((p.journey.clone(), p.foreseen.clone())), shown);
            assert!(p.journey.legs().eq(p.band.way().copied()));
        }
        p.selected = false;
        points(&mut p, from + 400.0, false, false);
        assert!(p.look.is_none());
    }

    #[test]
    fn a_turn_ends_by_itself_and_waits_for_the_player() {
        let mut p = on_flat(&[]);
        clicks(&mut p, DVec2::new(3_130.0, 2_020.0), false);
        run(&mut p, 1.0);
        assert_eq!(p.band.parts(), 0, "nothing goes by before the first turn");
        let ends: Vec<DVec2> = p.foreseen.turns.iter().map(|t| t.at).collect();
        assert_eq!(ends, [DVec2::new(1_830.0, 2_020.0), DVec2::new(2_630.0, 2_020.0)]);
        p.next();
        run(&mut p, 60.0);
        assert_eq!((p.band.day(), p.at(), p.is_running()), (u64::from(TURN_DAYS), ends[0], false));
        // The rest of a turn that is ended goes by in a moment, and no more than that.
        p.next();
        run(&mut p, 0.5);
        p.next();
        run(&mut p, 1.0);
        assert_eq!((p.band.day(), p.at()), (2 * u64::from(TURN_DAYS), ends[1]));
        p.next();
        run(&mut p, 60.0);
        assert!(!p.band.is_walking() && p.said.is_some());
        // In camp for a turn, what is pointed at is still counted from now.
        let there = DVec2::new(1_530.0, 2_020.0);
        points(&mut p, there, false, false);
        p.next();
        run(&mut p, 5.0);
        points(&mut p, there, false, false);
        run(&mut p, 60.0);
        points(&mut p, there, false, false);
        let shown = p.look.as_ref().and_then(|l| l.found.as_ref().ok()).expect("a way");
        assert_eq!(shown.foreseen.turns.iter().map(|t| t.part).collect::<Vec<_>>(), [u64::from(5 * TURN_DAYS * PARTS)]);
    }

    #[test]
    fn travelling_on_plays_turns_till_they_are_there() {
        let mut p = on_flat(&[]);
        clicks(&mut p, DVec2::new(3_130.0, 2_020.0), false);
        p.travel();
        run(&mut p, 200.0);
        assert_eq!((p.band.day(), p.travelling, p.is_running()), (3 * u64::from(TURN_DAYS), false, false));
        // It stops at the end of a turn in which something happened.
        clicks(&mut p, DVec2::new(1_030.0, 2_020.0), false);
        p.travel();
        run(&mut p, 1.0);
        p.learn(7, Resources::default().and(sim::town::Resource::ALL[0]));
        run(&mut p, 60.0);
        assert_eq!((p.band.day(), p.is_running(), p.band.is_walking()), (4 * u64::from(TURN_DAYS), false, true));
    }

    #[test]
    fn pulling_the_way_takes_them_by_another_place() {
        let mut p = on_flat(&[]);
        let (end, by) = (DVec2::new(3_130.0, 2_020.0), DVec2::new(2_200.0, 2_900.0));
        clicks(&mut p, end, false);
        drags(&mut p, DVec2::new(2_000.0, 2_022.0), by);
        assert_eq!(p.journey.stops().collect::<Vec<_>>(), [by, end]);
        assert!(p.journey.legs().eq(p.band.way().copied()));
        // The place can be moved, and left out again.
        let there = DVec2::new(2_300.0, 1_200.0);
        drags(&mut p, by, there);
        assert_eq!(p.journey.stops().collect::<Vec<_>>(), [there, end]);
        points(&mut p, there, false, false);
        p.click_away();
        assert_eq!(p.journey.stops().collect::<Vec<_>>(), [end]);
        // The same in the middle of a turn, for a place further on.
        clicks(&mut p, DVec2::new(3_130.0, 3_000.0), true);
        p.next();
        run(&mut p, 2.0);
        let at = p.at();
        drags(&mut p, DVec2::new(3_130.0, 2_600.0), DVec2::new(3_400.0, 2_600.0));
        assert_eq!((p.at(), p.journey.stops().len()), (at, 3));
        // Leaving out the last of all stops them.
        p.change(Change::Go(end));
        points(&mut p, end, false, false);
        p.click_away();
        assert!(!p.band.is_walking() && p.journey.is_empty() && p.selected);
    }

    #[test]
    fn a_drag_on_the_ground_is_not_an_order() {
        let mut p = on_flat(&[]);
        points(&mut p, DVec2::new(2_000.0, 2_000.0), false, false);
        assert!(!p.can_hold());
        p.hold();
        points(&mut p, DVec2::new(2_400.0, 2_000.0), false, true);
        p.let_go();
        assert!(p.journey.is_empty());
        // Nor is one of the way that cannot be.
        clicks(&mut p, DVec2::new(3_130.0, 2_020.0), false);
        let was = p.journey.clone();
        drags(&mut p, DVec2::new(2_000.0, 2_020.0), DVec2::new(-300.0, 2_000.0));
        assert_eq!(p.journey, was);
        assert!(p.said.is_some());
    }

    #[test]
    fn the_dry_way_is_offered_and_can_be_the_rule() {
        let river = [(2_000.0, -50.0, 8.0), (2_000.0, 2_900.0, 8.0)];
        let mut p = on_flat(&river);
        let end = DVec2::new(3_010.0, 2_040.0);
        clicks(&mut p, end, false);
        run(&mut p, 0.1);
        let o = p.offered().expect("a way round");
        assert_eq!((p.journey.fords().count(), o.journey.fords().count()), (1, 0));
        assert!(o.foreseen.days > p.foreseen.days);
        let line = o.journey.lines(p.at())[0].clone();
        clicks(&mut p, line[0].lerp(line[1], 0.7), false);
        assert_eq!((p.journey.fords().count(), p.journey.end(), p.how), (0, Some(end), How::Quickest));
        // Now it is the quick way that is offered.
        run(&mut p, 0.1);
        assert_eq!(p.offered().expect("the quick way").journey.fords().count(), 1);
        p.halt();
        p.go_by(How::Dry);
        clicks(&mut p, end, false);
        assert_eq!(p.journey.fords().count(), 0);
        p.go_by(How::Quickest);
        assert_eq!(p.journey.fords().count(), 1);
        // There is nothing to choose without a river.
        let mut p = on_flat(&[]);
        clicks(&mut p, end, false);
        run(&mut p, 0.1);
        assert!(p.offered().is_none() && !p.reach.is_empty());
    }

    #[test]
    fn asking_to_settle_stops_them_till_the_player_decides() {
        let w = world_42();
        let from = start(&w);
        let mut p = BandPlay::new(from, land_of(&w));
        p.change(Change::Go(from + DVec2::new(300.0, 0.0)));
        p.next();
        p.advance(0.1);
        p.ask();
        assert!(!p.band.is_walking() && p.wants_trial() == Some(p.at()));
        p.tried(None, Some(NoRoom::Water), Vec::new());
        assert!(p.wants_trial().is_none());
        let day = p.people_s;
        p.advance(1.0);
        assert_eq!(p.people_s, day);
        p.put_away();
        assert!(p.asking.is_none() && p.selected);
    }
}
