//! Secret ambitions: how a game is won. Every seat is dealt [`DEALT`] cards at the start and keeps
//! [`KEPT`]. The first to fulfil all it kept ends the game. Until then a seat knows only its own
//! cards, and that a bell rings whenever anybody fulfils one.
//!
//! An experiment for the village demo. It departs from ADR 0021 (Proposed), which has no winner.
//! Most cards wait for rules that do not exist yet ([`Ambition::waits_for`]).

use serde::{Deserialize, Serialize};

use crate::ecs::{Entity, Fnv, Permille, Rng};
use crate::town::county::County;
use crate::town::season::Season;
use crate::town::{BuildingKind, Good, Need, SEASON_DAYS, Town, YEAR_DAYS};

pub const DEALT: usize = 4;
pub const KEPT: usize = 2;
/// The towns it takes for [`Ambition::OldVillage`].
pub const OLD_VILLAGE_TOWNS: usize = 5;
/// Of the people of one town, for [`Ambition::LetteredTown`], and how many must live there.
pub const LETTERED: Permille = Permille::new(900);
pub const LETTERED_PEOPLE: u32 = 50;
/// Keepers in a row, for [`Ambition::LongLine`].
pub const LONG_LINE: u32 = 3;
/// Winters in a row, for [`Ambition::FullLarder`], and how many of a town must have enough to eat, and
/// more than one kind of food, on each of their days.
pub const FULL_LARDER: u32 = 3;
pub const FED: Permille = Permille::new(900);
pub const EATS_WELL: Permille = Permille::new(500);
/// How many towns must grow in the year of [`Ambition::QuietHand`], and by how much.
pub const QUIET_TOWNS: usize = 2;
pub const QUIET_GROWTH: Permille = Permille::new(100);
/// How many of each card there are, enough for six seats. More are added for more.
const COPIES: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Suit {
    Hearth,
    Town,
    Realm,
}

impl Suit {
    pub const ALL: [Self; 3] = [Self::Hearth, Self::Town, Self::Realm];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Ambition {
    /// Every town eats well through [`FULL_LARDER`] winters running.
    FullLarder,
    /// The first houses still stand when there are [`OLD_VILLAGE_TOWNS`] towns.
    OldVillage,
    /// Nine in ten people of one town can read.
    LetteredTown,
    /// A great forest still stands with three towns around it.
    OldWood,
    /// One building that takes the stone of three towns.
    GreatWork,
    /// Three keepers in one hall, each taught by the one before.
    LongLine,
    /// One market has every good there is.
    FullMarket,
    /// [`QUIET_TOWNS`] towns grow in a year in which the player places nothing.
    QuietHand,
    /// Half the towns on the map live on goods the player carries.
    OpenRoad,
    /// Two villages in three follow the player for a year.
    SwornRealm,
    /// One road joins coast, forest, valley, hills and mountains.
    FiveLands,
    /// Two rivals settle a quarrel on the player's terms.
    Peacemaker,
}

impl Ambition {
    pub const ALL: [Self; 12] = [
        Self::FullLarder,
        Self::OldVillage,
        Self::LetteredTown,
        Self::OldWood,
        Self::GreatWork,
        Self::LongLine,
        Self::FullMarket,
        Self::QuietHand,
        Self::OpenRoad,
        Self::SwornRealm,
        Self::FiveLands,
        Self::Peacemaker,
    ];

    #[must_use]
    pub const fn suit(self) -> Suit {
        match self {
            Self::FullLarder | Self::OldVillage | Self::LetteredTown | Self::OldWood => {
                Suit::Hearth
            }
            Self::GreatWork | Self::LongLine | Self::FullMarket | Self::QuietHand => Suit::Town,
            Self::OpenRoad | Self::SwornRealm | Self::FiveLands | Self::Peacemaker => Suit::Realm,
        }
    }

    /// What the rules lack to tell whether a card is fulfilled, or `None` if they can. Whoever adds
    /// it takes the card out of here and into [`Ambition::is_fulfilled`].
    #[must_use]
    pub const fn waits_for(self) -> Option<&'static str> {
        match self {
            Self::FullLarder
            | Self::OldVillage
            | Self::LetteredTown
            | Self::LongLine
            | Self::FullMarket
            | Self::QuietHand => None,
            Self::OldWood => Some("forests that can be felled"),
            Self::GreatWork => Some("great buildings"),
            Self::OpenRoad => Some("towns that live on what others carry"),
            Self::SwornRealm => Some("villages that choose whom to follow"),
            Self::FiveLands => Some("roads the player lays"),
            Self::Peacemaker => Some("quarrels between realms"),
        }
    }

