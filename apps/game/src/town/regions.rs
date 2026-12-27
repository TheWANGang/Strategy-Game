//! The regions of a kingdom (`sim::town::region`) and the hall of its capital (`sim::town::palace`)
//! on the screen of the realm ([`super::realm`]), and what is told of them.

use eframe::egui::{Button, Rect, Ui, vec2};
use sim::town::palace::PalaceError;
use sim::town::region::{BASKET_FEEDS, BASKET_FORGES, Calling, Cause, FORGE_FEEDS, FORGE_FORGES, MARKET_DUES, MARKET_MAKES, TAKES_DAYS, HOME_DUES, MOVE_CALMS, REGION_AGAIN_DAYS, RegionError, Rule, Stir, VISIT_CALMS};

use super::ledger::{Note, many, plaque};
use super::realm::{Moment, choose, grade_name, name_field, point};
use super::towns::small_plaque;
use super::*;
use crate::style::{Icon, Part};

/// How many causes of unrest are told.
const MOST_TOLD: usize = 4;

fn rule_look(r: Rule) -> (&'static str, Icon, String) {
    match r {
        Rule::Close => ("Closely", Icon::Hall, "Your own people see to everything. It is harder to rise, but every town there likes you less".into()),
        Rule::Shared => ("Shared", Icon::Connection, "Its governor rules it in your name".into()),
        Rule::Home => ("Home rule", Icon::Loyalty, format!("It rules itself. Its towns like you for it, but pay {HOME_DUES}% of their dues, and if it rises even the loyal ones go")),
    }
}

/// What a region can do for the realm.
fn calling_look(c: Option<Calling>) -> (&'static str, Icon, String) {
    match c {
        None => ("As it is", Icon::Shelter, "It makes a little of everything".into()),
        Some(Calling::Breadbasket) => ("Food", Icon::Grain, format!("The breadbasket of your realm: {}% more food and drink, and {}% less of what is dug, forged and crafted", BASKET_FEEDS - 100, 100 - BASKET_FORGES)),
        Some(Calling::Forge) => ("Forge", Icon::Iron, format!("The forge of your realm: {}% more stone, iron, tools and crafts, and {}% less food and drink", FORGE_FORGES - 100, 100 - FORGE_FEEDS)),
        Some(Calling::Market) => ("Market", Icon::Coin, format!("The market of your realm: it pays {}% more dues, and makes {}% less of everything but wood", MARKET_DUES - 100, 100 - MARKET_MAKES)),
    }
}

pub(super) const fn calling_name(c: Calling) -> &'static str {
    match c {
        Calling::Breadbasket => "breadbasket",
        Calling::Forge => "forge",
        Calling::Market => "market",
    }
}

/// What makes a region restless, or calms it.
const fn cause_says(c: Cause, more: bool) -> &'static str {
    match (c, more) {
        (Cause::Loyalty, true) => "Its towns are not loyal enough",
        (Cause::Loyalty, false) => "Its towns are loyal",
        (Cause::Size, _) => "Many of your people live there",
        (Cause::Distance, _) => "It is far from your capital",
        (Cause::Rule, true) => "It is used to ruling itself",
        (Cause::Rule, false) => "You rule it closely",
        (Cause::Governor, _) => "Its governor bears you a grudge",
        (Cause::Laws, _) => "It keeps its own customs",
        (Cause::Calling, _) => "It knows how much you need it",
        (Cause::Court, _) => "Your capital has a great hall",
        (Cause::Rising, _) => "Another region has risen",
        (Cause::Time, _) => "People forget, given time",
    }
}

/// "Ashby, Elmsford and Hartwell".
pub(super) fn all_of(names: &[&str]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => names.concat(),
    }
}

/// How restless, in a word.
fn unrest_name(r: &sim::town::region::Region) -> (&'static str, Tone) {
    match r.unrest.get() {
        _ if r.is_stirring() => ("Restless", Tone::Poor),
        0..150 => ("Calm", Tone::Good),
        _ => ("Uneasy", Tone::Fair),
    }
}

impl TownPlay {
    /// What a region is called.
    pub(super) fn region_name(&self, seat: usize) -> String {
        let given = self.county.region(seat).map(|r| r.name.as_str());
        self.region_called(seat, given.unwrap_or(""))
    }

