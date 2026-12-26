//! The lasting laws of a kingdom (`sim::town::laws`) on the screen of the realm: what each does, who
//! likes it, and making one or taking it back.

use eframe::egui::{Ui, vec2};
use sim::town::laws::{CUSTOMS_DUES, GUILDS_MAKE, LAW_STANDS_DAYS, LAW_TAKES_DAYS, Law, LawError, OTHERS_MAKE, RESERVE_HOLDS_DAYS};

use super::hall::lower_first;
use super::ledger::many;
use super::realm::Moment;
use super::regions::{all_of, big_button};
use super::towns::small_plaque;
use super::*;
use crate::style::{Icon, Part};

/// How many towns are named before the rest are counted.
const MOST_NAMED: usize = 3;

pub(super) const fn law_name(l: Law) -> &'static str {
    match l {
        Law::FreeMovement => "Free movement",
        Law::GrainReserve => "A grain reserve",
        Law::GuildRights => "The rights of guilds",
        Law::LocalCustoms => "Local customs",
    }
}

const fn law_icon(l: Law) -> Icon {
    match l {
        Law::FreeMovement => Icon::Connection,
        Law::GrainReserve => Icon::Grain,
        Law::GuildRights => Icon::Hammer,
        Law::LocalCustoms => Icon::Community,
    }
}

fn law_does(l: Law) -> String {
    match l {
        Law::FreeMovement => "People without work leave unhappy towns for the happiest one with beds to spare. Happy towns like to be chosen, unhappy ones lose hands.".into(),
        Law::GrainReserve => format!("Every town puts grain by while it has plenty, enough for up to {RESERVE_HOLDS_DAYS} days, and lives on it when food runs short. Those who grow the food mind."),
        Law::GuildRights => format!("Crafts and tools: {}% more. All else: {}% less. Towns with many workshops like it, the others do not.", GUILDS_MAKE - 100, 100 - OTHERS_MAKE),
        Law::LocalCustoms => format!("Regions are calmer, but all towns pay {}% less in dues. Towns far from your capital like it, those near by do not.", 100 - CUSTOMS_DUES),
    }
}

impl TownPlay {
    pub(super) fn laws_button(&mut self, ui: &mut Ui, pen: Pen) {
        if self.county.crown().is_none() {
            return;
        }
        let text = match self.county.laws() {
            [] => "Make a lasting law".into(),
            all => format!("Your laws: {}", all.iter().map(|m| lower_first(law_name(m.law))).collect::<Vec<_>>().join(", ")),
        };
        let text = if text.len() > 44 { format!("Your {} laws", self.county.laws().len()) } else { text };
        let mut row = pen.bare_row(ui, 46.0);
        let wide = row.width();
        let hint = "What holds in all your towns for years. Each law pleases some of them and annoys others";
        if row.put(0.0, vec2(wide, 38.0), |ui: &mut Ui| small_plaque(ui, pen, Icon::Hall, &text, false)).on_hover_text(hint).clicked() {
            self.show_moment(Moment::Laws);
        }
    }

    /// Who likes a law, or minds it, and how much.
    fn who_thinks(&self, law: Law, likes: bool) -> Option<String> {
        let own = self.our_numbers().into_iter().filter(|k| self.county.loyalty(*k).is_some());
        let own: Vec<(usize, i32)> = own.map(|k| (k, self.county.for_law(k, law))).filter(|(_, by)| *by != 0 && (*by > 0) == likes).collect();
        let by = own.iter().map(|t| t.1.abs()).max()?;
        let mut names: Vec<&str> = own.iter().map(|t| self.plain_name(t.0)).collect();
        let more = if names.len() > MOST_NAMED + 1 { format!("{} more", names.len() - MOST_NAMED) } else { String::new() };
        if !more.is_empty() {
            names.truncate(MOST_NAMED);
            names.push(&more);
        }
        let (verb, sign) = if likes { ("Pleases", "+") } else { ("Annoys", "−") };
        Some(format!("{verb} {}: {sign}{}%", all_of(&names), by / 10))
    }

    pub(super) fn laws_page(&mut self, ui: &mut Ui, pen: Pen) {
        let p = pen.p;
        let (most, stands) = (self.county.most_laws(), self.county.laws().len());
        let more = if self.court_is_palace() { "" } else { " A palace makes room for one more." };
        pen.words(ui, format!("There is room for {most}, and you have {stands}.{more} People take to a law over {LAW_TAKES_DAYS} days, and it holds for {LAW_STANDS_DAYS} at least."), Face::Text, 17.0, p.ink);
        pen.space(ui, 6.0);
        // Those that hold come first.
        let mut all = Law::ALL;
        all.sort_by_key(|l| self.county.can_unmake(*l) == Err(LawError::DoesNotStand));
        for law in all {
            self.one_law(ui, pen, law);
        }
    }

    fn court_is_palace(&self) -> bool {
        self.county.most_laws() > sim::town::laws::MOST_LAWS
    }

    fn one_law(&mut self, ui: &mut Ui, pen: Pen, law: Law) {
        let p = pen.p;
        let unmake = self.county.can_unmake(law);
        let stands = unmake != Err(LawError::DoesNotStand);
        pen.band(ui, law_name(law), Part::Hall);
        pen.words(ui, law_does(law), Face::Text, 17.0, p.ink);
        for (likes, tone) in [(true, Tone::Good), (false, Tone::Poor)] {
            if let Some(says) = self.who_thinks(law, likes) {
                pen.words(ui, says, Face::Text, 16.0, p.tone(tone));
            }
        }
        pen.space(ui, 4.0);
        if stands {
            let taken = self.county.taken_to(law);
            let how = if taken < Permille::ONE { format!("{}% have taken to it", taken.get() / 10) } else { "Everybody has taken to it".into() };
            let (can, under) = match unmake {
                Err(LawError::TooSoon { days }) => (false, format!("{how}. It holds for {} more", many(days, "day", "days"))),
                _ => (true, format!("{how}. It would be over at once")),
            };
            if big_button(ui, pen, law_icon(law), "Take it back", &under, can) && self.bid(Order::UnmakeLaw(law)).is_ok() {
                self.tell(self.today(), format!("You took a law back: {}", lower_first(law_name(law))), Tone::Fair);
            }
        } else {
            let can = self.county.can_make(law);
            let under = match can {
                Err(LawError::TooMany { .. }) => "There is no room for another".into(),
                _ => format!("Holds for {LAW_STANDS_DAYS} days at least"),
            };
            if big_button(ui, pen, law_icon(law), "Make it law", &under, can.is_ok()) && self.bid(Order::MakeLaw(law)).is_ok() {
                self.tell(self.today(), format!("A new law holds in your kingdom: {}", lower_first(law_name(law))), Tone::Good);
            }
        }
        pen.space(ui, 8.0);
    }
}
