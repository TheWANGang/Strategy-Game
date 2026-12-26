//! Governors and decrees in the ledger, on the page of the hall when it is open at all towns. The
//! rules are in `sim::town::governor` and `sim::town::decrees`.

use eframe::egui::{Ui, vec2};
use sim::town::decrees::{Decree, FIREWOOD_DAYS, FOOD_DAYS, MOST_DECREES, Standing};
use sim::town::governor::WING_DAYS;
use sim::town::hall::Title;

use super::hall::{lower_first, trait_name};
use super::ledger::{building_icon, plaque};
use super::*;
use crate::style::{Icon, Part};

/// What there are buttons for.
const OFFERED: [Decree; 10] = [
    Decree::Food,
    Decree::Firewood,
    Decree::Houses(10),
    Decree::Each(BuildingKind::Church),
    Decree::Each(BuildingKind::TradingPost),
    Decree::Each(BuildingKind::Schoolhouse),
    Decree::Tax(Permille::new(20)),
    Decree::Tax(Permille::new(150)),
    Decree::KeepFields,
    Decree::StayHome,
];

pub(super) fn decree_name(d: Decree) -> String {
    match d {
        Decree::Food => "Full granaries".into(),
        Decree::Firewood => "Full woodsheds".into(),
        Decree::Houses(n) => format!("{n} more houses"),
        Decree::Each(BuildingKind::Church) => "A church for each".into(),
        Decree::Each(BuildingKind::TradingPost) => "Trade for each".into(),
        Decree::Each(BuildingKind::Schoolhouse) => "A school for each".into(),
        Decree::Each(kind) => format!("{} for each", building_name(kind)),
        Decree::Tax(rate) if rate.get() < 50 => "Light taxes".into(),
        Decree::Tax(_) => "Heavy taxes".into(),
        Decree::KeepFields => "Keep the fields".into(),
        Decree::StayHome => "No more villages".into(),
    }
}

/// What it comes to, in a few words, and at length with who sees to it how.
fn decree_says(d: Decree) -> (String, String) {
    let store = |days: u32, what: &str| {
        let hint = format!("Keepers post more hands until every town has {what} for {days} days, and some to spare. The thrifty put by half as much again");
        (format!("{days} days of {what}"), hint)
    };
    match d {
        Decree::Food => store(FOOD_DAYS, "food"),
        Decree::Firewood => store(FIREWOOD_DAYS, "firewood"),
        Decree::Houses(_) => ("in all towns together".into(), "They go up wherever there is room, and then it is over. The restless build them first, the thrifty when there is wood to spare".into()),
        Decree::Each(BuildingKind::TradingPost) => ("a trading post in every town".into(), "Those fond of trade see to it first, the thrifty later".into()),
        Decree::Each(BuildingKind::Schoolhouse) => ("where townsfolk can read".into(), "It takes two townsfolk who can read. The devout see to it first, the thrifty later".into()),
        Decree::Each(_) => ("one in every town".into(), "The devout see to it first, the thrifty later".into()),
        Decree::Tax(rate) => {
            let hint = "The same tax on savings everywhere. The thrifty take 2% more than that, the open-handed 2% less";
            (format!("{}% of savings", rate.get() / 10), hint.into())
        }
        Decree::KeepFields => ("no lanes through them".into(), "No field is urbanised, so towns run out of plots sooner".into()),
        Decree::StayHome => ("mayors send no settlers".into(), "Mayors of full towns stay where they are. You can still found villages yourself".into()),
    }
}

fn decree_icon(d: Decree) -> Icon {
    match d {
        Decree::Food => Icon::Grain,
        Decree::Firewood => Icon::Wood,
        Decree::Houses(_) => Icon::Shelter,
        Decree::Each(kind) => building_icon(kind),
        Decree::Tax(_) => Icon::Coin,
        Decree::KeepFields => Icon::Food,
        Decree::StayHome => Icon::Sign,
    }
}