    fn region_called(&self, seat: usize, given: &str) -> String {
        if given.is_empty() { format!("The lands of {}", self.plain_name(seat)) } else { given.into() }
    }

    /// Shows the player, once, that the kingdom has regions.
    pub(super) fn note_regions(&mut self) {
        let has = self.county.has_regions();
        // Another screen comes first.
        if has && !self.court.regions_told && self.has_moment() {
            return;
        }
        if has && !self.court.regions_told {
            self.tell(self.today(), "Your kingdom is large enough for regions".into(), Tone::Good);
            self.show_moment(Moment::NewRegions);
        }
        self.court.regions_told = has;
    }

    /// News of the regions, from a day that has passed.
    pub(super) fn region_heard(&mut self, s: Stir) {
        let (text, tone) = match s {
            Stir::Stirs(seat) => (format!("{} is restless", self.region_name(seat)), Tone::Poor),
            Stir::Calms(seat) => (format!("{} is calm again", self.region_name(seat)), Tone::Good),
            Stir::Rose { name, towns, calling, led } => {
                let name = self.region_called(towns.first().copied().unwrap_or(0), &name);
                let lost = calling.map_or(String::new(), |c| format!(". Your realm has lost its {}", calling_name(c)));
                self.court.leader = led.map(|who| super::hall::called(&who).to_string());
                let led = self.court.leader.as_ref().map_or(String::new(), |who| format!(" under {who}"));
                let text = format!("{name} has risen{led}, and {} left you{lost}", many(towns.len() as u32, "town has", "towns have"));
                self.court.risen = Some((name, towns));
                self.court.lost = calling;
                self.show_moment(Moment::Rose);
                (text, Tone::Poor)
            }
        };
        self.tell(self.today(), text, tone);
    }

    /// For what needs the player: the regions that stir.
    pub(super) fn region_notes(&self) -> Vec<(usize, Note)> {
        let stirring = self.county.regions().iter().filter(|r| r.is_stirring());
        let note = |r: &sim::town::region::Region| {
            let hint = "See to your regions, under the choices for your kingdom. They say what makes it so".to_string();
            (r.seat, Note { tone: Tone::Poor, icon: Icon::Bell, text: format!("{} is restless. {}", self.region_name(r.seat), self.when_it_rises(r.seat)), hint })
        };
        stirring.map(note).collect()
    }

    fn when_it_rises(&self, seat: usize) -> String {
        match self.county.rises_in(seat) {
            Some(days) => format!("As things are it rises in {}", many(days, "day", "days")),
            None => "It will not rise as things are".into(),
        }
    }

    /// The regions, one of them opened.
    pub(super) fn regions_page(&mut self, ui: &mut Ui, pen: Pen, is_new: bool) {
        let p = pen.p;
        if is_new {
            point(ui, pen, Icon::Hall, "A governor's town is a regional capital, and rules the towns given to it");
            point(ui, pen, Icon::Grain, "One can be your breadbasket, one your forge and one your market. They then need each other, and the roads between them");
            point(ui, pen, Icon::Loyalty, "Each region has to be kept content. A restless one can rise, and all its disloyal towns leave you together");
        }
        let seats: Vec<usize> = self.county.regions().iter().map(|r| r.seat).collect();
        let could = self.county.can_draw_regions();
        if seats.is_empty() {
            let text = match could {
                Err(RegionError::NoMayors) => "No town but your capital has a mayor yet. Hand every page over to a keeper, and once their hall has grown they are one.",
                _ => "There are none yet. Have them drawn up by who is near to whom, or give towns to governors yourself on the page of the halls.",
            };
            pen.words(ui, text, Face::Text, 18.0, p.ink);
        }
        for some in seats.chunks(2) {
            let mut row = pen.bare_row(ui, 44.0);
            let each = (row.width() - 8.0) / 2.0;
            for (n, seat) in some.iter().enumerate() {
                let name = self.region_name(*seat);
                let name = name.strip_prefix("The lands of ").unwrap_or(&name);
                let icon = if self.county.region(*seat).is_some_and(sim::town::region::Region::is_stirring) { Icon::Bell } else { Icon::Sign };
                let on = self.open_region(&seats) == Some(*seat);
                if row.put(n as f32 * (each + 8.0), vec2(each, 38.0), |ui: &mut Ui| small_plaque(ui, pen, icon, name, on)).clicked() {
                    (self.court.region, self.court.name) = (Some(*seat), None);
                }
            }
        }
        if let Some(seat) = self.open_region(&seats) {
            pen.space(ui, 4.0);
            self.one_region(ui, pen, seat);
        }
        if could.is_ok() {
            let mut row = pen.bare_row(ui, 46.0);
            let wide = row.width();
            let text = if seats.is_empty() { "Draw them up for me" } else { "Draw them all up anew" };
            let hint = "The mayors furthest from each other rule one each, and every town goes to the nearest. It undoes which governor has which town now";
            if row.put(0.0, vec2(wide, 38.0), Button::new(pen.rich(text, Face::Text, 18.0))).on_hover_text(hint).clicked() {
                _ = self.bid(Order::DrawRegions);
                (self.court.region, self.court.name) = (None, None);
            }
        }
    }

