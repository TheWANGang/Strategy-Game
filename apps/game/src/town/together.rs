//! Playing with a friend, each on their own computer, in one world.
//!
//! Each has a game of their own: their band, and once it has settled the villages they found and
//! the neighbours that came with them. These go by the rules there and are saved there. What the
//! friend has is seen here as they tell of it in [`Word`]s: where their band walks, where they
//! settle, how their towns are in the evening of each day, and what has arrived. So nothing that a
//! player does has to wait for the other, and either can go on alone.
//!
//! A village is known to each by its number in their own county (`Village::theirs`).
//!
//! There is one clock. It goes as slowly as the slower of the two wants, and stands still while one
//! of them has paused. Whoever falls behind, as their window was covered, catches up at once, so
//! nobody has to wait for a computer. But who was away for longer than [`GAP`] days goes on from
//! where they left, with a calendar of their own: nobody finds their village run down.

use serde::{Deserialize, Serialize};
use sim::town::county::Shipment;

use super::*;
use crate::band::on_foot;
use crate::cdlod::{Citizen, RoadPlan};
use crate::style::Icon;

/// Behind the name of a village of the friend's.
const FRIENDS: &str = " (friend)";

/// Days that who comes back has missed and catches up with. If it is more the calendars differ.
const GAP: u64 = 12;

/// What one player's game tells the other's. Not `serde(tag)`: tables that go by number in a
/// [`Town`] cannot be read from inside that. Numbers of villages are those in the county of who
/// says it, unless it says otherwise.
#[derive(Serialize, Deserialize)]
pub enum Word {
    /// The first: who says it (`With::me`), and where their people are. Who comes new starts about
    /// so far from there (m), and knows as much of the land.
    Hello { me: String, at: [f64; 2], apart: f64, unknown: bool },
    /// There is a village.
    Village(Box<Settled>),
    /// How a town is now, and whether it is the player's own.
    Town { number: usize, town: Box<Town>, own: bool },
    /// It is the evening of this day.
    Day { day: u64 },
    /// Goods have arrived in a town of who hears it, by its number there.
    Goods { from: usize, to: usize, good: Good, amount: u32, costs: u32 },
    /// How fast who says it wants the days to go by.
    Pace { paused: bool, speed: usize },
    /// Where their band is, till it has settled.
    Band(Option<Walkers>),
}

/// A village, for the other game to lay out.
#[derive(Serialize, Deserialize)]
pub struct Settled {
    number: usize,
    name: String,
    pub hearth: [f64; 2],
    /// The village at the other end of the road that was made for it, and that road, from there.
    from: Option<(Whose, RoadPlan)>,
    own: bool,
    town: Town,
}

impl Settled {
    fn settled(&self) -> String {
        format!("Your friend has settled: {}", bare(&self.name))
    }

    /// What there is to say about it to who still leads a band.
    pub fn news(&self) -> Option<String> {
        self.own.then(|| self.settled())
    }
}

/// What happens while the friend is gone.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Apart {
    since: u64,
    /// What was on its way to them when they left, and has arrived. They get it when they are back.
    owed: Vec<Shipment>,
}

impl Apart {
    pub fn since(day: u64) -> Self {
        Self { since: day, owed: Vec::new() }
    }
}

/// The number of a village of who says it, or of who hears it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Whose {
    Mine(usize),
    Yours(usize),
}

/// A band as the other player sees it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Walkers {
    pub at: [f64; 2],
    pub ahead: [f64; 2],
    pub people: u32,
    pub walking: bool,
}

/// Whom a game is shared with, as it is saved with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct With {
    /// Made up for this game, so that the friend knows it again.
    pub me: String,
    /// The same of the friend's, once they have met.
    pub friend: Option<String>,
    pub room: String,
    pub signal: String,
    /// The room is open whenever the game is.
    pub open: bool,
    /// The player came by the friend's link.
    #[serde(default)]
    pub joined: bool,
}

impl With {
    /// Whether the link to this room leads back to this game. Not for who invited: they may be trying
    /// their own link in a second window.
    pub fn is_by_link_to(&self, room: &str) -> bool {
        self.joined && self.room == room
    }
}

