//! Land that nobody has seen, and the scouts who go and look at it (`sim::town::scouts`): what is
//! hidden from the player, where scouts are sent (as a band is, by lead.rs), and what they find.

use std::collections::BTreeMap;

use eframe::egui::{self, Button, ColorImage, Context, TextureHandle, TextureOptions, vec2};
use sim::town::band::{Leg, PARTS};
use sim::town::scouts::{Known, LEAST_PROVISIONS_DAYS, MOST_SIGHT_M, SCOUTS, SIGHT_M, SIGHT_PER_M, ScoutError, ScoutNews, VILLAGE_SIGHT_M};

use super::desk::is_phone;
use super::ledger::{Note, beside, card, heading, many};
use super::*;
use crate::band::on_foot;
use crate::cdlod::Citizen;
use crate::journey::{Change, Journey, point};
use crate::lead::{Away, Lead, Led, days, in_the_way, no_further, what_it_takes};
use crate::resources;
use crate::style::Icon;
use crate::walk::{How, Land};
use crate::world::World;

/// The colour of unseen land on the map in the corner.
const UNSEEN: egui::Color32 = egui::Color32::from_rgb(116, 128, 158);
/// What scouts found is written over the land for so many days.
const TOLD_DAYS: u64 = 24;
/// As near to where they set out (m) a click means home.
const HOME_M: f64 = 90.0;
/// A road that everybody knows shows this much of the land beside it (m).
const ROADSIDE_M: u32 = 500;
/// How high land lies is told by the land so far round it (m).
const ROUND_M: f64 = 1_000.0;

/// What there is to find in a parcel.
pub struct Parcel {
    pub middle: DVec2,
    pub has: Resources,
}

/// The land for people on foot, and what is to be found in it: the renderer's side of the scouts.
pub struct Wilds {
    pub land: Land,
    pub parcels: Vec<Parcel>,
}

impl Wilds {
    pub fn of(world: &World, cell_m: f64, land: Land) -> Self {
        let t = &world.terrain;
        let has = resources::of_all(world);
        let mut sums = vec![(DVec2::ZERO, 0.0); has.len()];
        for (i, p) in t.parcel_id.iter().enumerate() {
            let sum = &mut sums[*p as usize];
            sum.0 += (DVec2::new((i % t.width) as f64, (i / t.width) as f64) + 0.5) * cell_m;
            sum.1 += 1.0;
        }
        let dry = |p: usize| world.manifest.parcels.get(p).is_some_and(|p| !p.water);
        let parcels = (0..has.len()).filter(|p| dry(*p) && sums[*p].1 > 0.0);
        Self { land, parcels: parcels.map(|p| Parcel { middle: sums[p].0 / sums[p].1, has: has[p] }).collect() }
    }
}

/// How far somebody sees who stands here: further from a height.
pub fn sight_m(land: &Land, at: DVec2) -> u32 {
    let round = (0..8).map(|k| land.height_m(at + DVec2::from_angle(f64::from(k) * std::f64::consts::FRAC_PI_4) * ROUND_M));
    let over = (land.height_m(at) - round.sum::<f64>() / 8.0).max(0.0) as u32;
    (SIGHT_M + SIGHT_PER_M * over).min(MOST_SIGHT_M)
}

pub fn metres(at: DVec2) -> (i32, i32) {
    let at = at.round();
    (at.x as i32, at.y as i32)
}

#[derive(Default)]
pub(super) struct Scouting {
    wilds: Option<Wilds>,
    /// Which of its parcels the player knows of.
    told: Vec<bool>,
    /// By the numbers that the rules have for them.
    parties: BTreeMap<u32, Out>,
    /// What was found lately: where, what, and on which day.
    finds: Vec<(DVec2, String, u64)>,
    /// Why an order was refused.
    said: Option<String>,
    /// The unseen land on the map in the corner, and how many cells of the land were seen then.
    veil: Option<(usize, TextureHandle)>,
}

struct Out {
    lead: Lead,
    /// The way they face, which turns with them.
    ahead: DVec2,
    was_at: DVec2,
    /// They have been sent somewhere, and are not there yet.
    sent: bool,
}

impl Out {
    fn at(at: DVec2) -> Self {
        Self { lead: Lead::default(), ahead: DVec2::Y, was_at: at, sent: false }
    }
}

/// A party as it is at this moment, between one day and the next.
struct Now {
    party: Band,
    at: DVec2,
    /// The way they have come since morning.
    come: Vec<Leg>,
    home: DVec2,
    from: usize,
}