    /// The region the player looks at: the most restless, until they pick one.
    fn open_region(&self, seats: &[usize]) -> Option<usize> {
        let unrest = |k: &usize| self.county.region(*k).map(|r| r.unrest);
        self.court.region.filter(|k| seats.contains(k)).or_else(|| seats.iter().copied().max_by_key(|k| (unrest(k), std::cmp::Reverse(*k))))
    }

    fn one_region(&mut self, ui: &mut Ui, pen: Pen, seat: usize) {
        let p = pen.p;
        let Some(r) = self.county.region(seat).cloned() else { return };
        pen.band(ui, &self.region_name(seat), Part::Hall);
        let mut name = self.court.name.clone().unwrap_or(r.name.clone());
        if name_field(ui, pen, &mut name) {
            _ = self.bid(Order::NameRegion { seat, name: name.clone() });
            self.court.name = Some(name);
        }
        let others: Vec<&str> = self.county.region_towns(seat).into_iter().skip(1).map(|k| self.plain_name(k)).collect();
        pen.words(ui, format!("{} rules {} from {}.", self.styled(seat), all_of(&others), self.plain_name(seat)), Face::Text, 17.0, p.ink);

        self.one_courtier(ui, pen, seat);
        let (word, tone) = unrest_name(&r);
        let mut row = pen.bare_row(ui, 34.0);
        let end = row.width();
        row.left(0.0, word, Face::Bold, 19.0, p.tone(tone)).on_hover_text("Its unrest");
        let at = Rect::from_min_max(row.at(110.0) - vec2(0.0, 7.0 * pen.k), row.at(end - 56.0) + vec2(0.0, 7.0 * pen.k));
        pen.bar(row.ui.painter(), at, f32::from(r.unrest.get()) / 1000.0, tone);
        row.right(end, format!("{}%", r.unrest.get() / 10), Face::Text, 19.0, p.ink);
        for (cause, by) in self.county.why_unrest(seat).into_iter().take(MOST_TOLD) {
            let mut row = pen.row(ui, 28.0);
            row.left(0.0, cause_says(cause, by > 0), Face::Text, 17.0, p.ink);
            let tone = if by > 0 { Tone::Poor } else { Tone::Good };
            row.right(end, format!("{}{:.1}% a day", if by > 0 { "+" } else { "−" }, by.abs() as f32 / 10.0), Face::Text, 16.0, p.tone(tone));
        }
        let goes = self.county.would_rise(seat).len() as u32;
        pen.words(ui, format!("{}. A rising would take {} from you.", self.when_it_rises(seat), many(goes, "town", "towns")), Face::Italic, 17.0, p.dim);
        pen.space(ui, 4.0);

        let all = Rule::ALL.map(|r| {
            let (name, icon, hint) = rule_look(r);
            (r, icon, name, hint)
        });
        if let Some(to) = choose(ui, pen, "How it is ruled", r.rule, &all) {
            _ = self.bid(Order::RuleRegion { seat, rule: to });
        }
        self.what_it_does(ui, pen, seat, r.calling());
        let can = self.county.can_visit(seat);
        let under = match can {
            Err(RegionError::TooSoon { days }) => format!("You were there lately: again in {}", many(days, "day", "days")),
            Err(RegionError::CannotPay { needs }) => format!("Costs {} coins, and you have too few", needs.div_ceil(COIN)),
            _ => format!("{} coins, unrest −{}%", self.county.visit_costs(seat).div_ceil(COIN), VISIT_CALMS / 10),
        };
        if big_button(ui, pen, Icon::Beer, "Visit it, with a feast in every town", &under, can.is_ok()) {
            _ = self.bid(Order::VisitRegion { seat });
        }
        self.other_capital(ui, pen, seat);
    }

