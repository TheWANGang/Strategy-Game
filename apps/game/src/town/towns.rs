//! Several towns at once: the ledger open at all of them, and the settlers whom mayors send to
//! found more (`sim::town::settlers`). The rules say who wants to go and when; a place for them is
//! looked for here, a little each frame, with nothing shown of it until there is one.

use eframe::egui::{Align2, Button, Response, Sense, Ui, vec2};
use sim::town::YEAR_DAYS;
use sim::town::hall::{Aim, Duty};
use sim::town::settlers::{Party, REFUSED_DAYS};

use super::hall::{aim_looks, lower_first, title_name};
use super::desk::is_phone;
use super::ledger::{beside, card, heading, is_hard, many};
use super::*;
use crate::style::{Icon, Part};

/// How high the row of a town is.
const TOWN: f32 = 52.0;
const WIDE: f32 = 360.0;

/// The search for a place for a mayor's settlers.
pub(super) struct Scout {
    town: usize,
    /// The neighbour's village it looks from, if there was nowhere to go from the town itself.
    past: Option<usize>,
    left: Option<Vec<(u32, DVec2)>>,
    /// In the order they were found, which the renderer knows them by.
    places: Vec<Spot>,
    /// The best of them, once all have been seen.
    best: Option<usize>,
}

impl Scout {
    fn new(town: usize) -> Self {
        Self { town, past: None, left: None, places: Vec::new(), best: None }
    }

    pub(super) fn next_parcel(&self) -> Option<(u32, DVec2)> {
        self.left.as_ref()?.last().copied()
    }

    pub(super) fn looks_from(&self) -> usize {
        self.past.unwrap_or(self.town)
    }

    pub(super) fn add(&mut self, spot: Spot) {
        self.places.push(spot);
    }
}

impl TownPlay {
    /// The villages that are the player's, by number.
    pub(super) fn our_numbers(&self) -> Vec<usize> {
        (0..self.villages.len()).filter(|k| self.county.is_players(*k)).collect()
    }

    /// Whether the ledger is open at all towns, or on a computer, the camera is far from any.
    pub(super) fn is_at_all(&self) -> bool {
        self.all && self.ours().count() > 1
    }

    pub(super) fn turn_to_all(&mut self) {
        if self.ours().count() > 1 {
            self.put_tool_away();
            self.all = true;
        }
    }

    /// The settlement whose neighbouring parcels should be looked at for a mayor's settlers.
    /// Answer with `scout_in`. Whatever the player looks for themselves comes first, as the
    /// renderer keeps the places of one search only.
    pub fn scout_wants_parcels(&mut self) -> Option<usize> {
        if self.tool == Some(Tool::Found) || self.is_guest() {
            self.scout = None;
            return None;
        }
        let party = |k: &usize| self.county.towns[*k].party();
        if self.scout.as_ref().is_none_or(|s| party(&s.town).is_none()) {
            let ours = self.our_numbers();
            let due = ours.iter().copied().filter(|k| party(k).is_some_and(|p| p.goes().is_some())).min_by_key(|k| party(k).and_then(Party::goes));
            self.scout = due.or_else(|| self.county.looking()).map(Scout::new);
        }
        let s = self.scout.as_ref().filter(|s| s.left.is_none())?;
        Some(self.villages[s.looks_from()].settlement)
    }

    pub fn scout_in(&mut self, parcels: Vec<(u32, DVec2)>) {
        if let Some(s) = &mut self.scout {
            s.left = Some(parcels);
        }
        self.scout_on();
    }

    pub(super) fn scout_parcel_done(&mut self) {
        if let Some(left) = self.scout.as_mut().and_then(|s| s.left.as_mut()) {
            left.pop();
        }
        self.scout_on();
    }