impl TownPlay {
    /// Has the player know only the land round the villages that there are, from now on.
    pub fn hide_land(&mut self, known: Known) {
        self.county.hide_land(known);
        for k in 0..self.villages.len() {
            // Of those across the water they have only been told.
            let overseas = self.villages[k].from.is_none() && !self.county.is_players(k);
            self.know_village(k, if overseas { SIGHT_M } else { VILLAGE_SIGHT_M });
        }
    }

    fn know_village(&mut self, k: usize, radius_m: u32) {
        let v = &self.villages[k];
        let road = v.from.iter().flat_map(|f| f.1.iter().copied()).collect::<Vec<_>>();
        let places = std::iter::once((metres(v.hearth), radius_m)).chain(along(&road, f64::from(ROADSIDE_M) * 0.5).into_iter().map(|p| (metres(p), ROADSIDE_M)));
        for (at, radius_m) in places.collect::<Vec<_>>() {
            _ = self.bid(Order::See { at, radius_m });
        }
    }

    /// The land round a village that has just been founded is seen.
    pub(super) fn settle_in(&mut self, k: usize) {
        // (The host says what a guest gets to see.)
        if self.county.is_players(k) && !self.is_guest() {
            self.know_village(k, VILLAGE_SIGHT_M);
            self.map_out();
        }
    }

    /// What has been seen of the land, if it is not all known.
    pub fn known(&self) -> Option<&Known> {
        self.county.known()
    }

    pub(super) fn knows(&self, at: DVec2) -> bool {
        self.known().is_none_or(|k| k.has_seen(metres(at)))
    }

    /// Whether scouts need the land to walk on. Answer with `set_wilds`.
    pub fn wants_wilds(&self) -> bool {
        self.known().is_some() && self.scouting.wilds.is_none()
    }

    pub fn set_wilds(&mut self, wilds: Wilds) {
        self.scouting.wilds = Some(wilds);
        self.map_out();
    }

    /// Scouts find their way by what has been seen, and no more.
    fn map_out(&mut self) {
        let parcels = self.scouting.wilds.iter().flat_map(|w| &w.parcels);
        self.scouting.told = parcels.map(|p| self.knows(p.middle)).collect();
        if let (Some(known), Some(wilds)) = (self.county.known(), &mut self.scouting.wilds) {
            wilds.land.see(known.cells());
        }
    }

    fn now(&self, id: u32) -> Option<Now> {
        self.at_part(id, false)
    }

    /// The same at the end of the part of the day that is going on: from there they can take
    /// another way without a leap.
    fn soon(&self, id: u32) -> Option<Now> {
        self.at_part(id, true)
    }

    fn at_part(&self, id: u32, next: bool) -> Option<Now> {
        let s = self.county.scouts().iter().find(|s| s.id == id)?;
        let part = self.owed.clamp(0.0, 1.0) * PARTS as f32;
        if next {
            let (party, come) = s.party().after(part.ceil() as u32);
            return Some(Now { at: point(party.at()), party, come, home: point(s.home), from: s.from });
        }
        let whole = (part as u32).min(PARTS - 1);
        let (party, come) = s.party().after(whole);
        let mut next = party.clone();
        next.step();
        let at = point(party.at()).lerp(point(next.at()), f64::from(part - whole as f32));
        Some(Now { party, at, come, home: point(s.home), from: s.from })
    }

    /// Does something with what the player tells a party, as things stand.
    fn with_lead<R>(&mut self, id: u32, f: impl FnOnce(&mut Lead, Led) -> R) -> Option<R> {
        self.with_lead_at(id, &self.now(id)?, f)
    }

    fn with_lead_at<R>(&mut self, id: u32, now: &Now, f: impl FnOnce(&mut Lead, Led) -> R) -> Option<R> {
        let (turn_days, runs) = (self.turn_days(), self.is_running());
        let Scouting { wilds, parties, .. } = &mut self.scouting;
        let land = &wilds.as_ref()?.land;
        let out = parties.get_mut(&id)?;
        Some(f(&mut out.lead, Led { party: &now.party, at: now.at, land, turn_days, runs, free: true }))
    }

    fn turn_days(&self) -> Option<u32> {
        self.turns.tempo.speed().map(|s| s.days as u32)
    }

    fn ids(&self) -> Vec<u32> {
        self.county.scouts().iter().map(|s| s.id).collect()
    }

    /// The party that the player has picked.
    pub(super) fn picked_scouts(&self) -> Option<u32> {
        self.scouting.parties.iter().find(|p| p.1.lead.selected).map(|p| *p.0)
    }