    fn what_it_does(&mut self, ui: &mut Ui, pen: Pen, seat: usize, now: Option<Calling>) {
        let all = [None, Some(Calling::Breadbasket), Some(Calling::Forge), Some(Calling::Market)].map(|c| {
            let (name, icon, hint) = calling_look(c);
            (c, icon, name, hint)
        });
        if let Some(to) = choose(ui, pen, "What it does for your realm", now, &all) {
            _ = self.bid(Order::CallRegion { seat, calling: to });
            return;
        }
        let other = |r: &&sim::town::region::Region| r.seat != seat && r.calling().is_some();
        let others = self.county.regions().iter().filter(other);
        let others: Vec<String> = others.filter_map(|r| Some(format!("{} is your {}", self.region_name(r.seat), calling_name(r.calling()?)))).collect();
        let mut says = match self.county.calling_of(seat) {
            Some((_, taken)) if taken < Permille::ONE => format!("People take to it over {TAKES_DAYS} days, and are {}% of the way. ", taken.get() / 10),
            _ => String::new(),
        };
        if !others.is_empty() {
            says += &format!("{}. Only one region can be each.", others.join(", "));
        }
        if !says.is_empty() {
            pen.words(ui, says.trim_end(), Face::Italic, 16.0, pen.p.dim);
            pen.space(ui, 4.0);
        }
    }

    /// Another town of the region to be its capital.
    fn other_capital(&mut self, ui: &mut Ui, pen: Pen, seat: usize) {
        let towns = self.county.region_towns(seat);
        let all: Vec<(usize, Result<(), RegionError>)> = towns.into_iter().skip(1).map(|k| (k, self.county.can_move_capital(seat, k))).collect();
        let soon = all.iter().find_map(|(_, can)| if let Err(RegionError::TooSoon { days }) = can { Some(*days) } else { None });
        let could: Vec<usize> = all.into_iter().filter(|(_, can)| can.is_ok()).map(|(k, _)| k).collect();
        let mut row = pen.bare_row(ui, 42.0);
        let wide = row.width() - 84.0;
        let hint = format!("Unrest falls by {}%, but the town that was the capital likes you less. It helps once in {REGION_AGAIN_DAYS} days", MOVE_CALMS / 10);
        row.left(0.0, "Capital", Face::Text, 18.0, pen.p.ink).on_hover_text(hint);
        let mut chosen = seat;
        row.put_if(!could.is_empty(), 84.0, vec2(wide, 32.0), |ui: &mut Ui| {
            let choice = egui::ComboBox::from_id_salt("regional capital").width(ui.available_width()).selected_text(pen.rich(self.plain_name(seat), Face::Bold, 18.0));
            let choice = choice.show_ui(ui, |ui| {
                for k in std::iter::once(seat).chain(could.iter().copied()) {
                    ui.selectable_value(&mut chosen, k, self.plain_name(k));
                }
            });
            choice.response
        });
        let text = match soon {
            Some(days) => format!("It was moved lately. Again in {}.", many(days, "day", "days")),
            None if could.is_empty() => "No other town there has a mayor to rule it.".into(),
            None => format!("Moving it takes {}% off its unrest, and angers {}.", MOVE_CALMS / 10, self.plain_name(seat)),
        };
        pen.words(ui, text, Face::Italic, 16.0, pen.p.dim);
        if chosen != seat && self.bid(Order::MoveCapital { seat, to: chosen }).is_ok() {
            self.court.region = Some(chosen);
        }
    }

