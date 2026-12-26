//! Playing with others, each on their own computer, in one world.
//!
//! Each has a game of their own: their band, and once it has settled the villages they found and
//! the neighbours that came with them. These go by the rules there and are saved there. What the
//! others have is seen here as they tell of it in [`Word`]s: where their bands walk, where they
//! settle, how their towns are in the evening of each day, and what has arrived. Each tells every
//! other. So nothing that a player does has to wait for anybody, and all can go on alone.
//!
//! A village is known to all by whose county it is in, and its number there ([`Whose`]).
//!
//! There is one clock. It goes as slowly as the slowest of them wants, and stands still while one
//! of them has paused. Whoever falls behind, as their window was covered, catches up at once, so
//! nobody has to wait for a computer. But who was away for longer than [`GAP`] days goes on from
//! where they left, with a calendar of their own: nobody finds their village run down.

use mesh::PeerId;
use serde::{Deserialize, Serialize};
use sim::town::county::Shipment;

use super::players::{Known, Others, Player};
use super::*;
use crate::cdlod::RoadPlan;
use crate::style::Icon;

/// Days that who comes back has missed and catches up with. If it is more the calendars differ.
const GAP: u64 = 12;

/// What one player's game tells another's. Not `serde(tag)`: tables that go by number in a
/// [`Town`] cannot be read from inside that. Numbers of villages are those in the county of who
/// says it, unless it says otherwise.
#[derive(Clone, Serialize, Deserialize)]
pub enum Word {
    /// The first.
    Hello(Hello),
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

/// Who somebody is, and where their people are. Who comes later starts at least so far from there
/// (m).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hello {
    /// `With::me`.
    pub id: String,
    pub name: String,
    pub seat: u8,
    pub at: [f64; 2],
    pub apart: f64,
}

/// A village, for the other game to lay out.
#[derive(Clone, Serialize, Deserialize)]
pub struct Settled {
    number: usize,
    name: String,
    pub hearth: [f64; 2],
    /// The village at the other end of the road that was made for it, and that road, from there.
    from: Option<(End, RoadPlan)>,
    own: bool,
    town: Town,
}

impl Settled {
    /// What there is to say about it, if it is a village of the player's who tells of it.
    pub fn news(&self, who: &str) -> Option<String> {
        self.own.then(|| format!("{who} has settled: {}", bare(&self.name)))
    }
}

/// What happens while another player is away.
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

/// A village of who says it by its number, or of somebody else.
#[derive(Clone, Debug, Serialize, Deserialize)]
enum End {
    Mine(usize),
    Of(String, usize),
}

/// A band as the others see it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Walkers {
    pub at: [f64; 2],
    pub ahead: [f64; 2],
    pub people: u32,
    pub walking: bool,
}

/// Whom a game is shared with, as it is saved with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct With {
    /// Made up for this game, so that the others know it again.
    pub me: String,
    /// What the player is called in it, and their seat.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub seat: u8,
    #[serde(default)]
    pub players: Vec<Known>,
    pub room: String,
    pub signal: String,
    /// The room is open whenever the game is.
    pub open: bool,
    /// The player came by somebody's link.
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

/// The name of a village without whose it is.
pub(super) fn bare(name: &str) -> &str {
    if name.ends_with(')') { name.rsplit_once(" (").map_or(name, |n| n.0) } else { name }
}

/// Whose village it is, that is not this player's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Whose {
    /// The player in whose county it is, and its number there.
    pub who: String,
    pub number: usize,
    /// They play it themselves. If not it is a neighbour of theirs.
    pub own: bool,
}

/// What a village of another player's is called.
fn named(name: &str, own: bool, whose: &str, here: bool) -> String {
    match (own, here) {
        (false, _) => format!("{}{NEIGHBOUR}", bare(name)),
        (true, true) => format!("{} ({whose})", bare(name)),
        (true, false) => format!("{} ({whose}, away)", bare(name)),
    }
}

impl TownPlay {
    pub fn is_shared(&self) -> bool {
        self.others.count() > 0
    }

    /// What there is of another player's game for somebody who has not settled yet: only to look at.
    pub fn of_another(laid: PlayedVillage, climate: Climate, v: Settled, who: &Known) -> Self {
        let whose = Whose { who: who.id.clone(), number: v.number, own: v.own };
        let village = Village { name: named(&v.name, v.own, &who.name, true), whose: Some(whose), climate, dress: climate.into(), ..Village::new(0, laid, None) };
        Self::on(County::of_another(v.town), village)
    }

    /// The village with that number at somebody's.
    fn of_theirs(&self, who: &str, number: usize) -> Option<usize> {
        self.villages.iter().position(|v| v.whose.as_ref().is_some_and(|w| w.who == who && w.number == number))
    }