    fn pick_scouts(&mut self, id: Option<u32>) {
        for (k, out) in &mut self.scouting.parties {
            out.lead.selected = Some(*k) == id;
            if !out.lead.selected {
                out.lead.look_away();
            }
        }
        self.scouting.said = None;
    }

    /// The party of a village that is out, if there is one.
    fn scouts_of(&self, village: usize) -> Option<u32> {
        self.county.scouts().iter().find(|s| s.from == village).map(|s| s.id)
    }

    /// Whether there are scouts to be sent at all.
    pub(super) fn has_scouts(&self) -> bool {
        self.known().is_some()
    }

    /// Sends scouts out of the village turned to and picks them, or goes to those that are out.
    pub(super) fn send_or_find_scouts(&mut self) {
        self.put_tool_away();
        if let Some(id) = self.scouts_of(self.here) {
            self.pick_scouts(Some(id));
            if let Some(now) = self.now(id) {
                self.go_to_place(now.at);
            }
            return;
        }
        let at = self.villages[self.here].hearth;
        self.want(Order::SendScouts { from: self.here, at: metres(at) });
    }

    /// Scouts have gone out of a village. Whoever sent them has them picked.
    pub(super) fn scouts_left(&mut self, from: usize, mine: bool) {
        let Some(id) = self.scouts_of(from) else { return };
        self.scouting.parties.insert(id, Out::at(self.villages[from].hearth));
        if mine {
            self.pick_scouts(Some(id));
        }
    }

    /// Another player has told a party where to go: they see to its way from now on.
    pub(super) fn led_by_others(&mut self, id: u32) {
        let Some(s) = self.county.scouts().iter().find(|s| s.id == id) else { return };
        let way = s.party().left();
        if let Some(out) = self.scouting.parties.get_mut(&id) {
            out.lead.halted();
            out.lead.journey = Journey::default().along(&way);
            out.sent = false;
        }
    }

    pub(super) fn scouts_led_by_others(&mut self) {
        self.ids().into_iter().for_each(|id| self.led_by_others(id));
    }

    fn lead_party(&mut self, id: u32, way: impl IntoIterator<Item = Leg>, homeward: bool) -> bool {
        self.bid(Order::LeadScouts { id, on: self.today(), way: way.into_iter().collect(), homeward }).is_ok()
    }

    /// What the button for that says of the village turned to, and whether it does anything.
    pub(super) fn scouts_hint(&self) -> (&'static str, String) {
        if let Some(id) = self.scouts_of(self.here) {
            let where_to = self.now(id).map_or(String::new(), |n| format!(" They have food for {}", days(n.party.food() / n.party.people().max(1))));
            return ("Find scouts", format!("Go to the scouts of this town.{where_to}"));
        }
        let about = format!("{SCOUTS} people without a job go and see what land there is");
        ("Send scouts", self.county.can_send_scouts(self.here).err().map_or(about, no_scouts))
    }

    /// A change to where a party goes.
    fn lead_scouts(&mut self, id: u32, change: Change) {
        let Some(now) = self.soon(id) else { return };
        let to_home = |at: DVec2| if at.distance(now.home) < HOME_M { now.home } else { at };
        let change = match change {
            Change::Go(at) | Change::Then(at) => change.at(to_home(at)),
            other => other,
        };
        self.scouting.said = None;
        match self.with_lead_at(id, &now, |lead, led| lead.try_out(led, change)) {
            Some(Ok(found)) => {
                let mut party = now.party;
                found.journey.send(&mut party, found.kept);
                let homeward = found.journey.end() == Some(now.home);
                let way = now.come.into_iter().chain(party.left());
                if self.lead_party(id, way, homeward)
                    && let Some(out) = self.scouting.parties.get_mut(&id) {
                    out.sent = true;
                    out.lead.take(found);
                }
            }
            Some(Err(why)) => self.scouting.said = Some(in_the_way(why).into()),
            None => {}
        }
    }

    /// In the evening, a party sees what lies on its way, and goes round what is in it.
    fn find_way_again(&mut self, id: u32) {
        let Some(s) = self.county.scouts().iter().find(|s| s.id == id) else { return };
        let (at, home, from) = (point(s.party().at()), point(s.home), s.from);
        let (Some(wilds), Some(out)) = (&self.scouting.wilds, self.scouting.parties.get_mut(&id)) else { return };
        if out.lead.journey.is_empty() || !out.sent {
            return;
        }
        let (journey, barrier) = out.lead.journey.again(&wilds.land, at);
        out.sent = !journey.is_empty();
        let homeward = journey.end() == Some(home);
        let way: Vec<Leg> = journey.legs().into_iter().collect();
        out.lead.found_again(journey);
        self.lead_party(id, way, homeward);
        if let Some(b) = barrier {
            self.write(from, format!("The scouts can get no further: {}", no_further(b)), Tone::Fair);
        }
    }

