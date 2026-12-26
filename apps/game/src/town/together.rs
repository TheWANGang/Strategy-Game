//! Playing the village game with a friend, each on their own computer.
//!
//! Whoever joins takes over a neighbour's village, across the water if there is one. Both have a county of their own with the
//! same villages under the same numbers, and tell each other in [`Word`]s what the other should
//! know: how their towns are in the evening of each day, and what has arrived. So nothing that a
//! player does has to wait for the other.
//!
//! There is one clock. It goes as slowly as the slower of the two wants, and stands still while one
//! of them has paused. Whoever falls behind, as their window was covered, catches up at once, so
//! nobody has to wait for a computer. The world does not stop for a player who has stepped away.

use serde::{Deserialize, Serialize};
use sim::town::county::Shipment;

use super::save::Save;
use super::*;
use crate::cdlod::RoadPlan;
use crate::net::client::WorldSpec;
use crate::style::Icon;

/// Behind the name of a village of the friend's.
const FRIENDS: &str = " (friend)";

/// What one player's game tells the other's. Not `serde(tag)`: tables that go by number in a
/// [`Town`] cannot be read from inside that.
#[derive(Serialize, Deserialize)]
pub enum Word {
    /// To who joins: the game as it is, and the number of the village that is theirs.
    Come { save: Box<Save>, village: usize },
    /// How a town of who says it is now.
    Town { number: usize, town: Box<Town> },
    /// It is the evening of this day.
    Day { day: u64 },
    /// Goods have arrived in a town of who hears it.
    Goods { from: usize, to: usize, good: Good, amount: u32, costs: u32 },
    /// How fast who says it wants the days to go by.
    Pace { paused: bool, speed: usize },
}

/// The other player.
pub(super) struct Friend {
    /// The last day they have told of.
    day: u64,
    paused: bool,
    speed: usize,
    /// What they were last told of our own pace.
    told: Option<(bool, usize)>,
    out: Vec<Word>,
    /// What they did last, to be read by the clock, and for how long still (s).
    news: Option<(String, f32)>,
}

/// How long it is to be read what the friend did (s).
const NEWS_S: f32 = 15.0;

