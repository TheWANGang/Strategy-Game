//! The other players of a game: what they are called, and whether they are here. What their games
//! tell each other is in together.rs.

use std::collections::BTreeMap;

use mesh::PeerId;
use serde::{Deserialize, Serialize};

use super::together::{Hello, Walkers, Word};
use super::*;
use crate::band::on_foot;
use crate::cdlod::Citizen;
use crate::net::client::Seated;

/// The most letters in a name.
const LONGEST: usize = 16;

/// Names to begin with.
const NAMES: [&str; 16] = ["Alder", "Ash", "Briar", "Clay", "Ember", "Fern", "Flint", "Hazel", "Heron", "Linden", "Moss", "Reed", "Robin", "Rowan", "Sorrel", "Wren"];

/// Each player's colour, by their seat. Dark enough to read on paper.
const COLOURS: [[u8; 3]; 8] = [[176, 48, 36], [36, 84, 170], [146, 96, 10], [34, 116, 62], [122, 56, 158], [188, 84, 14], [14, 118, 128], [178, 48, 112]];

pub fn colour(seat: u8) -> egui::Color32 {
    let [r, g, b] = COLOURS[usize::from(seat) % COLOURS.len()];
    egui::Color32::from_rgb(r, g, b)
}

/// A name as it is shown everywhere, or none if nothing is left of it. Villages carry it in
/// brackets, as they do for those that nobody plays.
pub fn tidy(name: &str) -> Option<String> {
    let kept: String = name.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '\'' | '.')).collect();
    let name: String = kept.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LONGEST).collect();
    let name = name.trim();
    (!name.is_empty() && !name.eq_ignore_ascii_case("npc")).then(|| name.to_string())
}

/// A name for who has not chosen one.
pub fn some_name(seed: u64) -> String {
    NAMES[(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 60) as usize].into()
}

/// Another player, as the game knows them also while they are away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub id: String,
    pub name: String,
    pub seat: u8,
}

/// Another player's game, while they are here.
pub struct Player {
    /// Who they are, once they have said so.
    pub(super) id: Option<String>,
    /// The last day they have told of, by their calendar, and how far that is ahead of ours.
    pub(super) day: Option<u64>,
    pub(super) ahead: Option<i64>,
    paused: bool,
    speed: usize,
    /// What they were last told of our own pace.
    told: Option<(bool, usize)>,
    /// What is said before all else, and the same to say it once more.
    pub(super) hello: Option<Word>,
    greeting: Word,
    /// How many of our villages they know of, those of others counted as well.
    pub(super) villages: usize,
    pub(super) out: Vec<Word>,
    /// Their band, and where it is shown, which follows.
    band: Option<Walkers>,
    shown: DVec2,
    /// Our own as last told of, and how long ago (s).
    pub(super) told_band: Option<Walkers>,
    since: f32,
}

/// How long it is to be read what others did (s), and how much of it at once.
pub(super) const NEWS_S: f32 = 15.0;
const NEWS: usize = 3;
/// How often the others are told where the band is (s).
const BAND_S: f32 = 0.2;
/// People of others' bands are numbered from here for the renderer, so many for each.
const FIRST_ID: u32 = 8_300;
const BAND_IDS: u32 = 60;

impl Player {
    fn new(hello: Word) -> Self {
        Self {
            id: None,
            day: None,
            ahead: None,
            paused: false,
            speed: usize::MAX,
            told: None,
            hello: Some(hello.clone()),
            greeting: hello,
            villages: 0,
            out: Vec::new(),
            band: None,
            shown: DVec2::ZERO,
            told_band: None,
            since: BAND_S,
        }
    }

    pub(super) fn tell_pace(&mut self, now: (bool, usize)) {
        if self.told.replace(now) != Some(now) {
            self.out.push(Word::Pace { paused: now.0, speed: now.1 });
        }
    }
}

/// All the others, those who are here and those who are away.
#[derive(Default)]
pub struct Others {
    /// Which of them the player is.
    pub me: String,
    pub name: String,
    pub seat: u8,
    pub known: Vec<Known>,
    pub(super) here: BTreeMap<PeerId, Player>,
    pub company: Company,
    /// The list of them lies open.
    pub open: bool,
    /// What they did last, to be read by the clock, and for how long still (s).
    news: Vec<(String, f32)>,
}