    /// Whether a realm has fulfilled this today. Always false while it waits for a rule.
    #[must_use]
    pub fn is_fulfilled(self, county: &County, realm: &Realm) -> bool {
        let towns = || realm.towns.iter().filter_map(|k| county.towns.get(*k));
        match self {
            Self::FullLarder => realm.larder.winters >= FULL_LARDER,
            Self::OldVillage => towns().count() >= OLD_VILLAGE_TOWNS && realm.first_stand(county),
            Self::LetteredTown => towns().any(is_lettered),
            Self::LongLine => towns().any(|t| t.hall().is_some_and(|h| h.line() >= LONG_LINE)),
            Self::FullMarket => towns().any(sells_everything),
            Self::QuietHand => realm.grew_in_quiet(county),
            _ => false,
        }
    }
}

fn eats_well(t: &Town) -> bool {
    t.need(Need::Food) >= FED && t.need(Need::Variety) >= EATS_WELL
}

fn is_lettered(t: &Town) -> bool {
    let people = t.population();
    people >= LETTERED_PEOPLE && t.educated() >= LETTERED.of(people)
}

fn sells_everything(t: &Town) -> bool {
    let stock = t.stock();
    t.finished(BuildingKind::TradingPost).next().is_some()
        && Good::ALL.into_iter().all(|g| stock.get(g) > 0)
}

fn today(county: &County) -> u64 {
    county.towns.first().map_or(0, |t| t.tick)
}

/// What a seat holds, as far as its ambitions ask.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Realm {
    /// The numbers of its towns in [`County::towns`].
    pub towns: Vec<usize>,
    /// The houses it began with, and the town each is in.
    first_houses: Vec<(usize, Entity)>,
    quiet: Option<Quiet>,
    larder: Larder,
}

/// How the winters went.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Larder {
    /// Those in a row, up to the last, in which every town ate well.
    winters: u32,
    /// The towns there were when this winter began, as long as all have eaten well. Those founded
    /// since have yet to settle in.
    this: Option<Vec<usize>>,
}

/// A stretch of days in which the player places nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Quiet {
    since: u64,
    /// The towns there were on the first day, and their people.
    towns: Vec<(usize, u32)>,
}

impl Realm {
    /// A realm at the start of the game: the houses that stand now are its first.
    #[must_use]
    pub fn new(county: &County, towns: Vec<usize>) -> Self {
        let houses = |k: &usize| {
            let k = *k;
            let of = county.towns.get(k).into_iter();
            of.flat_map(move |t| t.finished(BuildingKind::House).map(move |(e, _)| (k, e)))
        };
        let first_houses = towns.iter().flat_map(houses).collect();
        Self {
            towns,
            first_houses,
            quiet: None,
            larder: Larder::default(),
        }
    }

    /// In the evening of each day.
    fn note(&mut self, county: &County) {
        self.note_quiet(county);
        self.note_larder(county);
    }

    /// Whether everybody ate well on the day that is over, if it was one of winter.
    fn note_larder(&mut self, county: &County) {
        let Some(day) = today(county).checked_sub(1) else {
            return;
        };
        if Season::of(day) != Season::Winter {
            return;
        }
        let lived = |k: &usize| county.towns.get(*k).is_some_and(|t| t.population() > 0);
        if day % SEASON_DAYS == 0 {
            self.larder.this = Some(self.towns.iter().copied().filter(lived).collect());
        }
        let is_well = |k: &usize| {
            let held = self.towns.contains(k);
            !held || county.towns.get(*k).is_some_and(eats_well)
        };
        let all = self.larder.this.take();
        let all = all.filter(|all| !all.is_empty() && all.iter().all(is_well));
        if (day + 1) % SEASON_DAYS == 0 {
            self.larder.winters = all.map_or(0, |_| self.larder.winters + 1);
        } else {
            self.larder.this = all;
        }
    }