    /// Once every parcel has been seen, tells the rules whether there is a place, or goes on from the
    /// neighbour next to the town.
    fn scout_on(&mut self) {
        let Some(s) = self.scout.as_ref().filter(|s| s.best.is_none() && s.left.as_ref().is_some_and(Vec::is_empty)) else { return };
        let town = s.town;
        let worth = |s: &Spot| {
            let has = if s.has_shore() { s.has } else { s.has.without(Resource::Fish) };
            let road = s.place.road_m.unwrap_or(f64::MAX).min(1e6) as u32;
            self.county.likes(has, s.place.plan.plots.len() as u32, road)
        };
        let best = (0..s.places.len()).max_by_key(|k| (worth(&s.places[*k]), std::cmp::Reverse(*k)));
        let next = self.past_neighbour(town).filter(|_| s.past.is_none());
        match (best, next) {
            (Some(best), _) => {
                let first = self.county.towns[town].party().is_some_and(|p| p.goes().is_none());
                let place = s.places[best].name();
                self.scout = self.scout.take().map(|s| Scout { best: Some(best), ..s });
                _ = self.bid(Order::PlaceSettlers { town, found: true });
                if first {
                    let text = format!("{} would found a village, as there are no plots left. {place}", self.keepers_name(town));
                    self.write(town, text, Tone::Good);
                }
            }
            (None, Some(past)) => self.scout = Some(Scout { past: Some(past), ..Scout::new(town) }),
            (None, None) => {
                _ = self.bid(Order::PlaceSettlers { town, found: false });
                self.scout = None;
            }
        }
    }

    /// The place that settlers set off for now, and the town they leave.
    pub(super) fn settlers_leave(&mut self) -> Option<(usize, Option<usize>, usize)> {
        let s = self.scout.as_ref()?;
        let place = s.best.filter(|_| self.county.sets_off(s.town))?;
        let out = (s.town, s.past, place);
        self.scout = None;
        Some(out)
    }

    /// The settlers who have a place to go: from which town, where to, and in how many days.
    fn settlers(&self) -> Option<(usize, &Spot, u32)> {
        let s = self.scout.as_ref()?;
        let t = &self.county.towns[s.town];
        let days = t.party()?.goes()?.saturating_sub(t.tick);
        Some((s.town, &s.places[s.best?], days as u32))
    }

    /// When they go, or what they wait for.
    fn when_they_go(&self, town: usize, days: u32) -> String {
        let waits = match self.county.towns[town].can_send_settlers() {
            Ok(()) if days == 0 => return "They go today".into(),
            Ok(()) => return format!("They go in {}", many(days, "day", "days")),
            Err(FoundError::NotEnough { good, needs }) => format!("there {} {needs} {} here", if needs == 1 { "is" } else { "are" }, good_name(good).to_lowercase()),
            Err(FoundError::TooFewPeople { needs }) => format!("{needs} people live here"),
            Err(why) => cannot_found(why).to_lowercase(),
        };
        if days == 0 { format!("They wait until {waits}") } else { format!("They go in {}, once {waits}", many(days, "day", "days")) }
    }

    /// Where the settlers are bound for, on the map.
    pub(super) fn settlers_mark(&self, painter: &egui::Painter, pen: Pen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        let Some((town, spot, days)) = self.settlers() else { return };
        let text = format!("Settlers from {}, in {}", self.villages[town].name, many(days, "day", "days"));
        let text = if days == 0 { format!("Settlers from {}", self.villages[town].name) } else { text };
        label(painter, pen, to_screen(spot.place.hearth), text, Tone::Good);
    }

    /// Asks the player about the settlers, in the corner where the card of a tool or a building is
    /// when there is none.
    pub(super) fn settlers_card(&mut self, ctx: &egui::Context, pen: Pen) {
        let room = ctx.content_rect().size();
        let hidden = self.tool.is_some() || self.picked.is_some() || self.cards_wait() || self.settings || self.shows_ambitions() || self.shows_loyalty(ctx) || self.shows_court(ctx);
        if hidden || is_phone(ctx) && self.open || !is_phone(ctx) && self.over_land().is_some() {
            return;
        }
        let Some((town, spot, days)) = self.settlers() else { return };
        let mut pen = pen;
        pen.k = pen.k.max(((room.x - 20.0) / WIDE).min(room.y / 620.0).min(0.8));
        let p = pen.p;
        let name = &self.villages[town].name;
        let mayor = self.keepers_name(town);
        let road = spot.place.road_m.map_or(String::new(), |m| format!(", {:.1} km by road", m / 1000.0));
        let what = format!("There are no plots left. {mayor} would send {FIRST_PEOPLE} people to found a village next door, and one of them will look after it.");
        let place = format!("{}: {} plots and {} fields{road}.", spot.name(), spot.place.plan.plots.len(), spot.place.plan.fields.len());
        let when = self.when_they_go(town, days);
        let mut go = None;
        let (corner, gap) = beside(ctx, 26.0);
        card(ctx, pen, "settlers", corner, gap, WIDE, |ui| {
            heading(ui, pen, &format!("From {name}"), "Settlers", p.ink);
            pen.space(ui, 6.0);
            pen.words(ui, what, Face::Text, 18.0, p.ink);
            pen.words(ui, place, Face::Text, 18.0, p.ink);
            pen.words(ui, format!("{when}."), Face::Bold, 18.0, p.ink);
            pen.space(ui, 6.0);
            go = send_or_not(ui, pen, days);
            pen.space(ui, 12.0);
        });
        if let Some(go) = go {
            self.order_in(town, Command::SendSettlers { go });
        }
    }

