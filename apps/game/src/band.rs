//! Starting as a band (ADR 0027's first tier): a few people who walk the land until they settle.
//! The rules are `sim::town::band`'s; this finds their way, shows them and takes the player's
//! orders. Once they settle, the game of the villages (town.rs) goes on from there.

use std::collections::BTreeMap;

use eframe::egui;
use glam::DVec2;
use serde::{Deserialize, Serialize};
use sim::town::band::{Band, BandEvent, FOOD, PARTS};
use sim::town::{Good, Resources};

use crate::cdlod::{Act, Citizen, Dress, Footing, Lies, Load, NoRoom};
use crate::journey::{Change, Journey, point};
use crate::lead::{Away, Lead, Led, Found, days, in_the_way, no_further, what_it_takes};
use crate::saves;
use crate::style::{Face, Pen, Tone};
use crate::town::{card, heading};
use crate::town::{DAY_S, PACES, RUSHES, SPEEDS, Spot, TURN_PACES, TURN_SPEEDS, Tempo, no_room, plan, rated_ground, land_names};
use crate::town::scouts::{metres, sight_m};
use crate::town::players::Others;
use crate::town::together::{Walkers, Word};
use crate::walk::{How, Land};
use sim::town::scouts::{Known, VILLAGE_SIGHT_M};

/// How many days a turn has while the player leads a band. (ADR 0027 has one, but in a day they
/// come only 200 m; this many are a turn of a village's at its slowest speed.)
pub const TURN_DAYS: u32 = 4;
/// No more parts of a day than this in one frame, however long it took.
const MOST_PARTS: u32 = 5 * PARTS;
/// From one to the next in a line (m), and how far they stand from each other's middle in camp.
const APART_M: f64 = 2.6;
const CAMP_M: f64 = 3.0;
/// The turn that is under way.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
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
    /// It has to be tried out, perhaps once more.
    open: bool,
    ratings: Vec<(DVec2, Lies)>,
}

/// The band as it is saved. (Something new in it needs `#[serde(default)]`: see town/save.rs.)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    band: Band,
    journey: Journey,
    how: How,
    tempo: String,
    playing: Option<Playing>,
    /// What the parcels have that they have been to.
    known: BTreeMap<u32, Resources>,
    seen: Option<Known>,
}

impl Kept {
    pub fn at(&self) -> DVec2 {
        point(self.band.at())
    }

    pub fn day(&self) -> u64 {
        self.band.day()
    }
}

/// What the player asks of the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asks {
    /// Settle where a village was tried.
    pub settle: bool,
    /// Let others join, or no more.
    pub company: bool,
    pub end: bool,
}

pub struct BandPlay {
    band: Band,
    land: Land,
    /// Where they are going, and what the player points at.
    lead: Lead,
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
    /// The way they face, which turns with them.
    ahead: DVec2,
    /// What the parcels they have been to have.
    known: BTreeMap<u32, Resources>,
    here: Option<u32>,
    /// What they have seen of the land, if it is not all known.
    seen: Option<Known>,
    asking: Option<Asking>,
    /// What happened last, or why an order was refused.
    said: Option<(String, Tone)>,
    /// How saving went last.
    pub kept: saves::Kept,
    /// Who else plays in the same world.
    pub others: Others,
}

impl BandPlay {
    pub fn new(at: DVec2, land: Land) -> Self {
        let at = at.round();
        Self {
            band: Band::new((at.x as i32, at.y as i32)),
            land,
            lead: Lead::picked(),
            tempo: Tempo::default(),
            playing: None,
            travelling: false,
            paused: true,
            speed: 0,
            owed: 0.0,
            people_s: 0.0,
            ahead: DVec2::Y,
            known: BTreeMap::new(),
            here: None,
            seen: None,
            asking: None,
            said: None,
            kept: saves::Kept::Yes,
            others: Others::default(),
        }
    }