    /// How many villages somebody plays.
    pub fn towns_of(&self, who: &str) -> usize {
        self.villages.iter().filter(|v| v.whose.as_ref().is_some_and(|w| w.own && w.who == who)).count()
    }

    /// The village at the other end of a new village's road, for the renderer and by its number
    /// here, and that road. `me` is this player, and `who` tells of the village.
    pub fn road_to<'a>(&self, v: &'a Settled, me: &str, who: &str) -> Option<(usize, usize, &'a RoadPlan)> {
        let (end, plan) = v.from.as_ref()?;
        let from = match end {
            End::Mine(n) => self.of_theirs(who, *n)?,
            End::Of(id, n) if id == me => *n,
            End::Of(id, n) => self.of_theirs(id, *n)?,
        };
        Some((self.villages.get(from)?.settlement, from, plan))
    }

    /// Somebody tells of a village that is known already, as they have come back. False if it is
    /// a new one.
    pub fn knows_again(&mut self, v: &Settled, who: &Known) -> bool {
        let Some(k) = self.of_theirs(&who.id, v.number) else { return false };
        if self.villages[k].hearth.distance(DVec2::from_array(v.hearth)) > 1.0 {
            // They have gone back to an older game, and settled elsewhere.
            self.villages[k].whose = Some(Whose { who: String::new(), number: 0, own: false });
            self.villages[k].name = named(&self.villages[k].name, false, "", false);
            self.county.take_back(k);
            return false;
        }
        self.county.hand_over(k);
        self.is_now(k, v.town.clone(), v.own, &who.name);
        true
    }

    /// Another player has a new village, laid out at the end of a road from a village here, or
    /// across the water.
    pub fn other_settles(&mut self, laid: PlayedVillage, road: Option<(usize, Vec<DVec2>)>, climate: Climate, v: Settled, who: &Known) {
        let number = self.villages.len();
        let text = v.news(&who.name);
        self.county.add_others(v.town, road.as_ref().map(|(from, line)| (*from, length_m(line))));
        self.add_village(laid, road);
        self.set_climate(climate);
        let village = &mut self.villages[number];
        village.name = named(&v.name, v.own, &who.name, true);
        village.whose = Some(Whose { who: who.id.clone(), number: v.number, own: v.own });
        if let Some(text) = text {
            self.others.is_news(text.clone());
            self.tell(self.today(), text, Tone::Good);
        }
    }

    /// The first village of a player when others have settled before: what there was of their games
    /// is part of this one from now on. `lanes` go from here to their settlements, and there is
    /// perhaps a road from one of those.
    pub fn takes_in(&mut self, far: Self, lanes: Vec<(usize, Vec<DVec2>)>, road: Option<(usize, Vec<DVec2>)>) {
        for (v, town) in far.villages.into_iter().zip(far.county.towns) {
            let number = self.villages.len();
            let new = road.as_ref().filter(|r| r.0 == v.settlement).map(|(_, line)| (0, line.iter().rev().copied().collect::<Vec<_>>()));
            let from = v.from.map(|(from, line)| (from + 1, line)).or(new);
            self.county.add_others(town, from.as_ref().map(|(from, line)| (*from, length_m(line))));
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
        // Whoever has left meanwhile.
        let gone: Vec<String> = self.others.known.iter().filter(|k| !self.others.is_here(&k.id)).map(|k| k.id.clone()).collect();
        for who in gone {
            self.is_away(&who);
        }
    }

    /// Who else is in the world of a village that has just begun.
    pub fn plays_with(&mut self, others: Others) {
        self.others = others;
        self.villages[0].name = self.free_name(0);
    }

    /// The first village begins on the day that it is for the others.
    pub fn begins_on(&mut self, day: u64) {
        self.county.towns[0].tick = day;
    }

    /// Nobody holds up the others by settling.
    pub fn go_on_together(&mut self) {
        self.set_tempo(Tempo::RealTime);
        self.go_on(0);
    }

    /// The others' villages that no road goes to from any other: a road to them joins them.
    pub fn roots(&self) -> Vec<usize> {
        self.villages.iter().filter(|v| v.from.is_none() && v.whose.as_ref().is_some_and(|w| w.own)).map(|v| v.settlement).collect()
    }

    /// How a town of somebody's is now.
    pub fn town_is(&mut self, who: &Known, number: usize, town: Town, own: bool) {
        if let Some(k) = self.of_theirs(&who.id, number) {
            self.is_now(k, town, own, &who.name);
        }
    }

    fn is_now(&mut self, village: usize, town: Town, own: bool, whose: &str) {
        self.county.picture(village, town);
        let v = &mut self.villages[village];
        v.name = named(&v.name, own, whose, true);
        if let Some(w) = &mut v.whose {
            w.own = own;
        }
    }

    /// The player whose town this is, if it is another's.
    pub(super) fn owner(&self, village: usize) -> Option<&Known> {
        let w = self.villages[village].whose.as_ref().filter(|w| w.own)?;
        self.others.known(&w.who)
    }

    /// Whether nothing is told of a village but its name, as another player has it. What stands
    /// there can be seen all the same.
    pub(super) fn is_closed(&self, village: usize) -> bool {
        self.villages[village].whose.as_ref().is_some_and(|w| w.own)
    }

    /// Whether that is so for what is turned to. From far off that is the player's own towns, whichever was last.
    pub(super) fn is_private(&self) -> bool {
        !self.is_at_all() && !self.desk.away && self.is_closed(self.here)
    }

    /// Somebody has gone. Their villages look after themselves until they are back.
    pub fn is_left_by(&mut self, peer: PeerId) {
        let Some(who) = self.others.goes(peer) else { return };
        self.is_away(&who.id);
        self.apart.insert(who.id, Apart::since(self.today()));
        let text = format!("{} has left. Their villages look after themselves till they are back", who.name);
        self.others.is_news(format!("{} has left", who.name));
        self.tell(self.today(), text, Tone::Plain);
    }

    /// Somebody's villages look after themselves.
    pub fn is_away(&mut self, who: &str) {
        for k in 0..self.villages.len() {
            if self.villages[k].whose.as_ref().is_some_and(|w| w.who == who) && self.county.take_back(k) {
                self.villages[k].name = self.name_alone(k);
            }
        }
    }

    /// What a village is called whose player is away.
    fn name_alone(&self, k: usize) -> String {
        let v = &self.villages[k];
        let owner = v.whose.as_ref().filter(|w| w.own).and_then(|w| self.others.known(&w.who));
        named(&v.name, owner.is_some(), owner.map_or("", |o| &o.name), false)
    }

    /// The names of all villages whose players are away, once it is known who they are.
    pub fn names_alone(&mut self) {
        for k in 0..self.villages.len() {
            if self.villages[k].whose.is_some() && !self.county.is_others(k) {
                self.villages[k].name = self.name_alone(k);
            }
        }
    }

    /// Somebody says who they are. Who has been here before has their villages back.
    fn meets(&mut self, peer: PeerId, h: &Hello) {
        self.others.hello(peer, h);
        for s in self.apart.remove(&h.id).into_iter().flat_map(|a| a.owed) {
            self.passes_on(&s);
        }
        for (k, v) in self.villages.iter().enumerate() {
            if v.whose.as_ref().is_some_and(|w| w.who == h.id) {
                self.county.hand_over(k);
            }
        }
    }

    /// What another's game tells this one. A [`Word::Village`] has to be laid out first.
    pub fn hear(&mut self, peer: PeerId, word: Word) {
        if let Word::Hello(h) = &word {
            return self.meets(peer, h);
        }
        let Some(who) = self.others.id_of(&peer).and_then(|id| self.others.known(id)).cloned() else { return };
        match word {
            Word::Town { number, mut town, own } => {
                let ahead = self.others.here.get(&peer).and_then(|p| p.ahead).unwrap_or(0);
                town.tick = town.tick.saturating_add_signed(-ahead);
                self.town_is(&who, number, *town, own);
            }
            Word::Goods { from, to, good, amount, costs } => {
                if self.county.arrives(to, good, amount, costs).is_ok() {
                    let whose = self.of_theirs(&who.id, from).map_or(who.name.as_str(), |k| self.villages[k].name.as_str());
                    let paid = if costs > 0 { format!(", for {}", coins(costs)) } else { ", a gift".into() };
                    let text = format!("{amount} {} came from {whose}{paid}", good_name(good).to_lowercase());
                    self.others.is_news(text.clone());
                    self.write(to, text, Tone::Good);
                }
            }
            word => {
                let today = self.today();
                self.others.hear(peer, word);
                        let Some(p) = self.others.here.get_mut(&peer) else { return };
                if let (Some(day), None) = (p.day, p.ahead) {
                    let apart = day.cast_signed() - today.cast_signed();
                    p.ahead = Some(if apart.unsigned_abs() > GAP { apart } else { 0 });
                }
            }
        }
    }

    /// What each of the others should be told since the last call. `road` tells how the road to a
    /// settlement was laid.
    pub fn words(&mut self, road: impl Fn(usize) -> Option<RoadPlan>) -> Vec<(PeerId, Word)> {
        let now = (self.paused, self.speed);
        let (today, all) = (self.today(), self.villages.len());
        let mut out: Vec<(PeerId, Word)> = Vec::new();
        for peer in self.others.peers() {
            let Some(p) = self.others.here.get_mut(&peer) else { continue };
            out.extend(p.hello.take().map(|w| (peer, w)));
            if p.id.is_none() {
                continue;
            }
            let known = std::mem::replace(&mut p.villages, all);
            if p.told_band.take().is_some() {
                p.out.push(Word::Band(None));
            }
            p.tell_pace(now);
            let rest = std::mem::take(&mut p.out);
            // Their games have to know of a village before anything happens there.
            for k in (known..all).filter(|k| self.villages[*k].whose.is_none()) {
                out.push((peer, Word::Village(Box::new(self.settled(k, &road)))));
            }
            if known == 0 {
                out.push((peer, Word::Day { day: today }));
            }
            out.extend(rest.into_iter().map(|w| (peer, w)));
        }
        out
    }

    fn settled(&self, k: usize, road: impl Fn(usize) -> Option<RoadPlan>) -> Settled {
        let v = &self.villages[k];
        let end = |n: usize| self.villages[n].whose.as_ref().map_or(End::Mine(n), |w| End::Of(w.who.clone(), w.number));
        let plan = |line: Vec<DVec2>| road(v.settlement).unwrap_or_else(|| RoadPlan::along(&line));
        // A road between two players' first villages was made for the one that came later, but
        // here each player's own is the first.
        let joined = || self.villages.iter().enumerate().find_map(|(n, o)| o.from.as_ref().filter(|f| f.0 == k && o.whose.is_some()).map(|f| (n, f.1.iter().rev().copied().collect())));
        let from = v.from.clone().or_else(joined).map(|(n, line)| (end(n), plan(line)));
        Settled { number: k, name: bare(&v.name).into(), hearth: v.hearth.to_array(), from, own: self.county.is_players(k), town: self.county.towns[k].clone() }
    }

    /// Goods have come to a village of somebody's, who is told.
    fn passes_on(&mut self, s: &Shipment) {
        let Some(w) = self.villages[s.to].whose.clone() else { return };
        if let Some(p) = self.others.here.values_mut().find(|p| p.id.as_ref() == Some(&w.who)) {
            p.out.push(Word::Goods { from: s.from, to: w.number, good: s.good, amount: s.amount, costs: s.pays });
        }
    }

    /// In the evening of each day, with what has arrived somewhere.
    pub(super) fn tell_others(&mut self, delivered: &[Shipment]) {
        let day = self.today();
        for s in delivered {
            if self.county.is_others(s.to) {
                self.passes_on(s);
                continue;
            }
            let apart = self.villages[s.to].whose.as_ref().and_then(|w| self.apart.get_mut(&w.who));
            if let Some(apart) = apart.filter(|a| day.saturating_sub(u64::from(s.days)) <= a.since) {
                apart.owed.push(s.clone());
            }
        }
        for p in self.others.here.values_mut().filter(|p| p.id.is_some()) {
            for (number, town) in self.county.towns.iter().enumerate().filter(|(k, _)| self.villages[*k].whose.is_none()) {
                p.out.push(Word::Town { number, town: Box::new(town.clone()), own: self.county.is_players(number) });
            }
            p.out.push(Word::Day { day });
        }
    }

    /// How many days the others are ahead.
    pub(super) fn days_behind(&self) -> u64 {
        let of = |p: &Player| Some(p.day?.checked_add_signed(-p.ahead?)?.saturating_sub(self.today()));
        self.others.here.values().filter_map(of).max().unwrap_or(0)
    }

    /// The speed the days go by at: the slowest one that somebody wants.
    pub(super) fn common_speed(&self) -> usize {
        self.others.slower(self.speed)
    }

    /// What the others did last.
    pub(super) fn news_notes(&self) -> Vec<ledger::Note> {
        self.others.news().map(|text| ledger::Note { tone: Tone::Good, icon: Icon::Community, text: text.into(), hint: String::new() }).collect()
    }

    /// What the others are doing that the player should know now.
    pub(super) fn others_notes(&self) -> Vec<ledger::Note> {
        let note = |tone, text: String, hint: &str| ledger::Note { tone, icon: Icon::Hall, text, hint: hint.into() };
        let holds_up = Some(self.speed).filter(|_| !self.paused).and_then(|s| self.others.holds_up(s));
        holds_up.into_iter().map(|text| note(Tone::Plain, text, "You share one clock. It goes as slowly as the slowest of you wants")).collect()
    }

    /// The names of the others' villages, for who has none yet.
    pub fn names_overlay(&self, painter: &egui::Painter, pen: Pen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        for v in &self.villages {
            label(painter, pen, to_screen(v.hearth), v.name.clone(), Tone::Plain);
        }
    }
}

#[cfg(test)]
mod tests;