    fn halt_scouts(&mut self, id: u32) {
        let Some(now) = self.soon(id) else { return };
        self.lead_party(id, now.come, false);
        if let Some(out) = self.scouting.parties.get_mut(&id) {
            out.sent = false;
            out.lead.halted();
        }
    }

    /// Everybody who is out has walked for a day, and this came of it.
    pub(super) fn scouts_heard(&mut self, news: Vec<ScoutNews>) {
        if self.known().is_none() {
            return;
        }
        for n in news {
            let id = match n {
                ScoutNews::There { id } | ScoutNews::Hungry { id } | ScoutNews::Home { id, .. } => id,
            };
            let from = self.county.scouts().iter().find(|s| s.id == id).map_or(self.here, |s| s.from);
            match n {
                // (Those who were told to stop are there too.)
                ScoutNews::There { .. } if !self.scouting.parties.get_mut(&id).is_some_and(|o| std::mem::take(&mut o.sent)) => {}
                ScoutNews::There { .. } => self.write(from, "The scouts are where you sent them, and wait".into(), Tone::Good),
                ScoutNews::Hungry { .. } => self.write(from, "The scouts are out of food, and go at half the pace. Where they rest they find some".into(), Tone::Poor),
                ScoutNews::Home { town, .. } => {
                    self.scouting.parties.remove(&id);
                    self.write(town, "The scouts are home".into(), Tone::Good);
                }
            }
        }
        if !self.is_guest() {
            let at = self.county.scouts().iter().map(|s| s.party().at());
            let sees = |land: &Land| at.map(|at| Order::See { at, radius_m: sight_m(land, point(at)) }).collect::<Vec<_>>();
            let orders = self.scouting.wilds.as_ref().map(|w| sees(&w.land)).unwrap_or_default();
            let mut new = false;
            for order in orders {
                new |= self.bid(order).is_ok();
            }
            if new {
                self.see_more();
            }
        }
        for id in self.ids() {
            self.with_lead(id, |lead, led| lead.look_ahead(led));
        }
    }

    /// The host says that the land round a place has been seen: by scouts, if some are there.
    pub(super) fn saw(&mut self, at: (i32, i32)) {
        if self.county.scouts().iter().any(|s| s.party().at() == at) {
            self.see_more();
        } else {
            self.map_out();
        }
    }

    /// More of the land has been seen: tells of what was found there, and has those who are out find
    /// their way by it.
    fn see_more(&mut self) {
        let day = self.today();
        let parcels = self.scouting.wilds.iter().flat_map(|w| &w.parcels);
        let found = parcels.zip(&self.scouting.told).filter(|(p, told)| !**told && self.knows(p.middle));
        let found: Vec<_> = found.map(|(p, _)| (p.middle, resource_names(p.has), day)).filter(|f| !f.1.is_empty()).collect();
        for (_, what, _) in &found {
            self.tell(day, format!("Scouts found land with {what}"), Tone::Good);
        }
        self.scouting.finds.extend(found);
        self.scouting.finds.retain(|f| f.2 + TOLD_DAYS > day);
        self.map_out();
        self.ids().into_iter().for_each(|id| self.find_way_again(id));
    }

    /// Time has passed for those who are out.
    pub(super) fn scouts_go(&mut self, dt: f32) {
        for id in self.ids() {
            let Some(now) = self.now(id) else { continue };
            let runs = self.is_running();
            self.scouting.parties.entry(id).or_insert_with(|| Out::at(now.at));
            self.with_lead(id, |lead, led| if runs { lead.walked(led) } else if lead.selected { lead.think(led) });
            if let Some(out) = self.scouting.parties.get_mut(&id) {
                let moved = (now.at - std::mem::replace(&mut out.was_at, now.at)).normalize_or_zero();
                out.ahead = (out.ahead + moved * f64::from((dt * 6.0).min(1.0))).normalize_or(moved);
            }
        }
    }

    /// The scouts who are out, for the renderer.
    pub fn scouts_seen(&self) -> Vec<Citizen> {
        let seen = |id: u32| {
            let now = self.now(id)?;
            let ahead = self.scouting.parties.get(&id).map_or(DVec2::Y, |o| o.ahead);
            Some(on_foot(now.at, ahead, now.party.people(), now.party.is_walking(), self.people_s, 7_400 + 8 * id))
        };
        self.ids().into_iter().filter_map(seen).flatten().collect()
    }