    pub fn keep(&self) -> Kept {
        Kept {
            band: self.band.clone(),
            journey: self.lead.journey.clone(),
            how: self.lead.how,
            tempo: self.tempo.name().into(),
            playing: self.playing,
            known: self.known.clone(),
            seen: self.seen.clone(),
        }
    }

    /// Goes on with a saved band, paused.
    pub fn go_on_with(kept: Kept, land: Land) -> Self {
        let mut play = Self::new(kept.at(), land);
        play.lead.journey = kept.journey.along(&kept.band.left());
        play.lead.how = kept.how;
        play.tempo = Tempo::named(&kept.tempo).unwrap_or_default();
        play.playing = kept.playing.filter(|_| play.turn_days().is_some());
        (play.band, play.known, play.seen) = (kept.band, kept.known, kept.seen);
        if let Some(known) = &play.seen {
            play.land.see(known.cells());
        }
        play
    }

    /// Has them know nothing of the land but what they see.
    pub fn hide_land(&mut self, known: Known) {
        self.seen = Some(known);
        self.look_round(VILLAGE_SIGHT_M);
    }

    /// What has been seen of the land, if it is not all known.
    pub fn seen(&self) -> Option<&Known> {
        self.seen.as_ref()
    }

    fn knows(&self, at: DVec2) -> bool {
        self.seen.as_ref().is_none_or(|k| k.has_seen(metres(at)))
    }

    /// They see the land from where they are, and go round what turns out to be in the way.
    fn look_round(&mut self, least_m: u32) {
        let Some(known) = &mut self.seen else { return };
        let at = point(self.band.at());
        if known.see(self.band.at(), sight_m(&self.land, at).max(least_m)) == 0 {
            return;
        }
        self.land.see(known.cells());
        self.lead.stir();
        if self.lead.journey.is_empty() {
            return;
        }
        let (journey, barrier) = self.lead.journey.again(&self.land, at);
        self.band.go(journey.legs());
        self.lead.found_again(journey);
        if let Some(b) = barrier {
            self.travelling = false;
            self.said = Some((format!("They can get no further: {}", no_further(b)), Tone::Fair));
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
            (self.paused, self.speed, self.travelling) = (true, 0, false);
            self.lead.stir();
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
        !self.paused && !self.others.has_paused() && self.asking.is_none() && (self.turn_days().is_none() || self.playing.is_some())
    }

    /// Lets days go by at one of the `speeds`: starts a turn, if none is under way.
    pub fn go_on(&mut self, speed: usize) {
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
            self.owed = 0.0;
            self.lead.stir();
        }
    }

    /// Lets `dt` seconds pass.
    pub fn advance(&mut self, dt: f32) {
        self.others.grow_older(dt);
        if !self.is_running() {
            let (lead, led) = self.led();
            lead.think(led);
            return;
        }
        self.lead.stir();
        let by_turns = self.turn_days().is_some();
        let paces: &[f32] = if by_turns { &TURN_PACES } else { &PACES };
        let (days, pace) = if self.playing.as_ref().is_some_and(|t| t.ended) {
            (RUSHES, paces[paces.len() - 1])
        } else {
            let speed = self.others.slower(self.speed);
            (self.speeds()[speed] / DAY_S, paces[speed])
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
        if self.band.parts() % u64::from(PARTS) == 0 {
            self.look_round(0);
        }
        let (lead, led) = self.led();
        lead.walked(led);
    }

    fn led_now(&self) -> Led<'_> {
        Led { party: &self.band, at: self.at(), land: &self.land, turn_days: self.turn_days(), runs: self.is_running(), free: self.asking.is_none() }
    }

    /// The band as things stand, and what the player does with it.
    fn led(&mut self) -> (&mut Lead, Led<'_>) {
        let (at, turn_days, runs) = (self.at(), self.turn_days(), self.is_running());
        (&mut self.lead, Led { party: &self.band, at, land: &self.land, turn_days, runs, free: self.asking.is_none() })
    }