    /// After a rising: who has gone, and what can be done.
    pub(super) fn rising_page(&mut self, ui: &mut Ui, pen: Pen) {
        let Some((_, towns)) = &self.court.risen else { return };
        let names: Vec<&str> = towns.iter().map(|k| self.plain_name(*k)).collect();
        point(ui, pen, Icon::Bell, &format!("You have lost {}, with their share of the treasury", all_of(&names)));
        if let Some(who) = &self.court.leader {
            point(ui, pen, Icon::Hall, &format!("{who} led them. You refused them too often, and even towns that liked you went along"));
        }
        if let Some(c) = self.court.lost {
            point(ui, pen, calling_look(Some(c)).1, &format!("They were the {} of your realm. Have another region take that on, or your towns go short", calling_name(c)));
        }
        point(ui, pen, Icon::Loyalty, "They look after themselves now. Send them goods and keep your own people happy, and they may come back one by one");
        if !self.county.regions().is_empty() {
            point(ui, pen, Icon::Sign, "Your other regions have heard of it, and are more restless for a while");
        }
    }

    /// What the hall of the capital is, and can be made into.
    pub(super) fn capitals_hall(&mut self, ui: &mut Ui, pen: Pen) {
        let seat = self.county.seat();
        let Some(h) = self.county.towns[seat].hall() else { return };
        let mut row = pen.bare_row(ui, 28.0);
        row.left(0.0, format!("The hall of {}", self.plain_name(seat)), Face::Bold, 18.0, pen.p.ink);
        if let Some((grade, share)) = h.grade_under_way() {
            let mut row = pen.bare_row(ui, 34.0);
            let end = row.width();
            let at = Rect::from_min_max(row.at(0.0) - vec2(0.0, 7.0 * pen.k), row.at(end - 56.0) + vec2(0.0, 7.0 * pen.k));
            pen.bar(row.ui.painter(), at, f32::from(share.get()) / 1000.0, Tone::Good);
            row.right(end, format!("{}%", share.get() / 10), Face::Text, 19.0, pen.p.ink);
            pen.words(ui, format!("It is being made into a {}.", grade_name(grade)), Face::Italic, 16.0, pen.p.dim);
            return pen.space(ui, 4.0);
        }
        let is = h.grade().map_or("town hall", grade_name);
        let next = h.grade().map_or(Grade::Royal, |_| Grade::Palace);
        let can = self.county.can_raise_hall();
        if can == Err(PalaceError::Finished) {
            pen.words(ui, "It is a palace. All your towns think more of you for it, and regions are calmer.", Face::Italic, 16.0, pen.p.dim);
            return pen.space(ui, 4.0);
        }
        let (goods, coins) = next.costs();
        let costs = goods.map(|(g, n)| format!("{n} {}", good_name(g).to_lowercase())).join(", ");
        let costs = format!("{costs}, {} coins, {} days", coins / COIN, next.days());
        let under = match can {
            Err(PalaceError::NoTownHall) => "It has to be a town hall first".to_string(),
            Err(PalaceError::NoRegions) => format!("Takes a kingdom with regions, from {} towns", sim::town::region::REGIONS),
            Err(PalaceError::NotEnough { .. } | PalaceError::CannotPay { .. }) => format!("Too little of: {costs}"),
            _ => costs,
        };
        if big_button(ui, pen, Icon::Hall, &format!("Make it a {}", grade_name(next)), &under, can.is_ok()) {
            _ = self.bid(Order::RaiseHall);
        }
        pen.words(ui, format!("It is a {is} now. A greater one makes every town think more of you."), Face::Italic, 16.0, pen.p.dim);
        pen.space(ui, 4.0);
    }
}

/// A button across the page with a line under its name.
pub(super) fn big_button(ui: &mut Ui, pen: Pen, icon: Icon, name: &str, under: &str, can: bool) -> bool {
    let mut row = pen.bare_row(ui, 54.0);
    let wide = row.width();
    row.put(0.0, vec2(wide, 48.0), |ui: &mut Ui| ui.add_enabled_ui(can, |ui| plaque(ui, pen, icon, name, under, None, false)).inner).clicked()
}