    /// Where the camera should keep up with the party picked, while days go by.
    pub fn follows(&self) -> Option<DVec2> {
        let id = self.picked_scouts().filter(|_| self.is_running() && !self.holds_scouts())?;
        self.now(id).filter(|n| n.party.is_walking()).map(|n| n.at)
    }

    /// The pointer for the scouts, as [`Lead::point_at`]. True if it is theirs, and not the town's.
    pub fn point_scouts(&mut self, pointer: Option<(egui::Pos2, DVec2)>, then: bool, pressed: bool, to_screen: impl Fn(DVec2) -> egui::Pos2) -> bool {
        let pointer = pointer.filter(|_| self.tool.is_none());
        for id in self.ids() {
            self.with_lead(id, |lead, led| lead.point_at(led, pointer, then, pressed, &to_screen));
        }
        self.picked_scouts().is_some() || self.pointed_scouts().is_some()
    }

    fn pointed_scouts(&self) -> Option<u32> {
        self.scouting.parties.iter().find(|p| p.1.lead.over == crate::lead::Over::Party).map(|p| *p.0)
    }

    pub fn can_hold_scouts(&self) -> bool {
        self.scouting.parties.values().any(|o| o.lead.can_hold())
    }

    pub fn holds_scouts(&self) -> bool {
        self.scouting.parties.values().any(|o| o.lead.holds())
    }

    pub fn hold_scouts(&mut self) {
        self.scouting.parties.values_mut().for_each(|o| o.lead.hold());
    }

    pub fn let_scouts_go(&mut self) {
        for id in self.ids() {
            if let Some(change) = self.scouting.parties.get_mut(&id).and_then(|o| o.lead.let_go()) {
                self.lead_scouts(id, change);
            }
        }
    }

    /// A click, on the ground at `at`. False if it is not for the scouts.
    pub fn click_scouts(&mut self, at: DVec2, then: bool) -> bool {
        if self.tool.is_some() {
            return false;
        }
        if let Some(id) = self.pointed_scouts() {
            let picks = self.picked_scouts() != Some(id);
            self.put_tool_away();
            self.pick_scouts(picks.then_some(id));
            return true;
        }
        let Some(id) = self.picked_scouts() else { return false };
        if let Some(change) = self.scouting.parties.get_mut(&id).and_then(|o| o.lead.click(at, then)) {
            self.lead_scouts(id, change);
        }
        true
    }

    /// The other click, or Esc. False if there are no scouts to put away.
    pub fn click_scouts_away(&mut self) -> bool {
        let Some(id) = self.picked_scouts().filter(|_| self.tool.is_none()) else { return false };
        match self.scouting.parties.get_mut(&id).map(|o| o.lead.click_away()) {
            Some(Away::Change(change)) => self.lead_scouts(id, change),
            Some(Away::Halt) => self.halt_scouts(id),
            _ => self.pick_scouts(None),
        }
        true
    }

    pub(super) fn put_scouts_away(&mut self) -> bool {
        let picked = self.picked_scouts().is_some();
        if self.holds_scouts() {
            self.scouting.parties.values_mut().for_each(|o| o.lead.look_away());
        } else {
            self.pick_scouts(None);
        }
        picked
    }

    /// The scouts with where they go, and what they found.
    pub fn scouts_overlay(&self, painter: &egui::Painter, pen: Pen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        if self.labels {
            for (at, what, day) in &self.scouting.finds {
                if *day + TOLD_DAYS > self.today() {
                    label(painter, pen, to_screen(*at), format!("New: {what}"), Tone::Good);
                }
            }
        }
        let Some(wilds) = &self.scouting.wilds else { return };
        for (id, out) in &self.scouting.parties {
            let Some(now) = self.now(*id) else { continue };
            let led = Led { party: &now.party, at: now.at, land: &wilds.land, turn_days: self.turn_days(), runs: self.is_running(), free: true };
            out.lead.overlay(led, "Scouts", painter, pen, &to_screen);
        }
    }