    fn take(&mut self, found: Found) {
        found.journey.send(&mut self.band, found.kept);
        // Those who start anew do so from where the rules have them.
        if found.kept == 0 {
            self.owed = 0.0;
        }
        self.lead.take(found);
        self.said = None;
        self.travelling &= self.band.is_walking();
    }

    fn change(&mut self, change: Change) {
        self.asking = None;
        let (lead, led) = self.led();
        match lead.try_out(led, change) {
            Ok(found) => self.take(found),
            Err(b) => self.said = Some((in_the_way(b).into(), Tone::Poor)),
        }
    }

    fn halt(&mut self) {
        self.band.halt();
        self.lead.halted();
        self.travelling = false;
    }

    /// Goes round rivers from now on, or no longer.
    fn go_by(&mut self, how: How) {
        if let Some(change) = self.lead.go_by(how) {
            self.change(change);
        }
    }

    /// The parcel they are in, if nothing is known of it yet. Answer with `learn`.
    pub fn new_parcel(&mut self, parcel: Option<u32>) -> Option<u32> {
        self.here = parcel;
        parcel.filter(|p| !self.known.contains_key(p))
    }

    pub fn learn(&mut self, parcel: u32, has: Resources) {
        self.known.insert(parcel, has);
        if self.band.parts() > 0 && has != Resources::default() {
            self.travelling = false;
            self.said = Some((format!("They have come to land with {}", land_names(has)), Tone::Good));
        }
    }

    /// See [`Lead::point_at`].
    pub fn point_at(&mut self, pointer: Option<(egui::Pos2, DVec2)>, then: bool, pressed: bool, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        let (lead, led) = self.led();
        lead.point_at(led, pointer, then, pressed, to_screen);
    }

    pub fn can_hold(&self) -> bool {
        self.lead.can_hold()
    }

    pub fn hold(&mut self) {
        self.lead.hold();
    }

    pub fn holds(&self) -> bool {
        self.lead.holds()
    }

    pub fn let_go(&mut self) {
        if let Some(change) = self.lead.let_go() {
            self.change(change);
        }
    }

    /// A click where the pointer is, on the ground at `at`.
    pub fn click(&mut self, at: DVec2, then: bool) {
        if let Some(change) = self.lead.click(at, then) {
            self.change(change);
        }
    }

    pub fn click_away(&mut self) {
        match self.lead.click_away() {
            Away::Change(change) => self.change(change),
            Away::Halt => self.halt(),
            Away::LetBe => self.put_away(),
        }
    }

    /// The camera keeps up with them while days go by.
    pub fn leads(&self) -> bool {
        self.lead.selected && self.is_running() && !self.lead.holds()
    }

    /// How many rivers they have yet to wade, and whether they are in one.
    fn rivers_to_go(&self) -> (usize, bool) {
        let first = self.band.way().next().map(|l| l.to);
        (self.lead.journey.fords().count(), first.is_some_and(|to| self.lead.journey.fords().any(|f| f == to)))
    }

    pub fn put_away(&mut self) {
        if self.asking.take().is_none() {
            self.lead.selected = false;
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
            if self.lead.holds() {
                self.lead.look_away();
            } else {
                self.put_away();
            }
        }
        if i.key_pressed(egui::Key::X) {
            self.halt();
        }
        if i.key_pressed(egui::Key::K) {
            self.go_by(self.lead.how.other());
        }
        if i.key_pressed(egui::Key::F) {
            self.ask();
        }
    }

    /// Stops them, to see what village there would be here.
    fn ask(&mut self) {
        self.halt();
        self.owed = 0.0;
        self.asking = Some(Asking { at: self.at(), answer: None, open: true, ratings: Vec::new() });
    }

    /// Where a village should be tried out. Answer with `tried`.
    pub fn wants_trial(&self) -> Option<DVec2> {
        self.asking.as_ref().filter(|a| a.open).map(|a| a.at)
    }