/// Whether others can join, for the settings.
#[derive(Clone, Default, PartialEq)]
pub enum Company {
    #[default]
    Alone,
    /// Anybody who knows the room can come, by the link if there is one.
    Open { room: String, link: Option<String> },
    /// It did not work.
    Failed(String),
}

impl Company {
    /// How things stand, and what a button for it does, with so many others here.
    pub fn says(&self, here: usize) -> (String, &'static str) {
        match self {
            Self::Open { room, .. } if here > 0 => (format!("You share this world, each with a game of your own. There is one clock, and it goes as slowly as the slowest of you wants. More can join in the room {room}."), "Play on alone"),
            Self::Open { room, .. } => (format!("Others can join you in the room {room}. Come back here once you have sent the link: they only get in while the game is in front."), "Close the room"),
            Self::Failed(why) => (format!("That did not work: {why}."), "Try again"),
            Self::Alone => ("Others can join you in this world, each with a band of settlers of their own.".into(), "Let others join"),
        }
    }

    pub fn link(&self) -> Option<&str> {
        match self {
            Self::Open { link, .. } => link.as_deref(),
            _ => None,
        }
    }
}

impl Others {
    pub fn of(me: String, name: String, seat: u8, known: Vec<Known>) -> Self {
        Self { me, name, seat, known, ..Self::default() }
    }

    /// Somebody can be reached, who is told this first.
    pub fn comes(&mut self, peer: PeerId, hello: Word) {
        self.here.entry(peer).or_insert_with(|| Player::new(hello));
    }

    pub fn has(&self, peer: &PeerId) -> bool {
        self.here.contains_key(peer)
    }

    pub fn peers(&self) -> Vec<PeerId> {
        self.here.keys().copied().collect()
    }

    /// Those who are here and have said who they are.
    fn met(&self) -> impl Iterator<Item = &Player> {
        self.here.values().filter(|p| p.id.is_some())
    }

    pub fn count(&self) -> usize {
        self.met().count()
    }

    pub fn is_here(&self, id: &str) -> bool {
        self.met().any(|p| p.id.as_deref() == Some(id))
    }

    pub fn known(&self, id: &str) -> Option<&Known> {
        self.known.iter().find(|k| k.id == id)
    }

    fn at_seat(&self, seat: u8) -> Option<&Known> {
        self.known.iter().find(|k| k.seat == seat)
    }

    pub fn id_of(&self, peer: &PeerId) -> Option<&str> {
        self.here.get(peer)?.id.as_deref()
    }

    /// The seats of those who are here.
    pub fn seats(&self) -> Vec<(PeerId, u8)> {
        self.here.iter().filter_map(|(peer, p)| Some((*peer, self.known(p.id.as_deref()?)?.seat))).collect()
    }

    /// The day it is for the first of those who are here.
    pub fn day(&self) -> Option<u64> {
        let of = |p: &Player| Some((self.known(p.id.as_deref()?)?.seat, p.day?));
        self.met().filter_map(of).min().map(|d| d.1)
    }

    /// Somebody says who they are.
    pub fn hello(&mut self, peer: PeerId, h: &Hello) {
        // Who comes back by another way takes the place of who they were.
        let before: Vec<PeerId> = self.here.iter().filter(|(p, x)| **p != peer && x.id.as_deref() == Some(&h.id)).map(|(p, _)| *p).collect();
        for p in before {
            self.here.remove(&p);
        }
        let Some(player) = self.here.get_mut(&peer) else { return };
        let is_new = player.id.is_none();
        if !is_new {
            // They had lost us for a moment, and have to be told all of it again.
            *player = Player::new(player.greeting.clone());
        }
        player.id = Some(h.id.clone());
        match self.known.iter_mut().find(|k| k.id == h.id) {
            Some(k) => (k.name, k.seat) = (h.name.clone(), h.seat),
            None => self.known.push(Known { id: h.id.clone(), name: h.name.clone(), seat: h.seat }),
        }
        if is_new {
            self.is_news(format!("{} is here", h.name));
        }
    }

    /// Somebody can no longer be reached. Who it was, if they had said so.
    pub fn goes(&mut self, peer: PeerId) -> Option<Known> {
        let id = self.here.remove(&peer)?.id?;
        self.known(&id).cloned()
    }

