//! People who have left their homes (`sim::town::refugees`): the card that asks what becomes of those at
//! the gates, the rule for all towns on the page of the people, and where they are on the map.

use eframe::egui::{Button, Ui, vec2};
use sim::town::refugees::{FOOD_FOR_THE_WAY, Gates, Leg as Stretch, OWN_TURNED_AWAY, Party, RefugeeError, TURNED_AWAY, Trek, Welcome};

use super::desk::is_phone;
use super::ledger::{Note, beside, card, heading, many};
use super::realm::choose;
use super::*;
use crate::style::{Icon, Part};

const WIDE: f32 = 380.0;
/// As many are seen together as go with a merchant, and no more such groups than this for one party.
const TOGETHER: u32 = 4;
const MOST_GROUPS: u32 = 3;
/// How far one group walks behind the next (m).
const APART_M: f64 = 14.0;
/// So that they are nobody's of the merchants.
const FIRST_ID: u32 = 100_000;

fn people(n: u32) -> String {
    many(n, "person", "people")
}

fn gates() -> [(Gates, Icon, &'static str, String); 3] {
    [
        (Gates::Ask, Icon::Bell, "Ask me", "You are asked each time. If you do not answer, as many as there are free beds for may stay".into()),
        (Gates::Beds, Icon::Shelter, "By beds", "As many as there are free beds for may stay, and the others go on".into()),
        (Gates::Shut, Icon::Sign, "Nobody", format!("All are turned away. Each time, all your towns are {}% less loyal", TURNED_AWAY / 10)),
    ]
}

/// What was said to so many people at the gates.
pub(super) fn met(n: u32, welcome: Welcome) -> (String, Tone) {
    let who = people(n);
    match welcome {
        Welcome::TakeIn => (format!("You took in {who}"), Tone::Good),
        Welcome::Feed => (format!("You gave {who} food for the way"), Tone::Plain),
        Welcome::TurnAway => (format!("You turned {who} away"), Tone::Fair),
    }
}

impl TownPlay {
    /// Those who wait for an answer, the longest first: who, where, and for how many days still. Those at the
    /// town turned to come first.
    fn at_gates(&self) -> Option<(&Party, usize, u32)> {
        let ours = |p: &&Party| p.waits_at().is_some_and(|at| self.county.is_players(at));
        let p = self.county.refugees().iter().filter(ours).min_by_key(|p| p.waits_at() != Some(self.here))?;
        let Stretch::Waiting { at, left } = p.leg else { return None };
        Some((p, at, left))
    }

    /// Where they are from, to go after "People" or a number of them.
    fn whence(&self, from: Option<usize>) -> String {
        from.map_or("from far away".into(), |k| format!("from {}", self.plain_name(k)))
    }

    /// Whether the card is there, which asks about them where that of a mayor's settlers would be.
    pub(super) fn refugees_card(&mut self, ctx: &egui::Context, pen: Pen) -> bool {
        let hidden = self.tool.is_some() || self.picked.is_some() || self.cards_wait() || self.settings || self.shows_ambitions() || self.shows_loyalty(ctx) || self.shows_court(ctx);
        if hidden || is_phone(ctx) && self.open || !is_phone(ctx) && self.over_land().is_some() {
            return false;
        }
        let Some((party, at, days)) = self.at_gates() else { return false };
        let room = ctx.content_rect().size();
        let mut pen = pen;
        pen.k = pen.k.max(((room.x - 20.0) / WIDE).min(room.y / 620.0).min(0.8));
        let p = pen.p;
        let (id, n, reads) = (party.id, party.people(), party.educated());
        let town = &self.county.towns[at];
        let (free, needs) = (town.free_beds(), party.food_for_the_way());
        let why = if party.from.is_some() { "Life there was too hard" } else { "The winter was hard where they lived" };
        let can_read = if reads > 0 { format!(", and {reads} of them can read") } else { String::new() };
        let who = format!("{} {} ask to live in {}. {why}{can_read}.", people(n), self.whence(party.from), self.plain_name(at));
        let beds = match free {
            0 => "There is no free bed. Those without a home are unhappy, and leave in time.".to_string(),
            _ if free < n => format!("There {} for {free} of them. The others would be without a home until you build more.", if free == 1 { "is a bed" } else { "are beds" }),
            _ => "There are beds for all of them.".to_string(),
        };
        let stay = if days <= 1 { "They wait until tomorrow".to_string() } else { format!("They wait for {} more", many(days, "day", "days")) };
        let can_feed = self.county.can_meet(id, Welcome::Feed);
        let own = party.from.filter(|k| self.county.is_players(*k));
        // The first town, or the capital, has no loyalty to lose.
        let minded = self.our_numbers().into_iter().any(|k| self.county.loyalty(k).is_some());
        let (over, now) = (format!("At {}", self.plain_name(at)), self.county.gates());
        let (mut said, mut rule) = (None, None);
        let (corner, gap) = beside(ctx, 26.0);
        card(ctx, pen, "refugees", corner, gap, WIDE, |ui| {
            heading(ui, pen, &over, "People at the gates", p.ink);
            pen.space(ui, 6.0);
            pen.words(ui, who, Face::Text, 18.0, p.ink);
            pen.words(ui, beds, Face::Text, 18.0, if free < n { p.tone(Tone::Fair) } else { p.ink });
            pen.words(ui, format!("{stay}."), Face::Bold, 18.0, p.ink);
            pen.space(ui, 6.0);
            let mut answer = |ui: &mut Ui, text: &str, can: bool, hint: String, w: Welcome| {
                let mut row = pen.bare_row(ui, 40.0);
                let size = vec2(row.width(), 34.0);
                if row.put_if(can, 0.0, size, Button::new(pen.rich(text, Face::Text, 18.0))).on_hover_text(&hint).on_disabled_hover_text(&hint).clicked() {
                    said = Some(w);
                }
            };
            answer(ui, "Take them in", true, "They live here from now on, and look for work".into(), Welcome::TakeIn);
            let hint = match can_feed {
                Err(RefugeeError::TooLittleFood { needs }) => format!("It takes {needs} food, and there is less"),
                _ => format!("Enough for {FOOD_FOR_THE_WAY} days. They try the next town, and nobody thinks less of you"),
            };
            answer(ui, &format!("Send them on with {needs} food"), can_feed.is_ok(), hint, Welcome::Feed);
            let more = own.map_or(String::new(), |k| format!(", and {} {}%", self.plain_name(k), OWN_TURNED_AWAY / 10));
            answer(ui, "Turn them away", true, if minded { format!("They try the next town. All your towns are {}% less loyal{more}", TURNED_AWAY / 10) } else { "They try the next town".into() }, Welcome::TurnAway);
            pen.space(ui, 6.0);
            rule = choose(ui, pen, "Who may stay from now on", now, &gates());
            pen.space(ui, 8.0);
        });
        if let Some(w) = said {
            self.want(Order::Meet { party: id, welcome: w });
        }
        if let Some(to) = rule {
            self.want(Order::SetGates(to));
        }
        true
    }

    /// The rule for all towns, on the page of the people, once anybody has asked to live there.
    pub(super) fn gates_choice(&mut self, ui: &mut Ui, pen: Pen) {
        if !self.county.knows_refugees() {
            return;
        }
        pen.band(ui, "People at the gates", Part::People).on_hover_text("For all your towns: what becomes of those who had to leave their homes");
        if let Some(to) = choose(ui, pen, "Who may stay", self.county.gates(), &gates()) {
            self.want(Order::SetGates(to));
        }
        pen.space(ui, 8.0);
    }

    /// The town at which a party asks to be let in, and how many they are.
    pub(super) fn gates_of(&self, party: u32) -> Option<(usize, u32)> {
        let p = self.county.refugees().iter().find(|p| p.id == party)?;
        Some((p.waits_at()?, p.people()))
    }

    /// For what needs the player.
    pub(super) fn refugee_notes(&self) -> Vec<(usize, Note)> {
        let note = |p: &Party| {
            let at = p.waits_at().filter(|at| self.county.is_players(*at))?;
            let text = format!("{} {} ask to live in {}", people(p.people()), self.whence(p.from), self.plain_name(at));
            let hint = "Close what else is open, and a card asks what becomes of them. If you do not answer, the free beds are theirs".into();
            Some((at, Note { tone: Tone::Good, icon: Icon::Community, text, hint }))
        };
        self.county.refugees().iter().filter_map(note).collect()
    }

    /// News of them, from a day that has passed.
    pub(super) fn refugees_heard(&mut self, news: Vec<Trek>) {
        for t in news {
            let (village, text, tone) = match t {
                Trek::SetOut { from, to, people: n } => (from, format!("{} without a home set out for {}", people(n), self.plain_name(to)), Tone::Fair),
                Trek::AtGates { at, from, people: n, .. } => {
                    // Time enough to answer.
                    if !self.is_by_turns() {
                        self.speed = 0;
                    }
                    (at, format!("{} {} ask to live here", people(n), self.whence(from)), Tone::Trade)
                }
                Trek::Settled { at, people: n } => (at, format!("{} who had lost their homes found free beds here", people(n)), Tone::Good),
                Trek::Refused { at, people: n } => (at, format!("{} were turned away, by your rule", people(n)), Tone::Fair),
                Trek::Gone { from, people: n } => (from, format!("{} found no home, and left the land for good", people(n)), Tone::Poor),
            };
            // What goes on at a neighbour's is its own affair.
            if self.county.is_players(village) {
                self.write(village, text, tone);
            }
        }
    }

    /// The way of those who walk, and how much of it they have come.
    fn walked(&self, p: &Party) -> Option<(Vec<Leg>, f64)> {
        let Stretch::Walking { from, to, days, left } = p.leg else { return None };
        let come = f64::from(days - left) + f64::from(self.owed.clamp(0.0, 1.0));
        Some((self.legs_now(from, to), (come / f64::from(days.max(1))).min(1.0)))
    }

    /// PLACEHOLDER: they look like a merchant's party. In villages they stand by the fire.
    pub(super) fn wanderers(&self) -> Vec<Caravan> {
        let groups = |p: &Party| {
            let id = move |n: u32| FIRST_ID.wrapping_add(p.id.wrapping_mul(MOST_GROUPS)).wrapping_add(n);
            let n = p.people().div_ceil(TOGETHER).min(MOST_GROUPS);
            let Some((legs, share)) = self.walked(p) else {
                let (Stretch::Gathering { at, .. } | Stretch::Waiting { at, .. }) = p.leg else { return Vec::new() };
                let market = Some(self.villages[at].hearth);
                return (0..n).map(|k| Caravan { id: id(k), towns: Vec::new(), share: 0.0, market, laden: true }).collect();
            };
            // Nobody is seen aboard a boat.
            let Some((towns, share)) = self.on_foot(&legs, share) else { return Vec::new() };
            let long = legs.iter().map(|l| l.long).sum::<f64>().max(1.0);
            (0..n).map(|k| Caravan { id: id(k), towns: towns.clone(), share: (share - f64::from(k) * APART_M / long).max(0.0), market: None, laden: true }).collect()
        };
        self.county.refugees().iter().flat_map(groups).collect()
    }

    /// Where they are on the map, and how many.
    pub(super) fn refugees_mark(&self, painter: &egui::Painter, pen: Pen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        for p in self.county.refugees() {
            let n = people(p.people());
            let (at, up, text) = match (self.walked(p), p.waits_at()) {
                (Some((legs, share)), _) => {
                    let Stretch::Walking { to, .. } = p.leg else { continue };
                    (self.place(&legs, share), 0.0, format!("{n} {} to {}", self.whence(p.from), self.plain_name(to)))
                }
                // Under the village and the goods that wait there.
                (None, Some(at)) if self.county.is_players(at) => (self.villages[at].hearth, 65.0, format!("{n} at the gates")),
                _ => continue,
            };
            if self.knows(at) {
                label(painter, pen, to_screen(at) + egui::vec2(0.0, up), text, Tone::Fair);
            }
        }
    }
}

#[cfg(test)]
pub(in crate::town) mod tests {
    use super::super::tests::{Desk, play, villages};
    use super::*;

    /// A village at whose gates some are who came from afar.
    pub(in crate::town) fn play_asked_in() -> TownPlay {
        let mut p = play();
        p.county.towns[0] = Town::settled(1, plots_of(&villages().0, |_| 1.0), Resources::default());
        for _ in 0..40 * SEASON_DAYS {
            let news = p.county.step().refugees;
            p.refugees_heard(news);
            if p.at_gates().is_some() {
                return p;
            }
        }
        panic!("nobody came");
    }

    #[test]
    fn the_player_is_asked_and_takes_them_in() {
        let (mut p, mut desk) = (play_asked_in(), Desk::new(1_600.0, 900.0));
        let n = p.at_gates().expect("some").0.people();
        assert!(p.needs().iter().any(|(_, w)| w.text.contains("ask to live in")));
        assert!(p.log.iter().any(|l| l.text.contains("from far away ask to live here")));
        assert_eq!((p.speed, p.wanderers().len() as u32), (0, n.div_ceil(TOGETHER)));
        let had = p.town().population();
        desk.click(&mut p, "Take them in", 0.0);
        assert_eq!((p.town().population(), p.refusal.clone()), (had + n, None));
        assert!(p.at_gates().is_none() && p.wanderers().is_empty());
        assert!(!desk.frame(&mut p, Vec::new()).iter().any(|t| t.0 == "Take them in"));
        assert!(p.log.last().is_some_and(|l| l.text.starts_with("You took in")));
    }

    #[test]
    fn they_get_food_for_the_way_or_nothing() {
        for (button, eats) in [("Send them on with", true), ("Turn them away", false)] {
            let (mut p, mut desk) = (play_asked_in(), Desk::new(1_600.0, 900.0));
            let food = |p: &TownPlay| Good::FOOD.iter().map(|g| p.town().stock().get(*g)).sum::<u32>();
            let (had, needs) = (food(&p), p.at_gates().expect("some").0.food_for_the_way());
            let text = if eats { format!("{button} {needs} food") } else { button.into() };
            desk.click(&mut p, &text, 0.0);
            assert_eq!(had - food(&p), if eats { needs } else { 0 }, "{button}");
            assert!(p.at_gates().is_none());
        }
    }

    #[test]
    fn a_rule_is_set_on_the_card_or_on_the_page_of_the_people() {
        let (mut p, mut desk) = (play_asked_in(), Desk::new(1_600.0, 900.0));
        desk.click(&mut p, "By beds", 0.0);
        assert_eq!(p.county.gates(), Gates::Beds);
        desk.click(&mut p, "Turn them away", 0.0);
        p.open_page(Page::People);
        desk.click(&mut p, "Nobody", 0.0);
        assert_eq!(p.county.gates(), Gates::Shut);
    }
}