impl Friend {
    fn new(day: u64) -> Self {
        Self { day, paused: false, speed: usize::MAX, told: None, out: Vec::new(), news: None }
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

/// The name of a village that was a friend's.
pub(super) fn on_its_own(name: &str) -> String {
    format!("{}{NEIGHBOUR}", name.trim_end_matches(NEIGHBOUR).trim_end_matches(FRIENDS))
}

impl TownPlay {
    pub fn is_shared(&self) -> bool {
        self.friend.is_some()
    }

    /// Whether the game is another player's, who keeps it.
    pub fn is_guest(&self) -> bool {
        self.guest
    }

    /// A friend is there: they take over a neighbour's village. What to tell them, or nothing if
    /// there is no village for them. `road` tells how the road to a settlement was laid.
    pub fn invite(&mut self, world: WorldSpec, wild: bool, road: impl Fn(usize) -> Option<RoadPlan>) -> Option<Word> {
        let village = self.county.for_a_friend().filter(|_| !self.is_shared())?;
        let save = Box::new(self.save(world, wild, road));
        self.county.hand_over(village);
        self.friend = Some(Friend::new(self.today()));
        self.is_a_friends(village);
        self.is_news(format!("A friend has come, and looks after {}", self.villages[village].name.trim_end_matches(FRIENDS)));
        self.write(village, "A friend looks after this village from now on. You can send each other goods".into(), Tone::Good);
        Some(Word::Come { save, village })
    }

    /// The game of a friend, as who takes over one of its villages has it. False if there is no
    /// such village.
    pub fn joins(&mut self, village: usize) -> bool {
        let Some(county) = self.county.seen_from(village) else { return false };
        let ours: Vec<usize> = (0..self.villages.len()).filter(|k| self.county.is_players(*k)).collect();
        self.county = county;
        let name = &mut self.villages[village].name;
        *name = name.trim_end_matches(NEIGHBOUR).to_string();
        for k in ours {
            self.is_a_friends(k);
        }
        (self.here, self.send_to) = (village, 0);
        (self.table, self.search, self.scout, self.left) = (None, Search::default(), None, None);
        (self.court, self.heard, self.watch) = Default::default();
        self.turns = Turns::default();
        self.scouting = Default::default();
        self.log.clear();
        self.bound.clear();
        self.rank = self.county.rank();
        self.friend = Some(Friend::new(self.today()));
        self.guest = true;
        self.write(village, "This village is yours from now on. Your friend has another".into(), Tone::Good);
        self.begin();
        true
    }

    fn is_a_friends(&mut self, village: usize) {
        let name = &mut self.villages[village].name;
        *name = format!("{}{FRIENDS}", name.trim_end_matches(NEIGHBOUR).trim_end_matches(FRIENDS));
    }

    /// The friend has gone. Their village looks after itself, and somebody can take it over again.
    pub fn is_left_alone(&mut self) {
        if self.friend.take().is_none() {
            return;
        }
        for k in 0..self.villages.len() {
            if self.county.take_back(k) {
                self.villages[k].name = on_its_own(&self.villages[k].name);
            }
        }
        self.tell(self.today(), "Your friend has left. Their village looks after itself".into(), Tone::Plain);
    }

    /// What the friend's game tells this one.
    pub fn hear(&mut self, word: Word) {
        let Some(friend) = &mut self.friend else { return };
        match word {
            Word::Come { .. } => {}
            Word::Town { number, town } => {
                if number < self.county.towns.len() {
                    self.county.picture(number, *town);
                }
            }
            Word::Day { day } => friend.day = friend.day.max(day),
            Word::Pace { paused, speed } => (friend.paused, friend.speed) = (paused, speed),
            Word::Goods { from, to, good, amount, costs } => {
                if self.county.arrives(to, good, amount, costs).is_ok() {
                    let whose = self.villages.get(from).map_or("your friend", |v| v.name.as_str());
                    let paid = if costs > 0 { format!(", for {}", coins(costs)) } else { ", a gift".into() };
                    let text = format!("{amount} {} came from {whose}{paid}", good_name(good).to_lowercase());
                    self.is_news(text.clone());
                    self.write(to, text, Tone::Good);
                }
            }
        }
    }

    /// What the friend should be told since the last call.
    pub fn words(&mut self) -> Vec<Word> {
        let now = (self.paused, self.speed);
        let Some(friend) = &mut self.friend else { return Vec::new() };
        if friend.told.replace(now) != Some(now) {
            friend.out.push(Word::Pace { paused: now.0, speed: now.1 });
        }
        std::mem::take(&mut friend.out)
    }

    /// In the evening of each day, with what has arrived somewhere.
    pub(super) fn tell_friend(&mut self, delivered: &[Shipment]) {
        let day = self.today();
        let Some(friend) = &mut self.friend else { return };
        for s in delivered.iter().filter(|s| self.county.is_friends(s.to)) {
            friend.out.push(Word::Goods { from: s.from, to: s.to, good: s.good, amount: s.amount, costs: s.pays });
        }
        for (number, town) in self.county.towns.iter().enumerate().filter(|(k, _)| !self.county.is_friends(*k)) {
            friend.out.push(Word::Town { number, town: Box::new(town.clone()) });
        }
        friend.out.push(Word::Day { day });
    }

    /// How many days the friend is ahead.
    pub(super) fn days_behind(&self) -> u64 {
        self.friend.as_ref().map_or(0, |f| f.day.saturating_sub(self.today()))
    }

    pub(super) fn friend_has_paused(&self) -> bool {
        self.friend.as_ref().is_some_and(|f| f.paused)
    }

    /// The speed the days go by at: the slower one that somebody wants.
    pub(super) fn common_speed(&self) -> usize {
        self.friend.as_ref().map_or(self.speed, |f| self.speed.min(f.speed))
    }

    fn is_news(&mut self, text: String) {
        if let Some(f) = &mut self.friend {
            f.news = Some((text, NEWS_S));
        }
    }

    /// Every frame: how long it took (s).
    pub(super) fn news_grows_old(&mut self, dt: f32) {
        if let Some(f) = &mut self.friend {
            f.news = f.news.take().map(|(text, left)| (text, left - dt)).filter(|n| n.1 > 0.0);
        }
    }

    /// What the friend is doing that the player should know now.
    pub(super) fn friend_notes(&self) -> Vec<ledger::Note> {
        let news = self.friend.as_ref().and_then(|f| f.news.as_ref());
        let news = news.map(|(text, _)| ledger::Note { tone: Tone::Good, icon: Icon::Hall, text: text.clone(), hint: String::new() });
        self.friend_note().into_iter().chain(news).collect()
    }

    /// Why the days go by more slowly than the player wants, if the friend has them do so.
    fn friend_note(&self) -> Option<ledger::Note> {
        let f = self.friend.as_ref().filter(|_| !self.paused)?;
        let text = match () {
            () if f.paused => "Your friend has paused",
            () if f.speed < self.speed => "Your friend takes it slower",
            () => return None,
        };
        Some(ledger::Note { tone: Tone::Plain, icon: Icon::Hall, text: text.into(), hint: "You share one clock. It goes as slowly as the slower of you wants".into() })
    }
}

#[cfg(test)]
mod tests;
