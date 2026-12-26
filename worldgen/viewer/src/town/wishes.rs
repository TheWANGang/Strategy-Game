//! What governors want (`sim::town::wishes`): in the council, on the page of the halls and among
//! the regions.

use eframe::egui::Ui;
use sim::town::wishes::{Courtier, LEADS, Wish};
use sim::town::works::{Project, Work};

use super::hall::{lower_first, title_name, trait_name};
use super::ledger::many;
use super::*;
use crate::style::Part;

impl TownPlay {
    /// "Governor Ada".
    pub(super) fn styled(&self, seat: usize) -> String {
        let title = match self.county.courtier(seat) {
            Some(c) if c.warden => "Warden",
            _ => self.title_of(seat).map_or("", title_name),
        };
        format!("{title} {}", self.keepers_name(seat)).trim_start().into()
    }

    /// What somebody wants, to go after "want".
    pub(super) fn wish_says(&self, seat: usize, w: Wish) -> String {
        match w {
            Wish::Work(work) => lower_first(&self.project_name(Project { work, town: seat })),
            Wish::Title => "to be a warden of the realm".into(),
            Wish::Town(town) => format!("to govern {}", self.plain_name(town)),
        }
    }

    /// The matter that somebody brings for themselves, in a few words and in a sentence.
    pub(super) fn wish_brought(&self, seat: usize, w: Wish) -> (String, String) {
        let name = self.keepers_name(seat);
        let (title, text) = match w {
            Wish::Work(Work::GreatRoad) => (format!("{name} wants a great road"), format!("They ask you to build one to {}, with the work of all your towns.", self.plain_name(seat))),
            Wish::Work(_) => (format!("{name} wants a cathedral"), format!("They ask you to have one made out of the church of {}, with the work of all your towns.", self.plain_name(seat))),
            Wish::Title => (format!("{name} wants a title"), "They ask to be made a warden of the realm. The others would be jealous, and people listen to a warden.".into()),
            Wish::Town(town) => {
                let of = match self.county.governed_from(town) {
                    Some(from) if from != self.county.seat() => format!("{} governs it now, and would resent it.", self.styled(from)),
                    Some(_) => "It is ruled from your capital now.".into(),
                    None => "Its people look after themselves now.".into(),
                };
                (format!("{name} wants {}", self.plain_name(town)), format!("They ask to govern it from {}. {of}", self.plain_name(seat)))
            }
        };
        let grudge = self.county.courtier(seat).map_or(0, |c| c.grudge);
        let before = if grudge > 0 { format!(" You have slighted them {}.", many(grudge, "time", "times")) } else { String::new() };
        (title, text + &before)
    }

    /// How somebody takes how they were treated.
    fn mood(&self, c: &Courtier) -> (String, Tone) {
        match c.grudge {
            0 => ("Content".into(), Tone::Good),
            _ if !self.county.would_lead(c.seat) => ("Slighted".into(), Tone::Fair),
            _ if self.county.region(c.seat).is_some() => ("Would lead a rising".into(), Tone::Poor),
            _ => ("Bitter".into(), Tone::Poor),
        }
    }

    /// What one of them is like, wants and thinks.
    pub(super) fn one_courtier(&self, ui: &mut Ui, pen: Pen, seat: usize) {
        let p = pen.p;
        let Some(c) = self.county.courtier(seat) else { return };
        let (mood, tone) = self.mood(c);
        let mut row = pen.row(ui, 30.0);
        let end = row.width();
        let hint = format!("Each time you refuse them is a grudge, which all their towns share. With {LEADS} an able one leads their region when it rises, and towns go along that would have stayed");
        row.left(0.0, format!("{} of {}", self.styled(seat), self.plain_name(seat)), Face::Bold, 18.0, p.ink).on_hover_text(hint);
        row.right(end, mood, Face::Text, 17.0, p.tone(tone));
        let like = c.who.traits.map(trait_name).join(", ").to_lowercase();
        let wants = c.wish.map_or_else(|| "want nothing for now".into(), |w| format!("want {}", self.wish_says(seat, w)));
        pen.words(ui, format!("They are {like}, and {wants}."), Face::Text, 17.0, p.ink);
        pen.space(ui, 4.0);
    }

    /// On the page of the halls: everybody who sits in the council.
    pub(super) fn all_courtiers(&self, ui: &mut Ui, pen: Pen) {
        let seats: Vec<usize> = self.county.courtiers().iter().map(|c| c.seat).collect();
        if seats.is_empty() {
            return;
        }
        pen.band(ui, "Who wants what", Part::Hall);
        for seat in seats {
            self.one_courtier(ui, pen, seat);
        }
        pen.space(ui, 6.0);
    }
}