    /// The land is no longer as it was when the player asked about it: somebody has settled.
    pub fn looks_again(&mut self) {
        if let Some(a) = &mut self.asking {
            a.open = true;
        }
    }

    /// The village there would be, why there can be none, and how one would lie round about.
    pub fn tried(&mut self, spot: Option<Spot>, why_not: Option<NoRoom>, mut ratings: Vec<(DVec2, Lies)>) {
        ratings.retain(|r| self.knows(r.0));
        if let Some(a) = &mut self.asking {
            (a.answer, a.open) = (Some((spot, why_not)), false);
            a.ratings = ratings;
        }
    }

    /// The people, for the renderer.
    pub fn people(&self) -> Vec<Citizen> {
        on_foot(self.at(), self.ahead, self.band.people(), self.band.is_walking(), self.people_s, 7_300)
    }

    /// What each of the others should be told since the last call.
    pub fn words(&mut self) -> Vec<(mesh::PeerId, Word)> {
        let (at, walking, people) = (self.at(), self.band.is_walking(), self.band.people());
        let now = Walkers { at: at.to_array(), ahead: self.ahead.to_array(), people, walking: walking && self.is_running() };
        self.others.words_of_band((self.paused, self.speed), now)
    }

    pub fn overlay(&self, painter: &egui::Painter, pen: Pen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        self.others.overlay(painter, pen, |at| self.knows(at), &to_screen);
        if let Some(a) = &self.asking {
            rated_ground(painter, &a.ratings, &to_screen);
            if let Some((Some(s), why)) = &a.answer {
                plan(painter, s, why.is_none(), &to_screen);
            }
        }
        self.lead.overlay(self.led_now(), "Band", painter, pen, to_screen);
    }