    /// The party picked: how they are, where they go, and what they can be told. True if it is there.
    pub(super) fn scouts_card(&mut self, ctx: &Context, pen: Pen) -> bool {
        for out in self.scouting.parties.values() {
            out.lead.show_pointer(ctx);
        }
        let Some(id) = self.picked_scouts().filter(|_| !self.cards_wait() && !self.settings) else { return false };
        if is_phone(ctx) && self.open || self.shows_report() {
            return false;
        }
        let (Some(now), Some(out)) = (self.now(id), self.scouting.parties.get(&id)) else { return false };
        let p = pen.p;
        let from = format!("From {}", self.villages[now.from].name);
        let walks = !out.lead.journey.is_empty();
        let homeward = out.lead.journey.end() == Some(now.home);
        let food = now.party.food() / now.party.people().max(1);
        let doing = match (walks, homeward) {
            _ if now.party.is_hungry() => "Out of food: they go at half the pace",
            (true, true) => "On their way home",
            (true, false) => "On their way",
            (false, _) => "They wait, and live off the land",
        };
        let way = walks.then(|| what_it_takes(self.turn_days(), &out.lead.journey, &out.lead.foreseen));
        let mut dry = out.lead.how == How::Dry;
        let said = self.scouting.said.clone();
        let (mut stop, mut home, mut how) = (false, false, None);
        let (corner, gap) = beside(ctx, 26.0);
        card(ctx, pen, "scouts", corner, gap, 340.0, |ui| {
            heading(ui, pen, &from, "Scouts", p.ink);
            pen.space(ui, 6.0);
            pen.words(ui, format!("{doing}."), Face::Bold, 18.0, p.ink);
            if let Some(way) = way {
                pen.words(ui, way, Face::Text, 18.0, p.ink);
            }
            let tone = if food < 5 { Tone::Poor } else { Tone::Plain };
            pen.words(ui, format!("Food for {}", days(food)), Face::Text, 18.0, p.tone(tone));
            if let Some(said) = &said {
                pen.words(ui, format!("{said}."), Face::Text, 18.0, p.tone(Tone::Poor));
            }
            pen.space(ui, 6.0);
            let mut row = pen.bare_row(ui, 38.0);
            let half = row.width() / 2.0 - 4.0;
            let button = |text: &str| Button::new(pen.rich(text, Face::Bold, 18.0));
            stop = row.put_if(walks, 0.0, vec2(half, 34.0), button("Stop")).clicked();
            home = row.put_if(!homeward, half + 8.0, vec2(half, 34.0), button("Go home")).on_hover_text("There they are people of the town again").clicked();
            let mut row = pen.bare_row(ui, 34.0);
            let wide = row.width();
            if row.put(0.0, vec2(wide, 30.0), egui::Checkbox::new(&mut dry, pen.rich("Go round rivers", Face::Text, 17.0))).changed() {
                how = Some(if dry { How::Dry } else { How::Quickest });
            }
            pen.words(ui, "Click the ground to send them, Shift-click to go on from there. Drag the way to go by somewhere else.", Face::Italic, 16.0, p.dim);
            pen.space(ui, 10.0);
        });
        if stop {
            self.halt_scouts(id);
        }
        if home {
            self.lead_scouts(id, Change::Go(now.home));
        }
        if let Some(how) = how
            && let Some(change) = self.scouting.parties.get_mut(&id).and_then(|o| o.lead.go_by(how))
        {
            self.lead_scouts(id, change);
        }
        true
    }

    /// Scouts who have nowhere to go, for the notes of their village.
    pub(super) fn scouts_note(&self) -> Option<Note> {
        let idle = |s: &&sim::town::scouts::Scouts| s.from == self.here && !s.party().is_walking();
        self.county.scouts().iter().find(idle)?;
        Some(Note { tone: Tone::Fair, icon: Icon::Sign, text: "The scouts wait to be told where to go".into(), hint: "Click them, and then the ground".into() })
    }

    /// The unseen land over the map in the corner.
    pub(super) fn veil(&mut self, ctx: &Context) -> Option<egui::TextureId> {
        let Some(known) = self.county.known() else {
            self.scouting.veil = None;
            return None;
        };
        let seen = known.cells().iter().filter(|c| **c).count();
        if self.scouting.veil.as_ref().is_none_or(|v| v.0 != seen) {
            let pixels = known.cells().iter().map(|c| if *c { egui::Color32::TRANSPARENT } else { UNSEEN }).collect();
            let image = ColorImage::new(known.size().map(|n| n as usize), pixels);
            self.scouting.veil = Some((seen, ctx.load_texture("unseen land", image, TextureOptions::NEAREST)));
        }
        self.scouting.veil.as_ref().map(|v| v.1.id())
    }

    /// Where the parties are, for that map.
    pub(super) fn scouts_at(&self) -> Vec<DVec2> {
        self.ids().into_iter().filter_map(|id| Some(self.now(id)?.at)).collect()
    }

    /// Where the parties are going, to be saved.
    pub(super) fn journeys(&self) -> Vec<(u32, Journey)> {
        self.scouting.parties.iter().map(|(id, o)| (*id, o.lead.journey.clone())).collect()
    }