    /// The same on the page of the hall.
    pub(super) fn settlers_on_page(&self, ui: &mut Ui, pen: Pen, town: usize) -> Option<Command> {
        let p = pen.p;
        let t = &self.county.towns[town];
        t.party()?;
        let Some((_, spot, days)) = self.settlers().filter(|s| s.0 == town) else {
            pen.words(ui, "There are no plots left, and they are looking for a place next door for a new village.", Face::Text, 18.0, p.ink);
            pen.space(ui, 6.0);
            return None;
        };
        pen.words(ui, format!("They would found a village next door: {}.", lower_first(&spot.name())), Face::Text, 18.0, p.ink);
        pen.words(ui, format!("{}.", self.when_they_go(town, days)), Face::Italic, 17.0, p.dim);
        let go = send_or_not(ui, pen, days);
        pen.space(ui, 6.0);
        go.map(|go| Command::SendSettlers { go })
    }

    /// Who looks after a town, in a few words.
    fn kept_by(&self, town: usize) -> String {
        let t = &self.county.towns[town];
        match (self.title_of(town), t.leader()) {
            (Some(title), _) => format!("{} {}", title_name(title), self.keepers_name(town)),
            (None, Some(_)) => format!("{} leads the settlers", self.keepers_name(town)),
            (None, None) if t.hall().is_some() => "Nobody keeps the hall".into(),
            (None, None) => "You look after it".into(),
        }
    }

    /// The row of a town: its name, which can be clicked, a line under it, and numbers at `ends`.
    fn town_row(&self, ui: &mut Ui, pen: Pen, town: usize, under: &str, ends: &[f32], numbers: &[(String, Tone, &str)]) -> bool {
        let p = pen.p;
        let t = &self.county.towns[town];
        let mut row = pen.row(ui, TOWN);
        let colour = if is_hard(t) { p.tone(Tone::Poor) } else { p.ink };
        let painter = row.ui.painter().clone();
        let left = |y: f32| egui::pos2(row.at(0.0).x, row.rect.top() + y * pen.k);
        let name = pen.text(&painter, left(17.0), Align2::LEFT_CENTER, &self.villages[town].name, Face::Bold, 20.0, colour);
        let line = pen.text(&painter, left(38.0), Align2::LEFT_CENTER, under, Face::Italic, 16.0, p.dim);
        for (x, (text, tone, hint)) in ends.iter().zip(numbers) {
            row.right(*x, text, Face::Text, 19.0, p.tone(*tone)).on_hover_text(*hint);
        }
        let hint = if is_hard(t) { "Life is too hard there. Click to turn to it" } else { "Click to turn to it" };
        row.hint_at(name.union(line)).on_hover_text(hint).interact(egui::Sense::click()).clicked()
    }

    fn heads(ui: &mut Ui, pen: Pen, ends: &[f32], heads: &[&str]) {
        let mut row = pen.bare_row(ui, 22.0);
        for (x, head) in ends.iter().zip(heads) {
            row.right(*x, head, Face::Italic, 16.0, pen.p.dim);
        }
    }