    /// A year of quiet starts again when the player places something, and when it is over.
    fn note_quiet(&mut self, county: &County) {
        let held = || {
            self.towns
                .iter()
                .filter_map(|k| Some((*k, county.towns.get(*k)?)))
        };
        let today = today(county);
        let placed = held().filter_map(|(_, t)| t.last_placed()).max();
        let goes_on =
            |q: &Quiet| placed.is_none_or(|day| day < q.since) && today <= q.since + YEAR_DAYS;
        if !self.quiet.as_ref().is_some_and(goes_on) {
            self.quiet = Some(Quiet {
                since: today,
                towns: held().map(|(k, t)| (k, t.population())).collect(),
            });
        }
    }

    fn grew_in_quiet(&self, county: &County) -> bool {
        let Some(q) = &self.quiet else { return false };
        let now = |k: usize| county.towns.get(k).map_or(0, Town::population);
        let grown = |(k, was): &&(usize, u32)| now(*k) > was + QUIET_GROWTH.of(*was);
        today(county) == q.since + YEAR_DAYS && q.towns.iter().filter(grown).count() >= QUIET_TOWNS
    }

    /// Whether none of the first houses has been taken down or made into something else.
    fn first_stand(&self, county: &County) -> bool {
        let stands = |(town, house): &(usize, Entity)| {
            let on = county
                .towns
                .get(*town)
                .and_then(|t| t.buildings.get(*house));
            on.is_some_and(|b| b.kind == BuildingKind::House)
        };
        !self.first_houses.is_empty() && self.first_houses.iter().all(stands)
    }
}

/// Why a seat could not keep two cards. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepError {
    UnknownSeat,
    /// It has kept its cards already.
    Kept,
    /// It was not dealt that card, or it asked for the same one twice.
    NotDealt(Ambition),
}

/// A card that was kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub ambition: Ambition,
    /// It stays so, whatever happens later.
    pub fulfilled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Hand {
    Dealt([Ambition; DEALT]),
    Kept([Card; KEPT]),
}

/// How a game ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ending {
    /// Somebody fulfilled all they kept.
    Fulfilled,
    /// Nobody had by the latest finish.
    TimeUp,
}

/// The cards on the table, one hand to each seat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ambitions {
    hands: Vec<Hand>,
    ending: Option<Ending>,
}

impl Ambitions {
    /// Deals to every seat: one card of each suit and one more, all different.
    #[must_use]
    pub fn deal(rng: &mut Rng, seats: usize) -> Self {
        // The last seats can be left with only copies of what they hold: then it is dealt again.
        let hands = loop {
            if let Some(hands) = try_deal(rng, seats) {
                break hands;
            }
        };
        Self {
            hands: hands.into_iter().map(Hand::Dealt).collect(),
            ending: None,
        }
    }

    #[must_use]
    pub fn seats(&self) -> usize {
        self.hands.len()
    }

    /// The cards a seat has yet to choose from.
    #[must_use]
    pub fn dealt(&self, seat: usize) -> Option<&[Ambition; DEALT]> {
        match self.hands.get(seat)? {
            Hand::Dealt(cards) => Some(cards),
            Hand::Kept(_) => None,
        }
    }

    /// A seat keeps two of its cards, and the others go back unseen.
    ///
    /// # Errors
    /// Returns why it cannot; the state is then unchanged.
    pub fn keep(&mut self, seat: usize, two: [Ambition; KEPT]) -> Result<(), KeepError> {
        let hand = self.hands.get_mut(seat).ok_or(KeepError::UnknownSeat)?;
        let Hand::Dealt(cards) = hand else {
            return Err(KeepError::Kept);
        };
        for (n, a) in two.iter().enumerate() {
            if !cards.contains(a) || two[..n].contains(a) {
                return Err(KeepError::NotDealt(*a));
            }
        }
        *hand = Hand::Kept(two.map(|ambition| Card {
            ambition,
            fulfilled: false,
        }));
        Ok(())
    }

    /// Chooses for a seat that nobody plays.
    pub fn keep_any(&mut self, seat: usize, rng: &mut Rng) {
        if let Some(mut cards) = self.dealt(seat).copied() {
            shuffle(&mut cards, rng);
            let kept = self.keep(seat, [cards[0], cards[1]]);
            debug_assert_eq!(kept, Ok(()));
        }
    }

    /// The cards a seat kept, for that seat alone. Others see them with [`Ambitions::shown`].
    #[must_use]
    pub fn hand(&self, seat: usize) -> Option<&[Card; KEPT]> {
        match self.hands.get(seat)? {
            Hand::Kept(cards) => Some(cards),
            Hand::Dealt(_) => None,
        }
    }