    /// The same of a saved game, which begins again in the morning.
    pub(super) fn go_on_scouting(&mut self, mut journeys: Vec<(u32, Journey)>) {
        for s in self.county.scouts() {
            let mut out = Out::at(point(s.party().at()));
            let was = journeys.iter_mut().find(|j| j.0 == s.id).map(|j| std::mem::take(&mut j.1));
            out.lead.journey = was.unwrap_or_default().along(&s.party().left());
            out.lead.how = out.lead.journey.how();
            out.sent = !out.lead.journey.is_empty();
            self.scouting.parties.insert(s.id, out);
        }
    }
}

pub(super) fn no_scouts(why: ScoutError) -> String {
    match why {
        ScoutError::NothingToFind => "All the land is known".into(),
        ScoutError::UnknownVillage | ScoutError::NotYours => "Only your own towns send scouts for you".into(),
        ScoutError::AlreadyOut => "The scouts of this town are out already".into(),
        ScoutError::TooFewIdle { needs } => format!("That takes {} without a job, and somebody has to stay", many(needs, "person", "people")),
        ScoutError::TooLittleFood { needs } => format!("They take food along: {needs} at the least, for {LEAST_PROVISIONS_DAYS} days"),
    }
}

/// Places on a line, no further from each other than `step`.
fn along(line: &[DVec2], step: f64) -> Vec<DVec2> {
    let on = |ab: &[DVec2]| {
        let n = (ab[0].distance(ab[1]) / step).ceil().max(1.0) as u32;
        let (a, b) = (ab[0], ab[1]);
        (0..=n).map(move |k| a.lerp(b, f64::from(k) / f64::from(n)))
    };
    line.windows(2).flat_map(on).collect()
}

#[cfg(test)]
mod tests {
    use super::super::save::Save;
    use super::super::tests::villages;
    use super::*;
    use crate::walk::tests::land;

    /// A village in the corner of level land of 4 km by 4, of which nothing else is known. There is
    /// iron 2 km off.
    fn play() -> TownPlay {
        let mut p = TownPlay::new(1, villages().0, Resources::default(), |_| 1.0);
        p.set_tempo(Tempo::RealTime);
        p.hide_land(Known::nothing(40, 40, 100));
        assert!(p.wants_wilds());
        p.set_wilds(wilds());
        p
    }

    fn wilds() -> Wilds {
        let parcel = |x: f64, y: f64, r: Resource| Parcel { middle: DVec2::new(x, y), has: Resources::default().and(r) };
        Wilds { land: land(|_| 0.0, &[]), parcels: vec![parcel(100.0, 100.0, Resource::Fish), parcel(2_500.0, 1_000.0, Resource::Iron), parcel(3_500.0, 3_900.0, Resource::Stone)] }
    }

    fn send(p: &mut TownPlay) -> u32 {
        p.send_or_find_scouts();
        assert_eq!(p.refusal, None);
        p.picked_scouts().expect("they are picked")
    }

    fn days_pass(p: &mut TownPlay, n: u32) {
        p.go_on(0);
        for _ in 0..n * 20 {
            p.advance(REAL_DAY_S / 20.0);
        }
    }

    /// The pointer at a place, on a screen where a point is ten metres.
    fn click(p: &mut TownPlay, at: DVec2) -> bool {
        let to_screen = |p: DVec2| egui::pos2(p.x as f32 / 10.0, p.y as f32 / 10.0);
        p.point_scouts(Some((to_screen(at), at)), false, false, to_screen);
        p.click_scouts(at, false)
    }

    #[test]
    fn scouts_go_where_the_player_clicks_and_uncover_the_land() {
        let mut p = play();
        let far = DVec2::new(2_400.0, 900.0);
        assert!(p.knows(DVec2::new(900.0, 900.0)) && !p.knows(far));
        let people = p.town().population();
        send(&mut p);
        assert_eq!(p.town().population(), people - SCOUTS);
        assert_eq!(p.scouts_seen().len(), SCOUTS as usize);
        assert!(click(&mut p, far));
        days_pass(&mut p, 6);
        assert!(p.knows(far) && !p.knows(DVec2::new(3_900.0, 3_900.0)));
        let told: Vec<&str> = p.log.iter().map(|t| t.text.as_str()).collect();
        assert!(told.contains(&"Scouts found land with iron"), "{told:?}");
        assert!(told.iter().any(|t| t.contains("wait")) && !told.iter().any(|t| t.contains("stone") || t.contains("fish")), "{told:?}");
        assert!(p.scouts_note().is_some());
    }