    /// A page with a row for each town.
    pub(super) fn page_of_all(&mut self, ui: &mut Ui, pen: Pen, page: Page) {
        let towns = self.our_numbers();
        let end = ui.available_width() / pen.k - crate::style::LEFT - crate::style::RIGHT;
        let mut to = None;
        // The desktop has a button for it beside the clock.
        if is_phone(ui.ctx()) && page != Page::Hall {
            self.realm_button(ui, pen);
        }
        match page {
            Page::People => {
                pen.band(ui, "Of the people", Part::People);
                let ends = [end - 193.0, end - 136.0, end - 70.0, end];
                Self::heads(ui, pen, &ends, &["people", "beds", "happy", "loyal"]);
                for k in towns {
                    let t = &self.county.towns[k];
                    let (people, beds, happy) = (t.population(), t.beds(), t.happiness());
                    let numbers = [
                        (people.to_string(), Tone::Plain, "Who live there"),
                        (beds.to_string(), if beds < people { Tone::Poor } else { Tone::Plain }, "Beds in finished houses"),
                        (format!("{}%", happy.get() / 10), mood_name(Mood::at(happy)).1, "How happy they are"),
                        self.loyalty_said(k),
                    ];
                    if self.town_row(ui, pen, k, &self.kept_by(k), &ends, &numbers) {
                        to = Some(k);
                    }
                }
            }
            Page::Work => {
                pen.band(ui, "Of goods and work", Part::Goods);
                let ends = [end - 220.0, end - 142.0, end - 84.0, end];
                Self::heads(ui, pen, &ends, &["food", "wood", "idle", "posts free"]);
                for k in towns {
                    let t = &self.county.towns[k];
                    let numbers = [
                        lasts(t, &Good::FOOD, "How long the food in store lasts"),
                        lasts(t, &[Good::Wood], "How long the wood in store lasts"),
                        (t.idle().to_string(), Tone::Plain, "People without a job"),
                        (Job::ALL.map(|j| t.posts(j).saturating_sub(t.workers(j))).iter().sum::<u32>().to_string(), Tone::Plain, "Posts that nobody has taken"),
                    ];
                    let under = self.next_said(k, Duty::Work).unwrap_or_else(|| self.kept_by(k));
                    if self.town_row(ui, pen, k, &under, &ends, &numbers) {
                        to = Some(k);
                    }
                }
            }
            Page::Building => {
                pen.band(ui, "Of building", Part::Building);
                let ends = [end - 100.0, end];
                Self::heads(ui, pen, &ends, &["going up", "plots free"]);
                for k in towns {
                    let t = &self.county.towns[k];
                    let sites = t.buildings.iter().filter(|(_, b)| t.is_going_up(b)).count();
                    let free = t.plots.iter().filter(|(_, p)| p.ground == Ground::Village && t.is_open(p) && t.building_on(p.id).is_none()).count();
                    let numbers = [
                        (sites.to_string(), Tone::Plain, "Buildings that are not finished"),
                        (free.to_string(), if free == 0 { Tone::Fair } else { Tone::Plain }, "Plots by a street that nothing stands on"),
                    ];
                    let under = self.next_said(k, Duty::Building).unwrap_or_else(|| self.kept_by(k));
                    if self.town_row(ui, pen, k, &under, &ends, &numbers) {
                        to = Some(k);
                    }
                }
            }
            Page::Merchants => {
                pen.band(ui, "Of trade", Part::Merchants);
                let ends = [end];
                Self::heads(ui, pen, &ends, &["trading post"]);
                for k in towns {
                    let trades = self.county.trades(k);
                    let post = if trades { "yes" } else { "none" };
                    let numbers = [(post.to_string(), if trades { Tone::Plain } else { Tone::Fair }, "A village with one can send goods to the others")];
                    let under = self.next_said(k, Duty::Merchants).unwrap_or_else(|| self.kept_by(k));
                    if self.town_row(ui, pen, k, &under, &ends, &numbers) {
                        to = Some(k);
                    }
                }
                pen.space(ui, 12.0);
                self.trade(ui, pen);
            }
            Page::Hall => to = self.aims(ui, pen, &towns),
            Page::Stores | Page::Chronicle | Page::Realm => {}
        }
        if let Some(k) = to {
            self.go_to(k);
        }
    }