    /// A seat's cards as everybody sees them: not at all before the game has ended.
    #[must_use]
    pub fn shown(&self, seat: usize) -> Option<&[Card; KEPT]> {
        self.ending.and_then(|_| self.hand(seat))
    }

    /// Whether every seat has kept its cards.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.hands.iter().all(|h| matches!(h, Hand::Kept(_)))
    }

    /// Notes what was fulfilled in a day, by seat, all at the same moment. Returns how often the
    /// bell rings for it. Cards that a seat does not hold, or has fulfilled before, count for
    /// nothing, and so does everything before all are ready and after the end.
    pub fn fulfil(&mut self, done: &[(usize, Ambition)]) -> usize {
        if self.ending.is_some() || !self.is_ready() {
            return 0;
        }
        let mut rings = 0;
        for (seat, ambition) in done {
            let Some(Hand::Kept(cards)) = self.hands.get_mut(*seat) else {
                continue;
            };
            let open = |c: &&mut Card| c.ambition == *ambition && !c.fulfilled;
            if let Some(card) = cards.iter_mut().find(open) {
                card.fulfilled = true;
                rings += 1;
            }
        }
        if (0..self.seats()).any(|s| self.score(s) == KEPT) {
            self.ending = Some(Ending::Fulfilled);
        }
        rings
    }

    /// Looks at what every seat holds in the evening of a day. Returns how often the bell rings.
    pub fn judge(&mut self, county: &County, realms: &mut [Realm]) -> usize {
        let mut done = Vec::new();
        for (seat, realm) in realms.iter_mut().enumerate() {
            realm.note(county);
            let open = self
                .hand(seat)
                .into_iter()
                .flatten()
                .filter(|c| !c.fulfilled);
            let now = open.filter(|c| c.ambition.is_fulfilled(county, realm));
            done.extend(now.map(|c| (seat, c.ambition)));
        }
        self.fulfil(&done)
    }

    /// The latest finish: all turn their cards over. When that is, is for the game to say.
    pub fn time_up(&mut self) {
        if self.is_ready() {
            self.ending.get_or_insert(Ending::TimeUp);
        }
    }

    #[must_use]
    pub const fn ending(&self) -> Option<Ending> {
        self.ending
    }

    /// Who won, once it has ended: those with the most fulfilled, who share it. Nobody if none has
    /// fulfilled any.
    #[must_use]
    pub fn winners(&self) -> Vec<usize> {
        let most = (0..self.seats()).map(|s| self.score(s)).max().unwrap_or(0);
        if self.ending.is_none() || most == 0 {
            return Vec::new();
        }
        let won = |s: &usize| self.score(*s) == most;
        (0..self.seats()).filter(won).collect()
    }

    fn score(&self, seat: usize) -> usize {
        let cards = self.hand(seat).into_iter().flatten();
        cards.filter(|c| c.fulfilled).count()
    }

    /// A hash of the whole state, for checking that two copies agree.
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        let mut h = Fnv::new();
        for hand in &self.hands {
            match hand {
                Hand::Dealt(cards) => {
                    h.write_u8(0);
                    for a in cards {
                        h.write_u8(*a as u8);
                    }
                }
                Hand::Kept(cards) => {
                    h.write_u8(1);
                    for c in cards {
                        h.write_u8(c.ambition as u8);
                        h.write_u8(u8::from(c.fulfilled));
                    }
                }
            }
        }
        h.write_u8(match self.ending {
            None => 0,
            Some(Ending::Fulfilled) => 1,
            Some(Ending::TimeUp) => 2,
        });
        h.finish()
    }
}

fn try_deal(rng: &mut Rng, seats: usize) -> Option<Vec<[Ambition; DEALT]>> {
    let copies = COPIES.max(seats.div_ceil(3));
    let mut deck: Vec<Ambition> = (0..copies).flat_map(|_| Ambition::ALL).collect();
    shuffle(&mut deck, rng);
    let mut draw = |fits: &dyn Fn(Ambition) -> bool| {
        let at = deck.iter().position(|a| fits(*a))?;
        Some(deck.remove(at))
    };
    let mut hands = Vec::with_capacity(seats);
    for _ in 0..seats {
        let [a, b, c] = Suit::ALL.map(|s| draw(&|a| a.suit() == s));
        hands.push([a?, b?, c?]);
    }
    let mut out = Vec::with_capacity(seats);
    for [a, b, c] in hands {
        let last = draw(&|x| ![a, b, c].contains(&x))?;
        out.push([a, b, c, last]);
    }
    // So that where a card lies does not tell its suit.
    for hand in &mut out {
        shuffle(hand, rng);
    }
    Some(out)
}