/// The other player.
pub struct Friend {
    /// The last day they have told of, by their calendar, and how far that is ahead of ours.
    day: Option<u64>,
    ahead: Option<i64>,
    paused: bool,
    speed: usize,
    /// What they were last told of our own pace.
    told: Option<(bool, usize)>,
    /// What is said before all else.
    hello: Option<Word>,
    /// They have said who they are, so it is known which villages are theirs.
    met: bool,
    /// How many of our villages they know of, those of theirs counted as well.
    villages: usize,
    out: Vec<Word>,
    /// Their band, and where it is shown, which follows.
    band: Option<Walkers>,
    shown: DVec2,
    /// Our own as last told of, and how long ago (s).
    told_band: Option<Walkers>,
    since: f32,
    /// What they did last, to be read by the clock, and for how long still (s).
    news: Option<(String, f32)>,
}

/// How long it is to be read what the friend did (s).
const NEWS_S: f32 = 15.0;
/// How often the friend is told where the band is (s).
const BAND_S: f32 = 0.2;
/// People of the friend's band are numbered from here for the renderer.
const FIRST_ID: u32 = 8_300;

impl Friend {
    /// Somebody who has just come. `hello` is what they are told first.
    pub fn new(hello: Word) -> Self {
        Self {
            day: None,
            ahead: None,
            paused: false,
            speed: usize::MAX,
            told: None,
            hello: Some(hello),
            met: false,
            villages: 0,
            out: Vec::new(),
            band: None,
            shown: DVec2::ZERO,
            told_band: None,
            since: BAND_S,
            news: Some(("Your friend is here".into(), NEWS_S)),
        }
    }

    /// The last day they have told of.
    pub fn day(&self) -> Option<u64> {
        self.day
    }

    pub fn has_paused(&self) -> bool {
        self.paused
    }

    /// The slower one of the speeds that the two want.
    pub fn slower(&self, speed: usize) -> usize {
        speed.min(self.speed)
    }

    /// What they say that is the same with and without a village.
    pub fn hear(&mut self, word: Word) {
        match word {
            Word::Hello { .. } => self.met = true,
            Word::Day { day } => self.day = self.day.max(Some(day)),
            Word::Pace { paused, speed } => (self.paused, self.speed) = (paused, speed),
            Word::Band(band) => {
                if self.band.is_none() && let Some(b) = band {
                    self.shown = DVec2::from_array(b.at);
                }
                self.band = band;
            }
            _ => {}
        }
    }

    /// Every frame: how long it took (s).
    pub fn grow_older(&mut self, dt: f32) {
        self.since += dt;
        self.news = self.news.take().map(|(text, left)| (text, left - dt)).filter(|n| n.1 > 0.0);
        if let Some(b) = self.band {
            let at = DVec2::from_array(b.at);
            // Who has come far meanwhile is not seen to run.
            let share = if self.shown.distance(at) > 200.0 { 1.0 } else { 1.0 - (-f64::from(dt) * 4.0).exp() };
            self.shown = self.shown.lerp(at, share);
        }
    }

    /// Their band, for the renderer, by the clock of people on screen.
    pub fn people(&self, people_s: f64) -> Vec<Citizen> {
        let Some(b) = self.band else { return Vec::new() };
        on_foot(self.shown, DVec2::from_array(b.ahead), b.people, b.walking, people_s, FIRST_ID)
    }

    /// Where their band is, if they lead one.
    pub fn band_at(&self) -> Option<DVec2> {
        self.band.map(|_| self.shown)
    }

    pub fn overlay(&self, painter: &egui::Painter, pen: Pen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        if let Some(at) = self.band_at() {
            // Under them: there is a name over the player's own, who may be beside them.
            label(painter, pen, to_screen(at) + egui::vec2(0.0, 26.0), "Your friend's band".into(), Tone::Trade);
        }
    }

    /// What they are to be told by who still leads a band.
    pub fn words_of_band(&mut self, now: (bool, usize), band: Walkers) -> Vec<Word> {
        let mut out: Vec<Word> = self.hello.take().into_iter().collect();
        self.tell_pace(now);
        if self.since >= BAND_S && self.told_band != Some(band) {
            (self.told_band, self.since) = (Some(band), 0.0);
            self.out.push(Word::Band(Some(band)));
        }
        out.append(&mut self.out);
        out
    }

    fn tell_pace(&mut self, now: (bool, usize)) {
        if self.told.replace(now) != Some(now) {
            self.out.push(Word::Pace { paused: now.0, speed: now.1 });
        }
    }

    pub fn is_news(&mut self, text: String) {
        self.news = Some((text, NEWS_S));
    }

    pub fn news(&self) -> Option<&str> {
        self.news.as_ref().map(|n| n.0.as_str())
    }