impl TownPlay {
    /// The decrees there can be. A click makes one, or takes it back.
    pub(super) fn decrees(&mut self, ui: &mut Ui, pen: Pen) {
        let p = pen.p;
        let stand = self.county.decrees().len();
        pen.band(ui, "What you decree", Part::Hall).on_hover_text(
            "Every town does it on the pages that somebody looks after for you. What you set by hand counts for more, and so does what you ask of one town",
        );
        pen.space(ui, 4.0);
        let mut clicked = None;
        for pair in OFFERED.chunks(2) {
            let mut row = pen.bare_row(ui, 56.0);
            let half = (row.width() - 10.0) / 2.0;
            for (n, d) in pair.iter().enumerate() {
                let standing = self.county.decrees().iter().find(|s| s.decree == *d);
                let replaces = self.county.decrees().iter().any(|s| s.decree.is_about(*d));
                let full = stand == MOST_DECREES && !replaces;
                let (says, hint) = decree_says(*d);
                let under = standing.map_or(says, |s| self.how_far(s));
                let button = |ui: &mut Ui| {
                    ui.add_enabled_ui(!full, |ui| plaque(ui, pen, decree_icon(*d), &decree_name(*d), &under, None, standing.is_some())).inner
                };
                let shown = row.put(n as f32 * (half + 10.0), vec2(half, 50.0), button).on_hover_text(hint);
                if shown.on_disabled_hover_text("Take one back first").clicked() {
                    clicked = Some((*d, standing.is_some()));
                }
            }
        }
        let text = match stand {
            0 => format!("Up to {MOST_DECREES} hold in all your towns, wherever somebody looks after a page."),
            MOST_DECREES => format!("{MOST_DECREES} stand, and that is as many as people heed. Click one to take it back."),
            _ => format!("{stand} of {MOST_DECREES}. Click one again to take it back."),
        };
        pen.words(ui, text, Face::Italic, 17.0, p.dim);
        pen.space(ui, 6.0);
        match clicked {
            Some((d, true)) => {
                self.county.repeal(d);
            }
            // The buttons only offer what is allowed.
            Some((d, false)) => _ = self.county.decree(d),
            None => {}
        }
    }

    /// How far a decree has been carried out.
    fn how_far(&self, s: &Standing) -> String {
        match (s.decree, self.county.carried_out(s)) {
            (Decree::Houses(_), Some((built, n))) => format!("{built} of {n} built"),
            (_, Some((done, all))) if done == all => "so in all towns".into(),
            (_, Some((done, all))) => format!("so in {done} of {all} towns"),
            (_, None) => "it holds".into(),
        }
    }

    /// Who governs a town, to choose from, if there is a mayor who could.
    pub(super) fn governor_of(&mut self, ui: &mut Ui, pen: Pen, town: usize) {
        let now = self.county.given_to(town);
        let seats: Vec<usize> = self.our_numbers().into_iter().filter(|k| Some(*k) == now || self.county.can_give(town, *k).is_ok()).collect();
        if seats.is_empty() {
            return;
        }
        let name = |seat: Option<usize>| match seat {
            Some(k) => format!("{} of {}", self.keepers_name(k), self.villages[k].name),
            None => "Nobody".into(),
        };
        let mut row = pen.bare_row(ui, 40.0);
        let end = row.width();
        let hint = "The town is run the way its governor would, and every page of it is looked after. Whoever keeps its hall still does the work";
        row.left(0.0, "Governor", Face::Text, 18.0, pen.p.ink).on_hover_text(hint);
        let mut chosen = now;
        row.put(84.0, vec2(end - 84.0, 32.0), |ui: &mut Ui| {
            let choice = egui::ComboBox::from_id_salt(("governor", town)).width(ui.available_width()).selected_text(pen.rich(name(now), Face::Bold, 18.0));
            let choice = choice.show_ui(ui, |ui| {
                for seat in std::iter::once(None).chain(seats.iter().copied().map(Some)) {
                    ui.selectable_value(&mut chosen, seat, name(seat));
                }
            });
            choice.response
        });
        if chosen != now {
            match chosen {
                Some(seat) => _ = self.county.give(town, seat),
                None => _ = self.county.take_from_governor(town),
            }
        }
    }

    /// On the page of one town's hall: whose way it is run, or what else its keeper governs.
    pub(super) fn of_governors(&self, ui: &mut Ui, pen: Pen, town: usize) {
        let p = pen.p;
        if let Some(seat) = self.county.given_to(town) {
            let (who, at) = (self.keepers_name(seat), &self.villages[seat].name);
            let text = match self.county.towns[seat].keeper().filter(|_| self.county.governed_from(town).is_some()) {
                Some(g) => {
                    let like = g.traits.map(|t| lower_first(trait_name(t))).join(" and ");
                    format!("{who} of {at} is governor here, and it is run their way: {like}.")
                }
                None => format!("The town was given to {at}, which has no mayor now. Until it does, whoever keeps this hall goes their own way."),
            };
            pen.words(ui, text, Face::Text, 17.0, p.ink);
            pen.space(ui, 8.0);
        }
        let governs = self.county.governs(town);
        if let Some(h) = self.county.towns[town].hall().filter(|_| !governs.is_empty()) {
            let all: Vec<&str> = governs.iter().map(|k| self.villages[*k].name.as_str()).collect();
            pen.words(ui, format!("They govern {} too.", all.join(", ")), Face::Text, 17.0, p.ink);
            let text = if h.wing() == Permille::ONE {
                "The hall has a range for it, and things get done sooner there.".into()
            } else {
                format!("After {WING_DAYS} days of it the hall gets another range, and things get done sooner there.")
            };
            pen.words(ui, text, Face::Italic, 17.0, p.dim);
            pen.space(ui, 8.0);
        }
    }

    pub(super) fn title_of(&self, town: usize) -> Option<Title> {
        self.county.title(town)
    }
}