fn shuffle<T>(all: &mut [T], rng: &mut Rng) {
    for n in (1..all.len()).rev() {
        let with = rng.below(u32::try_from(n + 1).unwrap_or(u32::MAX)) as usize;
        all.swap(n, with);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::town::{Command, Education, Ground, Plot, PlotId, Resources, Stock};

    /// A table of two at which both have kept their first two cards.
    fn table() -> Ambitions {
        let mut t = Ambitions::deal(&mut Rng::new(3), 2);
        for seat in 0..2 {
            let d = *t.dealt(seat).expect("a hand");
            assert_eq!(t.keep(seat, [d[0], d[1]]), Ok(()));
        }
        t
    }

    fn held(t: &Ambitions, seat: usize) -> [Ambition; KEPT] {
        t.hand(seat).expect("kept").map(|c| c.ambition)
    }

    #[test]
    fn every_hand_has_each_suit_and_no_card_twice() {
        for seed in 0..300 {
            for seats in [1, 2, 6, 12] {
                let t = Ambitions::deal(&mut Rng::new(seed), seats);
                let mut all = Vec::new();
                for seat in 0..seats {
                    let hand = t.dealt(seat).expect("a hand");
                    for s in Suit::ALL {
                        assert!(hand.iter().any(|a| a.suit() == s), "{hand:?} lacks {s:?}");
                    }
                    let mut once = hand.to_vec();
                    once.sort_unstable();
                    once.dedup();
                    assert_eq!(once.len(), DEALT, "{hand:?}");
                    all.extend(once);
                }
                let copies = COPIES.max(seats.div_ceil(3));
                for a in Ambition::ALL {
                    assert!(all.iter().filter(|b| **b == a).count() <= copies);
                }
            }
        }
    }

    #[test]
    fn the_same_seed_deals_the_same_and_others_do_not() {
        let deal = |seed| Ambitions::deal(&mut Rng::new(seed), 4);
        assert_eq!(deal(5).state_hash(), deal(5).state_hash());
        assert!((0..20).any(|s| deal(s) != deal(5)));
    }

    #[test]
    fn only_two_of_the_cards_dealt_can_be_kept_and_only_once() {
        let mut t = Ambitions::deal(&mut Rng::new(1), 2);
        let d = *t.dealt(0).expect("a hand");
        let other = Ambition::ALL.into_iter().find(|a| !d.contains(a));
        let other = other.expect("there are twelve");
        assert_eq!(t.keep(0, [d[0], other]), Err(KeepError::NotDealt(other)));
        assert_eq!(t.keep(0, [d[0], d[0]]), Err(KeepError::NotDealt(d[0])));
        assert_eq!(t.keep(7, [d[0], d[1]]), Err(KeepError::UnknownSeat));
        assert_eq!(t.keep(0, [d[3], d[1]]), Ok(()));
        assert_eq!(t.keep(0, [d[0], d[1]]), Err(KeepError::Kept));
        assert_eq!((t.dealt(0), held(&t, 0)), (None, [d[3], d[1]]));
        assert!(!t.is_ready());
        t.keep_any(1, &mut Rng::new(1));
        assert!(t.is_ready());
    }

    #[test]
    fn one_card_rings_the_bell_once_and_both_end_the_game() {
        let mut t = table();
        let [a, b] = held(&t, 0);
        assert_eq!(t.fulfil(&[(0, a)]), 1);
        assert_eq!(t.fulfil(&[(0, a)]), 0, "it was fulfilled before");
        assert_eq!((t.ending(), t.winners()), (None, vec![]));
        assert!(t.shown(0).is_none() && t.shown(1).is_none(), "still secret");
        assert_eq!(t.fulfil(&[(0, b)]), 1);
        assert_eq!(
            (t.ending(), t.winners()),
            (Some(Ending::Fulfilled), vec![0])
        );
        assert!(t.shown(1).is_some());
        let over = t.clone();
        let c = held(&t, 1)[0];
        assert_eq!(t.fulfil(&[(1, c)]), 0);
        t.time_up();
        assert_eq!(t, over, "nothing counts after the end");
    }

    #[test]
    fn those_who_finish_on_the_same_day_share_it() {
        let mut t = table();
        let done: Vec<_> = (0..2).flat_map(|s| held(&t, s).map(|a| (s, a))).collect();
        assert_eq!(t.fulfil(&done), 4);
        assert_eq!(t.winners(), [0, 1]);
    }

    #[test]
    fn at_the_latest_finish_one_fulfilled_beats_none() {
        let mut t = table();
        t.time_up();
        assert_eq!((t.ending(), t.winners()), (Some(Ending::TimeUp), vec![]));
        let mut t = table();
        let a = held(&t, 1)[0];
        t.fulfil(&[(1, a)]);
        t.time_up();
        assert_eq!(t.winners(), [1]);
    }

    #[test]
    fn nothing_counts_before_all_have_chosen() {
        let mut t = Ambitions::deal(&mut Rng::new(3), 2);
        t.keep_any(0, &mut Rng::new(1));
        let a = held(&t, 0)[0];
        assert_eq!(t.fulfil(&[(0, a)]), 0);
        t.time_up();
        assert_eq!(t.ending(), None);
    }

    fn plot(id: u32, ground: Ground) -> Plot {
        Plot {
            id: PlotId(id),
            ground,
            at: (i32::try_from(id).unwrap_or(0) * 20, 0),
            trees: Permille::ONE,
            within: None,
            spare_m2: 0,
        }
    }

    fn town(stock: Stock) -> Town {
        let plot = |id| plot(id, Ground::Village);
        Town::with(1, (1..10).map(plot), 8, stock)
    }

    fn plenty() -> Stock {
        let all = Good::ALL.into_iter();
        all.fold(Stock::default(), |s, g| s.with(g, 500))
    }

    #[test]
    fn a_full_market_takes_a_trading_post_and_some_of_every_good() {
        let with_post = |stock| {
            let mut c = County::new(town(stock));
            let build = Command::Build {
                plot: PlotId(5),
                kind: BuildingKind::TradingPost,
            };
            assert_eq!(c.towns[0].apply(&build), Ok(()));
            c
        };
        let finish = |mut c: County| {
            for (_, b) in c.towns[0].buildings.iter_mut() {
                b.work = b.kind.labour();
            }
            c
        };
        let full = |c: &County| Ambition::FullMarket.is_fulfilled(c, &Realm::new(c, vec![0]));
        assert!(!full(&with_post(plenty())), "it is not finished");
        assert!(full(&finish(with_post(plenty()))));
        assert!(!full(&finish(with_post(plenty().with(Good::Iron, 0)))));
    }

    #[test]
    fn the_old_village_takes_five_towns_and_the_very_first_houses() {
        let mut c = County::new(town(plenty()));
        let mut realm = Realm::new(&c, vec![0]);
        let old = |c: &County, r: &Realm| Ambition::OldVillage.is_fulfilled(c, r);
        for k in 1..OLD_VILLAGE_TOWNS {
            assert!(!old(&c, &realm), "{k} towns");
            c.towns.push(town(plenty()));
            realm.towns.push(k);
        }
        assert!(old(&c, &realm));
        let (_, house) = c.towns[0]
            .finished(BuildingKind::House)
            .next()
            .expect("a first house");
        let plot = c.towns[0].plots.get(house.plot).expect("its plot").id;
        assert_eq!(c.towns[0].apply(&Command::Demolish { plot }), Ok(()));
        let kind = BuildingKind::House;
        assert_eq!(c.towns[0].apply(&Command::Build { plot, kind }), Ok(()));
        for (_, b) in c.towns[0].buildings.iter_mut() {
            b.work = b.kind.labour();
        }
        assert!(!old(&c, &realm), "a new house is not a first one");
    }

    #[test]
    fn a_lettered_town_has_nine_in_ten_who_can_read() {
        let mut c = County::new(town(plenty()));
        c.towns[0].add_people(LETTERED_PEOPLE - 8);
        let realm = Realm::new(&c, vec![0]);
        let lettered = |c: &County| Ambition::LetteredTown.is_fulfilled(c, &realm);
        assert!(!lettered(&c));
        for (_, g) in c.towns[0].groups.iter_mut() {
            g.kind.education = Education::Basic;
        }
        assert!(lettered(&c));
        c.towns[0].add_people(LETTERED_PEOPLE / 5);
        assert!(!lettered(&c), "newcomers cannot read");
    }

    #[test]
    fn the_quiet_hand_takes_a_year_and_two_towns_that_grow() {
        let run = |placed_on: Option<u64>, grown: usize| {
            let mut c = County::new(town(plenty()));
            c.towns.push(town(plenty()));
            let mut realm = Realm::new(&c, vec![0, 1]);
            for day in 0..2 * YEAR_DAYS {
                if placed_on == Some(day) {
                    let (plot, kind) = (PlotId(6), BuildingKind::Church);
                    let build = Command::Build { plot, kind };
                    assert_eq!(c.towns[1].apply(&build), Ok(()));
                }
                for (k, t) in c.towns.iter_mut().enumerate() {
                    t.tick += 1;
                    if day % 10 == 5 && k < grown {
                        t.add_people(1);
                    }
                }
                realm.note(&c);
                if Ambition::QuietHand.is_fulfilled(&c, &realm) {
                    return Some(day);
                }
            }
            None
        };
        assert_eq!(run(None, 2), Some(YEAR_DAYS));
        assert_eq!(run(Some(20), 2), Some(20 + YEAR_DAYS));
        assert_eq!(run(None, 1), None, "one of them stays as it is");
    }

    #[test]
    fn a_full_larder_takes_three_winters_running_in_which_every_town_eats_well() {
        // Says when it was full, if a town goes hungry on one day.
        let run = |hungry_on: Option<u64>, founded_on: Option<u64>| {
            let mut c = County::new(town(plenty()));
            let mut realm = Realm::new(&c, vec![0]);
            for day in 0..6 * YEAR_DAYS {
                if founded_on == Some(day) {
                    c.towns.push(town(Stock::default()));
                    c.towns[1].tick = day;
                    realm.towns.push(1);
                }
                for (k, t) in c.towns.iter_mut().enumerate() {
                    t.tick += 1;
                    let starves = hungry_on == Some(day) || k == 1;
                    for (_, g) in t.groups.iter_mut() {
                        g.set_need(Need::Variety, Permille::new(600));
                        let fed = if starves { 500 } else { 1000 };
                        g.set_need(Need::Food, Permille::new(fed));
                    }
                }
                realm.note(&c);
                if Ambition::FullLarder.is_fulfilled(&c, &realm) {
                    return Some(day + 1);
                }
            }
            None
        };
        let winter = 3 * SEASON_DAYS;
        assert_eq!(run(None, None), Some(3 * YEAR_DAYS));
        assert_eq!(run(Some(winter - 1), None), Some(3 * YEAR_DAYS), "autumn");
        for day in [winter, winter + 5, YEAR_DAYS - 1] {
            assert_eq!(run(Some(day), None), Some(4 * YEAR_DAYS), "day {day}");
        }
        let third = 2 * YEAR_DAYS + winter;
        assert_eq!(run(None, Some(third + 1)), Some(3 * YEAR_DAYS), "too new");
        assert_eq!(run(None, Some(winter - 1)), None, "it is hungry for good");
    }

    #[test]
    fn a_card_that_waits_for_a_rule_is_never_fulfilled() {
        let c = County::new(town(plenty()));
        let realm = Realm::new(&c, vec![0]);
        for a in Ambition::ALL
            .into_iter()
            .filter(|a| a.waits_for().is_some())
        {
            assert!(!a.is_fulfilled(&c, &realm), "{a:?}");
        }
    }

    #[test]
    fn a_neighbour_left_to_itself_fulfils_nothing() {
        let ground = |id| {
            if id < 30 {
                Ground::Village
            } else {
                Ground::Field
            }
        };
        let plot = |id| plot(id, ground(id));
        let mut c = County::new(town(plenty()));
        c.add_neighbour(
            Town::settled(2, (1..60).map(plot), Resources::default()),
            800,
        );
        let mut realm = Realm::new(&c, vec![1]);
        for _ in 0..1_000 {
            c.step();
            realm.note(&c);
            for a in Ambition::ALL {
                assert!(
                    !a.is_fulfilled(&c, &realm),
                    "{a:?} on day {}",
                    c.towns[1].tick
                );
            }
        }
    }
}