    /// Why the days go by more slowly than the player wants, if the friend has them do so.
    pub fn holds_up(&self, speed: usize) -> Option<&'static str> {
        match () {
            () if self.paused => Some("Your friend has paused"),
            () if self.speed < speed => Some("Your friend takes it slower"),
            () => None,
        }
    }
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
    /// How things stand, and what a button for it does, for a game that is shared now or not.
    pub fn says(&self, shared: bool) -> (String, &'static str) {
        match self {
            _ if shared => ("You play together, each with a game of your own in one world. There is one clock, and it goes as slowly as the slower of you wants.".into(), "Stop sharing"),
            Self::Open { room, .. } => (format!("Waiting for your friend. The room is {room}. Come back here once you have sent the link: they only get in while the game is in front."), "Close the room"),
            Self::Failed(why) => (format!("That did not work: {why}."), "Try again"),
            Self::Alone => ("A friend can join you in this world, with a band of settlers of their own.".into(), "Invite a friend"),
        }
    }

    pub fn link(&self) -> Option<&str> {
        match self {
            Self::Open { link, .. } => link.as_deref(),
            _ => None,
        }
    }
}

/// The name of a village without whose it is.
pub(super) fn bare(name: &str) -> &str {
    name.trim_end_matches(NEIGHBOUR).trim_end_matches(FRIENDS)
}

fn named(name: &str, own: bool) -> String {
    format!("{}{}", bare(name), if own { FRIENDS } else { NEIGHBOUR })
}

/// The name of a village that was a friend's.
pub(super) fn on_its_own(name: &str) -> String {
    named(name, false)
}

impl TownPlay {
    pub fn is_shared(&self) -> bool {
        self.friend.is_some()
    }

    /// What there is of a friend's game for somebody who has not settled yet: only to look at.
    pub fn of_a_friend(laid: PlayedVillage, climate: Climate, v: Settled) -> Self {
        let village = Village { name: named(&v.name, v.own), theirs: Some(v.number), climate, dress: climate.into(), ..Village::new(0, laid, None) };
        Self::on(County::of_a_friend(v.town), village)
    }

    /// The village with that number at the friend's.
    fn of_theirs(&self, number: usize) -> Option<usize> {
        self.villages.iter().position(|v| v.theirs == Some(number))
    }