    /// `towns` tells how many towns another player has.
    pub fn show(&mut self, ctx: &egui::Context, pen: Pen, tempo: Tempo, towns: impl Fn(&str) -> usize) -> Asks {
        self.set_tempo(if self.others.count() > 0 { Tempo::RealTime } else { tempo });
        let mut asks = Asks::default();
        egui::Window::new("The time of the band")
            .title_bar(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_TOP, [-12.0, 12.0])
            .show(ctx, |ui| self.clock(ui, pen));
        self.lead.show_pointer(ctx);
        let spacing = ctx.style_of(ctx.theme()).spacing.item_spacing;
        card(ctx, pen, "the band", egui::Align2::LEFT_TOP, egui::vec2(12.0, 12.0), 330.0, |ui| {
            heading(ui, pen, "", "The band", pen.p.ink);
            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.spacing_mut().item_spacing = spacing;
                self.contents(ui, pen, &mut asks);
            });
        });
        self.others.list(ctx, pen, egui::Align2::CENTER_CENTER, egui::Vec2::ZERO, towns);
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
        let food = self.band.food();
        let lasts = food / self.band.people().max(1);
        ui.label(format!("{} people", self.band.people()));
        let tone = if lasts < 5 { Tone::Poor } else { Tone::Plain };
        let kinds: Vec<String> = FOOD.iter().filter(|g| self.band.stock().get(**g) > 0).map(|g| format!("{} {}", self.band.stock().get(*g), food_name(*g))).collect();
        say(ui, format!("Food for {} of walking", days(lasts)), tone).on_hover_text(if kinds.is_empty() { "Nothing left".into() } else { kinds.join(", ") });
        ui.label(format!("{} wood, to build with", self.band.stock().get(Good::Wood)));
        ui.label(match self.here.and_then(|p| self.known.get(&p)).map(|h| land_names(*h)) {
            Some(names) => format!("This land has {names}"),
            None => "Nobody knows this land yet".into(),
        });
        let to_go = what_it_takes(self.turn_days(), &self.lead.journey, &self.lead.foreseen);
        ui.label(match (self.band.is_walking(), self.rivers_to_go().1) {
            (false, _) => "In camp, living off the land".into(),
            (_, true) => format!("Wading a river: {to_go}"),
            _ => format!("On the way: {to_go}"),
        });
        if let Some((text, tone)) = &self.said {
            say(ui, text.clone(), *tone);
        }
        if let Some(why) = self.kept.why_not() {
            say(ui, "This game is not being saved".into(), Tone::Poor).on_hover_text(why);
        }
        if let Some(text) = self.others.holds_up(self.speed).filter(|_| !self.paused) {
            say(ui, text, Tone::Plain);
        }
        ui.separator();
        if let Some(a) = &self.asking {
            match &a.answer {
                None => _ = ui.label("Looking round…"),
                Some((_, Some(why))) => {
                    say(ui, no_room(*why), Tone::Poor);
                    ui.label(if a.ratings.iter().any(|r| r.1 != Lies::Badly) {
                        "Green land nearby has room for a village"
                    } else {
                        "There is no room nearby: go on, and look again further away"
                    });
                }
                Some((spot, None)) => {
                    if let Some(s) = spot {
                        ui.label(s.land());
                    }
                    if ui.button("Found the village here").clicked() && !a.open {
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
            let mut dry = self.lead.how == How::Dry;
            if ui.checkbox(&mut dry, "Keep dry").on_hover_text("Go round rivers where there is a way round (K)").changed() {
                self.go_by(if dry { How::Dry } else { How::Quickest });
            }
        }
        ui.label(egui::RichText::new("Click the ground to send them · Drag the way to go by somewhere else · Shift-click to go on from there · Right-click a place to leave it out · R: find them").weak().small());
        ui.separator();
        // Under the buttons, which stay where they are.
        for text in self.others.news() {
            say(ui, text.into(), Tone::Good);
        }
        let (says, does) = self.others.company.says(self.others.count());
        ui.label(says);
        ui.horizontal(|ui| {
            asks.company = ui.button(does).clicked();
            if let Some(link) = self.others.company.link()
                && ui.button("Copy the link").on_hover_text(link).clicked()
            {
                ui.ctx().copy_text(link.into());
            }
            if !self.others.known.is_empty() && ui.button("Players").on_hover_text("Who plays").clicked() {
                self.others.open = !self.others.open;
            }
            asks.end = ui.button("Main menu").on_hover_text("The game is kept, and you can go on with it from there").clicked();
        });
    }
}

fn food_name(g: Good) -> &'static str {
    match g {
        Good::Fruit => "berries",
        Good::Meat => "meat",
        _ => "grain",
    }
}