    #[test]
    fn orders_on_the_way_do_not_move_them() {
        let mut p = play();
        let id = send(&mut p);
        click(&mut p, DVec2::new(2_400.0, 900.0));
        p.go_on(0);
        for k in 0..25 {
            let was = p.now(id).unwrap().at;
            p.advance(REAL_DAY_S * 0.13);
            let at = p.now(id).unwrap().at;
            assert!(at.distance(was) < 90.0, "a leap from {was} to {at}");
            let to = DVec2::new(2_000.0 - f64::from(k) * 30.0, 500.0 + f64::from(k) * 60.0);
            p.lead_scouts(id, if k % 3 == 0 { Change::Then(to) } else { Change::Go(to) });
            assert!(p.now(id).unwrap().at.distance(at) < 2.0);
            let (now, out) = (p.now(id).unwrap(), &p.scouting.parties[&id]);
            let more = now.party.way().count() - out.lead.journey.legs().count();
            assert!(more <= 1, "at {k}: the part of the day that is going on, and no more");
        }
        p.halt_scouts(id);
        let at = p.now(id).unwrap().at;
        days_pass(&mut p, 2);
        assert!(p.now(id).unwrap().at.distance(at) < 2.0);
    }

    #[test]
    fn scouts_come_home_when_they_are_told() {
        let mut p = play();
        let people = p.town().population();
        let id = send(&mut p);
        click(&mut p, DVec2::new(1_500.0, 300.0));
        days_pass(&mut p, 2);
        p.lead_scouts(id, Change::Go(DVec2::new(40.0, 30.0)));
        days_pass(&mut p, 4);
        assert!(p.county.scouts().is_empty() && p.picked_scouts().is_none() && p.scouts_seen().is_empty());
        assert!(p.town().population() >= people);
    }

    #[test]
    fn a_saved_game_has_its_scouts_and_what_they_have_seen() {
        let mut p = play();
        let id = send(&mut p);
        click(&mut p, DVec2::new(2_400.0, 900.0));
        p.lead_scouts(id, Change::Then(DVec2::new(2_400.0, 2_400.0)));
        days_pass(&mut p, 1);
        p.advance(REAL_DAY_S * 0.4);
        let world = serde_json::from_str(r#"{"preset":"continents","seed":1,"size":1,"players":4}"#).unwrap();
        let text = p.save(world, false, |_| None).text();
        let laid = vec![(villages().0, Vec::new(), Climate::default())];
        let mut q = TownPlay::go_on_with(Save::read(&text).unwrap(), laid, |_| 1.0).unwrap();
        assert_eq!(q.known(), p.known());
        assert!(q.wants_wilds());
        q.set_wilds(wilds());
        let journey = &q.scouting.parties[&id].lead.journey;
        assert_eq!(journey.stops().collect::<Vec<_>>(), [DVec2::new(2_400.0, 900.0), DVec2::new(2_400.0, 2_400.0)]);
        assert_eq!(journey.legs().count(), q.now(id).unwrap().party.way().count());
    }

    #[test]
    fn without_unseen_land_there_are_no_scouts() {
        let mut p = TownPlay::new(1, villages().0, Resources::default(), |_| 1.0);
        assert!(!p.has_scouts() && !p.wants_wilds() && p.knows(DVec2::new(9e9, 0.0)));
        p.send_or_find_scouts();
        assert!(p.refusal.is_some() && p.scouts_seen().is_empty());
    }

    #[test]
    fn from_a_height_they_see_further() {
        let hill = land(|p| (300.0 - p.distance(DVec2::new(2_000.0, 2_000.0)) * 0.3).max(0.0), &[]);
        let (top, foot) = (sight_m(&hill, DVec2::new(2_000.0, 2_000.0)), sight_m(&hill, DVec2::new(3_800.0, 3_800.0)));
        assert_eq!(foot, SIGHT_M);
        assert!(top > 2 * foot && top <= MOST_SIGHT_M, "{top}");
    }

    #[test]
    fn they_stop_at_what_nobody_knew_was_there() {
        let mut p = play();
        // Cliffs all along the middle.
        p.scouting.wilds = None;
        p.set_wilds(Wilds { land: land(|p| if p.x < 2_000.0 { 0.0 } else { 900.0 }, &[]), parcels: Vec::new() });
        let id = send(&mut p);
        assert!(click(&mut p, DVec2::new(3_500.0, 900.0)));
        assert!(p.scouting.said.is_none() && p.county.scouts()[0].party().is_walking());
        days_pass(&mut p, 9);
        assert!(p.log.iter().any(|t| t.text.contains("no further: cliffs")), "{:?}", p.log.iter().map(|t| &t.text).collect::<Vec<_>>());
        assert!(p.now(id).unwrap().at.x < 2_000.0 && !p.county.scouts()[0].party().is_walking());
    }
}