    /// The village at the other end of a new village's road, for the renderer and by its number
    /// here, and that road.
    pub fn road_to<'a>(&self, v: &'a Settled) -> Option<(usize, usize, &'a RoadPlan)> {
        let (whose, plan) = v.from.as_ref()?;
        let from = match *whose {
            Whose::Mine(n) => self.of_theirs(n)?,
            Whose::Yours(n) => n,
        };
        Some((self.villages.get(from)?.settlement, from, plan))
    }

    /// The friend tells of a village that is known already, as they have come back. False if it is
    /// a new one.
    pub fn knows_again(&mut self, v: &Settled) -> bool {
        let Some(k) = self.of_theirs(v.number) else { return false };
        if self.villages[k].hearth.distance(DVec2::from_array(v.hearth)) > 1.0 {
            // They have gone back to an older game, and settled elsewhere.
            self.villages[k].theirs = None;
            return false;
        }
        self.county.hand_over(k);
        self.is_now(k, v.town.clone(), v.own);
        true
    }

    /// The friend has a new village, laid out at the end of a road from a village here, or across
    /// the water.
    pub fn friend_settles(&mut self, laid: PlayedVillage, road: Option<(usize, Vec<DVec2>)>, climate: Climate, v: Settled) {
        let number = self.villages.len();
        let text = v.settled();
        self.county.add_friends(v.town, road.as_ref().map(|(from, line)| (*from, length_m(line))));
        self.add_village(laid, road);
        self.set_climate(climate);
        let village = &mut self.villages[number];
        (village.theirs, village.name) = (Some(v.number), named(&v.name, v.own));
        if v.own {
            if let Some(f) = &mut self.friend {
                f.is_news(text.clone());
            }
            self.tell(self.today(), text, Tone::Good);
        }
    }

    /// The first village of a player whose friend has settled before: what there was of the
    /// friend's game is part of this one from now on. `lanes` go from here to their settlements, and
    /// there is perhaps a road from one of those.
    pub fn takes_in(&mut self, far: Self, lanes: Vec<(usize, Vec<DVec2>)>, road: Option<(usize, Vec<DVec2>)>) {
        for (v, town) in far.villages.into_iter().zip(far.county.towns) {
            let number = self.villages.len();
            let new = road.as_ref().filter(|r| r.0 == v.settlement).map(|(_, line)| (0, line.iter().rev().copied().collect::<Vec<_>>()));
            let from = v.from.map(|(from, line)| (from + 1, line)).or(new);
            self.county.add_friends(town, from.as_ref().map(|(from, line)| (*from, length_m(line))));
            let between: Vec<_> = v.lanes.into_iter().map(|(to, line)| (to + 1, line)).collect();
            for (to, line) in &between {
                self.county.add_lane(*to, number, length_m(line));
            }
            self.villages.push(Village { from, lanes: between, ..v });
        }
        for (settlement, line) in lanes {
            if let Some(to) = self.villages.iter().position(|v| v.settlement == settlement) {
                self.county.add_lane(0, to, length_m(&line));
                self.villages[0].lanes.push((to, line));
            }
        }
        self.villages[0].name = self.free_name(0);
    }

    /// The first village begins on the day that it is for the friend.
    pub fn begins_on(&mut self, day: u64) {
        self.county.towns[0].tick = day;
    }

    /// Nobody holds up the other by settling.
    pub fn go_on_together(&mut self) {
        self.set_tempo(Tempo::RealTime);
        self.go_on(0);
    }

    /// The friend's villages that no road goes to from any other: a road to them joins the two.
    pub fn roots(&self) -> Vec<usize> {
        self.villages.iter().filter(|v| v.from.is_none() && v.theirs.is_some() && v.name.ends_with(FRIENDS)).map(|v| v.settlement).collect()
    }

    fn is_now(&mut self, village: usize, town: Town, own: bool) {
        self.county.picture(village, town);
        let v = &mut self.villages[village];
        v.name = named(&v.name, own);
    }

    /// The friend has gone. Their villages look after themselves until they are back.
    pub fn is_left_alone(&mut self) {
        if self.friend.take().is_none() {
            return;
        }
        self.on_their_own();
        self.apart = Some(Apart::since(self.today()));
        self.tell(self.today(), "Your friend has left. Their villages look after themselves till they are back".into(), Tone::Plain);
    }

    /// The friend's villages look after themselves.
    pub fn on_their_own(&mut self) {
        for k in 0..self.villages.len() {
            if self.county.take_back(k) {
                self.villages[k].name = on_its_own(&self.villages[k].name);
            }
        }
    }

    /// The friend has said who they are: the one of last time, who has their villages back, or
    /// somebody else, and those of who was here before are nobody's from now on.
    pub fn meets(&mut self, again: bool) {
        for s in self.apart.take().filter(|_| again).into_iter().flat_map(|a| a.owed) {
            self.passes_on(&s);
        }
        for (k, v) in self.villages.iter_mut().enumerate().filter(|(_, v)| v.theirs.is_some()) {
            if again {
                self.county.hand_over(k);
            } else {
                v.theirs = None;
            }
        }
    }

    /// What the friend's game tells this one. A [`Word::Village`] has to be laid out first.
    pub fn hear(&mut self, word: Word) {
        match word {
            Word::Town { number, mut town, own } => {
                let Some(k) = self.of_theirs(number) else { return };
                let ahead = self.friend.as_ref().and_then(|f| f.ahead).unwrap_or(0);
                town.tick = town.tick.saturating_add_signed(-ahead);
                self.is_now(k, *town, own);
            }
            Word::Goods { from, to, good, amount, costs } => {
                if self.county.arrives(to, good, amount, costs).is_ok() {
                    let whose = self.of_theirs(from).map_or("your friend", |k| self.villages[k].name.as_str());
                    let paid = if costs > 0 { format!(", for {}", coins(costs)) } else { ", a gift".into() };
                    let text = format!("{amount} {} came from {whose}{paid}", good_name(good).to_lowercase());
                    if let Some(f) = &mut self.friend {
                        f.is_news(text.clone());
                    }
                    self.write(to, text, Tone::Good);
                }
            }
            word => {
                let today = self.today();
                let Some(friend) = &mut self.friend else { return };
                friend.hear(word);
                if let (Some(day), None) = (friend.day, friend.ahead) {
                    let apart = day.cast_signed() - today.cast_signed();
                    friend.ahead = Some(if apart.unsigned_abs() > GAP { apart } else { 0 });
                }
            }
        }
    }

    /// What the friend should be told since the last call. `road` tells how the road to a
    /// settlement was laid.
    pub fn words(&mut self, road: impl Fn(usize) -> Option<RoadPlan>) -> Vec<Word> {
        let now = (self.paused, self.speed);
        let (today, all) = (self.today(), self.villages.len());
        let Some(friend) = &mut self.friend else { return Vec::new() };
        let mut out: Vec<Word> = friend.hello.take().into_iter().collect();
        if !friend.met {
            return out;
        }
        let known = std::mem::replace(&mut friend.villages, all);
        if friend.told_band.take().is_some() {
            friend.out.push(Word::Band(None));
        }
        friend.tell_pace(now);
        let mut rest = std::mem::take(&mut friend.out);
        // Their games have to know of a village before anything happens there.
        for k in (known..all).filter(|k| !self.county.is_friends(*k)) {
            out.push(Word::Village(Box::new(self.settled(k, &road))));
        }
        if known == 0 {
            out.push(Word::Day { day: today });
        }
        out.append(&mut rest);
        out
    }

    fn settled(&self, k: usize, road: impl Fn(usize) -> Option<RoadPlan>) -> Settled {
        let v = &self.villages[k];
        let whose = |n: usize| if self.county.is_friends(n) { self.villages[n].theirs.map(Whose::Yours) } else { Some(Whose::Mine(n)) };
        let plan = |line: Vec<DVec2>| road(v.settlement).unwrap_or_else(|| RoadPlan::along(&line));
        // A road between the two players' first villages was made for the one that came later, but
        // here each player's own is the first.
        let joined = || self.villages.iter().enumerate().find_map(|(n, o)| o.from.as_ref().filter(|f| f.0 == k && self.county.is_friends(n)).map(|f| (n, f.1.iter().rev().copied().collect())));
        let from = v.from.clone().or_else(joined).and_then(|(n, line)| Some((whose(n)?, plan(line))));
        Settled { number: k, name: bare(&v.name).into(), hearth: v.hearth.to_array(), from, own: self.county.is_players(k), town: self.county.towns[k].clone() }
    }

    /// Goods have come to a village of the friend's, who is told.
    fn passes_on(&mut self, s: &Shipment) {
        if let (Some(friend), Some(to)) = (&mut self.friend, self.villages[s.to].theirs) {
            friend.out.push(Word::Goods { from: s.from, to, good: s.good, amount: s.amount, costs: s.pays });
        }
    }

    /// In the evening of each day, with what has arrived somewhere.
    pub(super) fn tell_friend(&mut self, delivered: &[Shipment]) {
        let day = self.today();
        if let Some(apart) = &mut self.apart {
            let was_sent = |s: &&Shipment| day.saturating_sub(u64::from(s.days)) <= apart.since;
            let theirs = |s: &&Shipment| self.villages[s.to].theirs.is_some();
            apart.owed.extend(delivered.iter().filter(theirs).filter(was_sent).cloned());
        }
        for s in delivered {
            if self.county.is_friends(s.to) {
                self.passes_on(s);
            }
        }
        let Some(friend) = &mut self.friend else { return };
        for (number, town) in self.county.towns.iter().enumerate().filter(|(k, _)| !self.county.is_friends(*k)) {
            friend.out.push(Word::Town { number, town: Box::new(town.clone()), own: self.county.is_players(number) });
        }
        friend.out.push(Word::Day { day });
    }

    /// How many days the friend is ahead.
    pub(super) fn days_behind(&self) -> u64 {
        let of = |f: &Friend| Some(f.day?.checked_add_signed(-f.ahead?)?.saturating_sub(self.today()));
        self.friend.as_ref().and_then(of).unwrap_or(0)
    }

    pub(super) fn friend_has_paused(&self) -> bool {
        self.friend.as_ref().is_some_and(|f| f.paused)
    }

    /// The speed the days go by at: the slower one that somebody wants.
    pub(super) fn common_speed(&self) -> usize {
        self.friend.as_ref().map_or(self.speed, |f| f.slower(self.speed))
    }

    /// What the friend is doing that the player should know now.
    pub(super) fn friend_notes(&self) -> Vec<ledger::Note> {
        let news = self.friend.as_ref().and_then(Friend::news);
        let news = news.map(|text| ledger::Note { tone: Tone::Good, icon: Icon::Hall, text: text.into(), hint: String::new() });
        self.friend_note().into_iter().chain(news).collect()
    }

    fn friend_note(&self) -> Option<ledger::Note> {
        let text = self.friend.as_ref().filter(|_| !self.paused)?.holds_up(self.speed)?;
        Some(ledger::Note { tone: Tone::Plain, icon: Icon::Hall, text: text.into(), hint: "You share one clock. It goes as slowly as the slower of you wants".into() })
    }

    /// The names of the friend's villages, for who has none yet.
    pub fn names_overlay(&self, painter: &egui::Painter, pen: Pen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        for v in &self.villages {
            label(painter, pen, to_screen(v.hearth), v.name.clone(), Tone::Plain);
        }
    }
}

#[cfg(test)]
mod tests;