/// People on foot, for the renderer: in a loose line on the way, in a ring in camp. They are numbered
/// from `first_id`, and go by the clock `people_s`.
pub fn on_foot(at: DVec2, way: DVec2, n: u32, walking: bool, people_s: f64, first_id: u32) -> Vec<Citizen> {
    let side = way.perp();
    let person = |k: u32| {
        let (pos, ahead) = if walking {
            let row = f64::from(k) - f64::from(n - 1) * 0.5;
            let aside = if k % 2 == 0 { 0.9 } else { -0.7 };
            (at - way * row * APART_M + side * aside, way)
        } else {
            let out = DVec2::from_angle(f64::from(k) * std::f64::consts::TAU / f64::from(n));
            (at + out * CAMP_M, -out)
        };
        Citizen {
            id: first_id + k,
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
            walked: 1.4 * people_s,
            pace: 1.0,
        }
    };
    (0..n).map(person).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walk::{Barrier, tests::land_of};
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
    fn nobody_walks_into_the_sea_or_off_the_map() {
        let w = world_42();
        let (t, from) = (&w.terrain, start(&w));
        let sea = (0..t.flags.len()).find(|i| !t.is_land(*i)).expect("a sea");
        let at = DVec2::new((sea % t.width) as f64 + 0.5, (sea / t.width) as f64 + 0.5) * CELL;
        let mut p = BandPlay::new(from, land_of(&w));
        points(&mut p, at, false, false);
        assert!(p.lead.look.as_ref().is_some_and(|l| l.found.as_ref().is_err_and(|b| *b == Barrier::Water)));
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
        assert!(!p.band.is_walking() && p.lead.journey.is_empty());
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
            let shown = p.lead.look.as_ref().and_then(|l| l.found.as_ref().ok()).map(|f| (f.journey.clone(), f.foreseen.clone()));
            p.click(to, false);
            assert_eq!(Some((p.lead.journey.clone(), p.lead.foreseen.clone())), shown);
            assert!(p.lead.journey.legs().eq(p.band.way().copied()));
        }
        p.lead.selected = false;
        points(&mut p, from + 400.0, false, false);
        assert!(p.lead.look.is_none());
    }

    #[test]
    fn a_turn_ends_by_itself_and_waits_for_the_player() {
        let mut p = on_flat(&[]);
        clicks(&mut p, DVec2::new(3_130.0, 2_020.0), false);
        run(&mut p, 1.0);
        assert_eq!(p.band.parts(), 0, "nothing goes by before the first turn");
        let ends: Vec<DVec2> = p.lead.foreseen.turns.iter().map(|t| t.at).collect();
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
        let shown = p.lead.look.as_ref().and_then(|l| l.found.as_ref().ok()).expect("a way");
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
        assert_eq!(p.lead.journey.stops().collect::<Vec<_>>(), [by, end]);
        assert!(p.lead.journey.legs().eq(p.band.way().copied()));
        // The place can be moved, and left out again.
        let there = DVec2::new(2_300.0, 1_200.0);
        drags(&mut p, by, there);
        assert_eq!(p.lead.journey.stops().collect::<Vec<_>>(), [there, end]);
        points(&mut p, there, false, false);
        p.click_away();
        assert_eq!(p.lead.journey.stops().collect::<Vec<_>>(), [end]);
        // The same in the middle of a turn, for a place further on.
        clicks(&mut p, DVec2::new(3_130.0, 3_000.0), true);
        p.next();
        run(&mut p, 2.0);
        let at = p.at();
        drags(&mut p, DVec2::new(3_130.0, 2_600.0), DVec2::new(3_400.0, 2_600.0));
        assert_eq!((p.at(), p.lead.journey.stops().len()), (at, 3));
        // Leaving out the last of all stops them.
        p.change(Change::Go(end));
        points(&mut p, end, false, false);
        p.click_away();
        assert!(!p.band.is_walking() && p.lead.journey.is_empty() && p.lead.selected);
    }

    #[test]
    fn a_drag_on_the_ground_is_not_an_order() {
        let mut p = on_flat(&[]);
        points(&mut p, DVec2::new(2_000.0, 2_000.0), false, false);
        assert!(!p.can_hold());
        p.hold();
        points(&mut p, DVec2::new(2_400.0, 2_000.0), false, true);
        p.let_go();
        assert!(p.lead.journey.is_empty());
        // Nor is one of the way that cannot be.
        clicks(&mut p, DVec2::new(3_130.0, 2_020.0), false);
        let was = p.lead.journey.clone();
        drags(&mut p, DVec2::new(2_000.0, 2_020.0), DVec2::new(-300.0, 2_000.0));
        assert_eq!(p.lead.journey, was);
        assert!(p.said.is_some());
    }

    #[test]
    fn the_dry_way_is_offered_and_can_be_the_rule() {
        let river = [(2_000.0, -50.0, 8.0), (2_000.0, 2_900.0, 8.0)];
        let mut p = on_flat(&river);
        let end = DVec2::new(3_010.0, 2_040.0);
        clicks(&mut p, end, false);
        run(&mut p, 0.1);
        let o = p.lead.offered(p.led_now()).expect("a way round");
        assert_eq!((p.lead.journey.fords().count(), o.journey.fords().count()), (1, 0));
        assert!(o.foreseen.days > p.lead.foreseen.days);
        let line = o.journey.lines(p.at())[0].clone();
        clicks(&mut p, line[0].lerp(line[1], 0.7), false);
        assert_eq!((p.lead.journey.fords().count(), p.lead.journey.end(), p.lead.how), (0, Some(end), How::Quickest));
        // Now it is the quick way that is offered.
        run(&mut p, 0.1);
        assert_eq!(p.lead.offered(p.led_now()).expect("the quick way").journey.fords().count(), 1);
        p.halt();
        p.go_by(How::Dry);
        clicks(&mut p, end, false);
        assert_eq!(p.lead.journey.fords().count(), 0);
        p.go_by(How::Quickest);
        assert_eq!(p.lead.journey.fords().count(), 1);
        // There is nothing to choose without a river.
        let mut p = on_flat(&[]);
        clicks(&mut p, end, false);
        run(&mut p, 0.1);
        assert!(p.lead.offered(p.led_now()).is_none() && !p.lead.reach.is_empty());
    }

    #[test]
    fn a_place_is_looked_at_again_when_somebody_has_settled() {
        let mut p = BandPlay::new(DVec2::new(500.0, 500.0), crate::walk::tests::land(|_| 0.0, &[]));
        p.ask();
        p.tried(None, Some(NoRoom::Water), Vec::new());
        assert!(p.wants_trial().is_none());
        p.looks_again();
        assert!(p.wants_trial().is_some());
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
        assert!(p.asking.is_none() && p.lead.selected);
    }

    #[test]
    fn a_band_sees_the_land_as_it_comes_to_it() {
        let mut p = BandPlay::new(DVec2::new(500.0, 500.0), crate::walk::tests::land(|_| 0.0, &[]));
        assert!(p.seen().is_none());
        p.hide_land(Known::nothing(40, 40, 100));
        let far = DVec2::new(3_000.0, 600.0);
        assert!(p.knows(DVec2::new(1_500.0, 500.0)) && !p.knows(far));
        p.change(Change::Go(far));
        (0..10 * PARTS).for_each(|_| p.step());
        assert!(p.knows(far) && p.band().is_walking());
        assert_eq!(p.lead.journey.legs().count(), p.band().way().count());
    }

    #[test]
    fn a_band_on_its_way_comes_back_as_it_was() {
        use crate::net::client::WorldSpec;
        use crate::town::save::Save;
        let river = [(2_000.0, 0.0, 12.0), (2_000.0, 4_000.0, 12.0)];
        let mut p = on_flat(&river);
        p.hide_land(Known::nothing(40, 40, 100));
        p.learn(7, Resources::default());
        clicks(&mut p, DVec2::new(3_500.0, 2_020.0), false);
        p.next();
        // Some of the way through a day, and through a turn.
        (0..PARTS + 7).for_each(|_| p.step());
        let world = WorldSpec { preset: "continents".into(), seed: 42, size: 1, players: 4, shape: world::Shape::default() };
        let save = Save::read(&Save::of_band(world, p.keep()).text()).unwrap();
        assert!(save.wild && save.villages().is_empty() && save.day() == 1);
        assert!(save.says().starts_with("a band, "));
        let mut q = BandPlay::go_on_with(save.band().unwrap().clone(), crate::walk::tests::land(|_| 0.0, &river));
        assert!(!q.is_running(), "it waits for the player");
        assert_eq!((q.at(), q.people().len()), (point(p.band.at()), p.people().len()));
        q.next();
        for _ in 0..12 * PARTS {
            p.step();
            q.step();
            assert_eq!((p.band.at(), p.band.way().count()), (q.band.at(), q.lead.journey.legs().count()));
        }
        assert_eq!(p.keep().band, q.keep().band);
        assert_eq!(p.keep().seen, q.keep().seen);
    }
}