    /// What each mayor or keeper should work towards.
    fn aims(&mut self, ui: &mut Ui, pen: Pen, towns: &[usize]) -> Option<usize> {
        let (mut to, mut order) = (None, None);
        self.realm(ui, pen);
        self.decrees(ui, pen);
        pen.band(ui, "What each should work towards", Part::Hall)
            .on_hover_text("It counts on every page they look after, along with what they are like. People are kept warm and fed first");
        for k in towns {
            if self.town_row(ui, pen, *k, &self.kept_by(*k), &[], &[]) {
                to = Some(*k);
            }
            self.governor_of(ui, pen, *k);
            let t = &self.county.towns[*k];
            let Some(h) = t.hall().filter(|h| h.keeper().is_some()) else {
                let text = match (t.hall(), t.leader()) {
                    (Some(_), _) => "Some there would keep the hall: turn to it to choose.",
                    (None, Some(_)) => "They put up a guild hall first, and look after everything from then on.",
                    (None, None) => "It has no guild hall.",
                };
                pen.words(ui, text, Face::Text, 17.0, pen.p.ink);
                pen.space(ui, 8.0);
                continue;
            };
            let mut row = pen.bare_row(ui, 46.0);
            let each = (row.width() - 24.0) / 4.0;
            for (n, aim) in Aim::ALL.into_iter().enumerate() {
                let (icon, name, _) = aim_looks(aim);
                let word = name.split(' ').next_back().unwrap_or(name);
                let word = if aim == Aim::Happiness { "Happy".to_string() } else { upper_first(word) };
                let on = h.aim() == Some(aim);
                let button = |ui: &mut Ui| small_plaque(ui, pen, icon, &word, on);
                if row.put(n as f32 * (each + 8.0), vec2(each, 38.0), button).on_hover_text(name).clicked() {
                    order = Some((*k, Command::Guide { aim: (!on).then_some(aim) }));
                }
            }
            pen.space(ui, 4.0);
            if let Some(c) = self.settlers_on_page(ui, pen, *k) {
                order = Some((*k, c));
            }
        }
        pen.words(ui, "Click an aim again to leave it to them.", Face::Italic, 17.0, pen.p.dim);
        if let Some((k, c)) = order {
            self.order_in(k, c);
        }
        to
    }

    /// What a keeper means to do next on a page, in a line.
    fn next_said(&self, town: usize, duty: Duty) -> Option<String> {
        let plan = self.county.towns[town].hall()?.plan(duty)?;
        Some(format!("Next: {}", lower_first(&self.told(plan.order))))
    }
}

/// Two buttons: true to have them go now, false to have them stay.
fn send_or_not(ui: &mut Ui, pen: Pen, days: u32) -> Option<bool> {
    let mut row = pen.bare_row(ui, 40.0);
    let half = (row.width() - 10.0) / 2.0;
    let button = |text: &str| Button::new(pen.rich(text, Face::Text, 18.0));
    let go = row.put_if(days > 0, 0.0, vec2(half, 34.0), button("Go now")).on_hover_text("They go as soon as there is all they need").clicked();
    let hint = format!("Nobody goes, and they do not ask again for {REFUSED_DAYS} days");
    let stay = row.put(half + 10.0, vec2(half, 34.0), button("Stay here")).on_hover_text(hint).clicked();
    if stay { Some(false) } else { go.then_some(true) }
}

pub(super) fn small_plaque(ui: &mut Ui, pen: Pen, icon: Icon, name: &str, on: bool) -> Response {
    let (k, p) = (pen.k, pen.p);
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
    let (fill, ink) = match (on, response.hovered()) {
        (true, _) => (p.chosen.fill, p.chosen.text),
        (_, true) => (p.note.fill, p.note.text),
        _ => (p.button, p.ink),
    };
    ui.painter().rect(rect, 0.0, fill, egui::Stroke::new((p.width / 2.0).max(1.0), p.line), egui::StrokeKind::Inside);
    let side = 26.0 * k;
    let at = egui::Rect::from_min_size(egui::pos2(rect.left() + 6.0 * k, rect.center().y - side / 2.0), vec2(side, side));
    pen.icon(ui.painter(), at, icon);
    pen.text(ui.painter(), egui::pos2(at.right() + 5.0 * k, rect.center().y), Align2::LEFT_CENTER, name, Face::Text, 17.0, ink);
    response
}

/// How long some goods taken together last, as things are and with the seasons to come. What is
/// still there in two years is enough.
fn lasts<'a>(t: &Town, goods: &[Good], hint: &'a str) -> (String, Tone, &'a str) {
    let has: u32 = goods.iter().map(|g| t.stock().get(*g)).sum();
    let (text, tone) = match t.lasts(goods, 2 * YEAR_DAYS as u32) {
        None if has == 0 => ("none".into(), Tone::Poor),
        None => ("enough".into(), Tone::Plain),
        Some(days) => (many(days, "day", "days"), if days < 15 { Tone::Poor } else if days < 60 { Tone::Fair } else { Tone::Plain }),
    };
    (text, tone, hint)
}

pub(super) fn upper_first(text: &str) -> String {
    let mut all = text.chars();
    all.next().map_or(String::new(), |c| c.to_uppercase().chain(all).collect())
}