    /// What they say that is the same with and without a village.
    pub fn hear(&mut self, peer: PeerId, word: Word) {
        let Some(p) = self.here.get_mut(&peer) else { return };
        match word {
            Word::Day { day } => p.day = p.day.max(Some(day)),
            Word::Pace { paused, speed } => (p.paused, p.speed) = (paused, speed),
            Word::Band(band) => {
                if p.band.is_none() && let Some(b) = band {
                    p.shown = DVec2::from_array(b.at);
                }
                p.band = band;
            }
            _ => {}
        }
    }

    pub fn has_paused(&self) -> bool {
        self.met().any(|p| p.paused)
    }

    /// The slowest of the speeds that they and the player want.
    pub fn slower(&self, speed: usize) -> usize {
        self.met().map(|p| p.speed).fold(speed, usize::min)
    }

    /// Why the days go by more slowly than the player wants, if others have them do so.
    pub fn holds_up(&self, speed: usize) -> Option<String> {
        let who = |does: &dyn Fn(&Player) -> bool| {
            let names: Vec<&str> = self.met().filter(|p| does(p)).filter_map(|p| Some(self.known(p.id.as_deref()?)?.name.as_str())).collect();
            (!names.is_empty()).then(|| (and(&names), names.len() > 1))
        };
        if let Some((names, many)) = who(&|p| p.paused) {
            return Some(format!("{names} {} paused", if many { "have" } else { "has" }));
        }
        who(&|p| p.speed < speed).map(|(names, many)| format!("{names} {} it slower", if many { "take" } else { "takes" }))
    }

    /// Every frame: how long it took (s).
    pub fn grow_older(&mut self, dt: f32) {
        self.news.iter_mut().for_each(|n| n.1 -= dt);
        self.news.retain(|n| n.1 > 0.0);
        for p in self.here.values_mut() {
            p.since += dt;
            if let Some(b) = p.band {
                let at = DVec2::from_array(b.at);
                // Who has come far meanwhile is not seen to run.
                let share = if p.shown.distance(at) > 200.0 { 1.0 } else { 1.0 - (-f64::from(dt) * 4.0).exp() };
                p.shown = p.shown.lerp(at, share);
            }
        }
    }

    /// Their bands, for the renderer, by the clock of people on screen.
    pub fn people(&self, people_s: f64) -> Vec<Citizen> {
        let of = |(n, p): (usize, &Player)| Some((n, p.band?, p.shown));
        let all = self.here.values().enumerate().filter_map(of);
        all.flat_map(|(n, b, at)| on_foot(at, DVec2::from_array(b.ahead), b.people.min(BAND_IDS), b.walking, people_s, FIRST_ID + BAND_IDS * n as u32)).collect()
    }

    /// Where all their bands are.
    pub fn bands(&self) -> Vec<DVec2> {
        self.met().filter_map(|p| p.band).map(|b| DVec2::from_array(b.at)).collect()
    }

    /// Where the band of the player with this seat is, if they lead one.
    pub fn band_at(&self, seat: u8) -> Option<DVec2> {
        let id = &self.at_seat(seat)?.id;
        self.met().find(|p| p.id.as_ref() == Some(id)).and_then(|p| p.band.map(|_| p.shown))
    }

    /// The names of their bands, where the player `knows` the land.
    pub fn overlay(&self, painter: &egui::Painter, pen: Pen, knows: impl Fn(DVec2) -> bool, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        for k in &self.known {
            if let Some(at) = self.band_at(k.seat).filter(|at| knows(*at)) {
                // Under them: there is a name over the player's own, who may be beside them.
                label_in(painter, pen, to_screen(at) + egui::vec2(0.0, 26.0), format!("{}'s band", k.name), colour(k.seat));
            }
        }
    }

    /// What they are to be told by who still leads a band.
    pub fn words_of_band(&mut self, now: (bool, usize), band: Walkers) -> Vec<(PeerId, Word)> {
        let mut out = Vec::new();
        for (peer, p) in &mut self.here {
            out.extend(p.hello.take().map(|w| (*peer, w)));
            if p.id.is_none() {
                continue;
            }
            p.tell_pace(now);
            if p.since >= BAND_S && p.told_band != Some(band) {
                (p.told_band, p.since) = (Some(band), 0.0);
                p.out.push(Word::Band(Some(band)));
            }
            out.extend(p.out.drain(..).map(|w| (*peer, w)));
        }
        out
    }

    pub fn is_news(&mut self, text: String) {
        self.news.push((text, NEWS_S));
        if self.news.len() > NEWS {
            self.news.remove(0);
        }
    }

    pub fn news(&self) -> impl Iterator<Item = &str> {
        self.news.iter().map(|n| n.0.as_str())
    }

    /// The list of all who play. `towns` tells how many somebody has.
    pub fn list(&mut self, ctx: &egui::Context, pen: Pen, corner: egui::Align2, gap: egui::Vec2, towns: impl Fn(&str) -> usize) {
        if !self.open {
            return;
        }
        card(ctx, pen, "players", corner, gap, 420.0, |ui| {
            heading(ui, pen, "", "Players", pen.p.ink);
            pen.space(ui, 6.0);
            let mut all: Vec<&Known> = self.known.iter().collect();
            all.sort_by_key(|k| (!self.is_here(&k.id), k.seat));
            let mut row = pen.row(ui, 40.0);
            swatch(&row, self.seat);
            row.left(30.0, format!("{} (you)", self.name), Face::Bold, 19.0, pen.p.ink);
            let most = ui.ctx().content_rect().height() * 0.5;
            egui::ScrollArea::vertical().max_height(most).show(ui, |ui| {
                for k in all {
                    let here = self.is_here(&k.id);
                    let mut row = pen.row(ui, 40.0);
                    let end = row.width();
                    swatch(&row, k.seat);
                    row.left(30.0, &k.name, Face::Bold, 19.0, if here { pen.p.ink } else { pen.p.dim });
                    let has = match towns(&k.id) {
                        0 if here => "leads a band".to_string(),
                        0 => "away".to_string(),
                        n if !here => format!("{}, away", ledger::many(n as u32, "town", "towns")),
                        n => ledger::many(n as u32, "town", "towns"),
                    };
                    row.right(end, has, Face::Text, 17.0, pen.p.dim);
                }
            });
            pen.space(ui, 8.0);
            if self.known.is_empty() {
                pen.words(ui, "Nobody else has joined yet.", Face::Italic, 16.0, pen.p.dim);
                pen.space(ui, 8.0);
            }
            let mut row = pen.bare_row(ui, 40.0);
            let end = row.width();
            if row.put(end - 100.0, egui::vec2(100.0, 32.0), egui::Button::new(pen.rich("Close", Face::Text, 17.0))).clicked() {
                self.open = false;
            }
            pen.space(ui, 8.0);
        });
    }
}

/// A player's colour at the start of a row.
pub fn swatch(row: &crate::style::Row, seat: u8) {
    let high = row.rect.height() * 0.4;
    let at = egui::Rect::from_center_size(row.at(10.0), egui::Vec2::splat(high));
    row.ui.painter().rect_filled(at, 0.0, colour(seat));
}

/// Who is in the lobby, one under another.
pub fn seated(ui: &mut egui::Ui, pen: Pen, all: &[Seated], me: &str) {
    egui::ScrollArea::vertical().max_height(310.0 * pen.k).show(ui, |ui| {
        for (n, s) in all.iter().enumerate() {
            let mut row = pen.row(ui, 38.0);
            let end = row.width();
            swatch(&row, s.seat);
            let you = if s.id == me { " (you)" } else { "" };
            row.left(30.0, format!("{}{you}", s.name), Face::Bold, 19.0, pen.p.ink);
            let (says, tone) = if n == 0 { ("host", Tone::Plain) } else if s.ready { ("ready", Tone::Good) } else { ("not ready yet", Tone::Fair) };
            row.right(end, says, Face::Italic, 17.0, pen.p.tone(tone));
        }
    });
}

/// "a, b and c".
fn and(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).into(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_short_and_cannot_pass_for_an_npc() {
        assert_eq!(tidy("  Ben   the (NPC) ").as_deref(), Some("Ben the NPC"));
        assert_eq!((tidy("npc"), tidy("()"), tidy("   ")), (None, None, None));
        assert_eq!(tidy("Štěpán O'Neill-Vučković").as_deref(), Some("Štěpán O'Neill-V"));
        assert!((0..50).all(|k| tidy(&some_name(k)).is_some()));
    }

    #[test]
    fn names_are_read_out_together() {
        assert_eq!([and(&["Sam"]), and(&["Sam", "Iulia"]), and(&["Sam", "Iulia", "Andrei"])], ["Sam", "Sam and Iulia", "Sam, Iulia and Andrei"]);
    }
}
