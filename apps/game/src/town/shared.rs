//! One realm run by several players. The first in the room is the host, and has the game; each guest
//! is given it as it is ([`super::save`]) and then plays a copy of it.
//!
//! - What a guest wants done ([`Wish`]) goes to the host, and is only looked at here for whether it
//!   could be. Nothing changes until it comes back.
//! - The host does what everybody wants, in the order that it comes in, and tells the guests of each
//!   thing done and each day that passes ([`Deed`]). They do the same in the same order, so all
//!   copies stay alike. With each day goes the host's `state_hash`, by which a guest finds out if
//!   its copy is not like it.
//! - What nobody orders is the host's to see to: the clock, where the settlers of mayors go, how far
//!   scouts see, and how the land of a new village lies.
//!
//! Every player has their own camera, ledger and log. How it all gets from one to the other is up to
//! `net::client`.

use serde::{Deserialize, Serialize};

use super::save::{Place, Save};
use super::turns::{Playing, Tempo};
use super::voyages::Bound;
use super::*;
use crate::cdlod::RoadPlan;

/// The host's seat, and that of somebody who plays alone.
pub const HOST: u8 = 0;

/// Something done in the host's game, for all others to do.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Deed {
    Order {
        /// The seat of who wanted it.
        by: u8,
        order: Order,
        /// Where settlers are bound for, if it sends some off by sea.
        bound: Option<Bound>,
        /// The village that was founded by it, if one was.
        place: Option<Place>,
    },
    /// A day passes, and this is the state after it.
    Day { hash: u64 },
    Clock(Clock),
}

/// Something that a guest wants done.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Wish {
    Order { order: Order, bound: Option<Bound> },
    /// A village founded from one, past another. The host lays it out.
    Village { from: usize, past: Option<usize>, hearth: [f64; 2], road: RoadPlan },
    Pause,
    GoOn { speed: usize },
    /// Starts a turn, or ends it.
    Next,
    Tempo(String),
}

/// How the days go by, which is the same for everybody.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clock {
    tempo: String,
    paused: bool,
    speed: usize,
    playing: Option<Playing>,
}

/// A village that a guest wants, for the host to lay out: the settlement its road comes from, its
/// hearth, and the road.
pub struct Wanted {
    pub settlement: usize,
    pub hearth: DVec2,
    pub road: RoadPlan,
}

/// Which end of a shared game this is, and what has to go to the other.
pub(super) enum Shared {
    Host {
        /// Each with the number of the village founded.
        done: Vec<(Deed, Option<usize>)>,
        /// The clock as the guests know it.
        clock: Option<Clock>,
        /// The village that a guest wants, till it is laid out: by whom, from where and past where.
        founds: Option<(u8, usize, Option<usize>)>,
    },
    Guest {
        seat: u8,
        wishes: Vec<Wish>,
        clock: Option<Clock>,
        /// The first day on which this copy was not like the host's.
        strayed: Option<u64>,
    },
}

/// A village as the renderer laid it out, for a deed that founds it.
pub struct LaidOut {
    pub village: PlayedVillage,
    pub road: Vec<DVec2>,
    pub climate: Climate,
}

impl TownPlay {
    pub fn day(&self) -> u64 {
        self.today()
    }

    pub fn is_shared(&self) -> bool {
        self.shared.is_some()
    }

    /// Whether the game is somebody else's, and this only a copy.
    pub fn is_guest(&self) -> bool {
        matches!(self.shared, Some(Shared::Guest { .. }))
    }

    pub(super) fn seat(&self) -> u8 {
        if let Some(Shared::Guest { seat, .. }) = &self.shared { *seat } else { HOST }
    }

    /// Others play along from now on.
    pub fn host(&mut self) {
        self.shared = Some(Shared::Host { done: Vec::new(), clock: None, founds: None });
    }

    /// From now on this is a game of its own.
    pub fn play_alone(&mut self) {
        if self.is_guest() {
            self.paused = true;
        }
        self.shared = None;
    }

    /// The host's game, on its villages as they were laid out here.
    pub fn join(seat: u8, save: Save, laid: Vec<(PlayedVillage, Vec<DVec2>, Climate)>, trees: impl Fn(DVec2) -> f64) -> Option<Self> {
        let county = save.county()?.clone();
        let mut play = Self::go_on_with(save, laid, trees)?;
        // Even if the land lies a little otherwise here: the host's word goes.
        play.county = county;
        // The host leads the scouts who are out.
        play.scouts_led_by_others();
        // The cards are secret, and the host's.
        play.table = None;
        play.shared = Some(Shared::Guest { seat, wishes: Vec::new(), clock: None, strayed: None });
        Some(play)
    }

    // The host's side.

    /// What has been done since the last time. `road` tells how the road to a settlement was laid.
    pub fn deeds(&mut self, road: impl Fn(usize) -> Option<RoadPlan>) -> Vec<Deed> {
        let now = self.clock_now();
        let Some(Shared::Host { done, clock, .. }) = &mut self.shared else { return Vec::new() };
        let mut out = std::mem::take(done);
        if clock.as_ref() != Some(&now) {
            *clock = Some(now.clone());
            out.push((Deed::Clock(now), None));
        }
        let mut told = Vec::new();
        for (mut deed, founded) in out {
            if let (Deed::Order { place, .. }, Some(k)) = (&mut deed, founded) {
                *place = self.villages.get(k).map(|v| Place::of(v, &road));
            }
            told.push(deed);
        }
        told
    }

    /// The clock for somebody who has just been given the game.
    pub fn clock_for_guest(&self) -> Deed {
        Deed::Clock(self.clock_now())
    }

    fn clock_now(&self) -> Clock {
        Clock { tempo: self.turns.tempo.name().into(), paused: self.paused || self.cards_wait(), speed: self.speed, playing: self.turns.playing.clone() }
    }

    /// Does what the guest in `seat` wants, or says why not. A village has to be laid out first:
    /// answer that with `founded`.
    pub fn grant(&mut self, seat: u8, wish: Wish) -> Result<Option<Wanted>, String> {
        match wish {
            Wish::Order { order, bound } => {
                let theirs = !matches!(order, Order::Found { .. } | Order::PlaceSettlers { .. } | Order::Settle { .. } | Order::Land { .. } | Order::TurnBack { .. } | Order::See { .. });
                if !theirs || matches!(order, Order::Embark { .. }) != bound.is_some() {
                    return Err("That is for the host to do".into());
                }
                // Tried out first, as nothing should be said of an order that cannot be.
                self.county.clone().obey(&order).map_err(|why| self.refused(why))?;
                self.carry_out(seat, order, bound).map_err(|why| self.refused(why))?;
            }
            Wish::Village { from, past, hearth, road } => {
                self.county.can_found(from).map_err(|why| self.refused(why.into()))?;
                let hearth = DVec2::from_array(hearth);
                let taken = self.villages.iter().map(|v| v.hearth).chain(self.claims()).any(|at| at.distance(hearth) < APART_M);
                let Some(next) = self.villages.get(past.unwrap_or(from)).filter(|_| !taken) else {
                    return Err("There is a village there already".into());
                };
                let settlement = next.settlement;
                if let Some(Shared::Host { founds, .. }) = &mut self.shared {
                    *founds = Some((seat, from, past));
                }
                return Ok(Some(Wanted { settlement, hearth, road }));
            }
            Wish::Pause => self.paused = true,
            Wish::GoOn { speed } => self.go_on(speed.min(self.speeds().len() - 1)),
            Wish::Next => self.next(),
            Wish::Tempo(name) => {
                if let Some(tempo) = Tempo::named(&name) {
                    self.set_tempo(tempo);
                }
            }
        }
        Ok(None)
    }

    /// Whose village is being founded, from where and past where, if a guest wants it.
    pub(super) fn founds_for_guest(&mut self) -> Option<(u8, usize, Option<usize>)> {
        if let Some(Shared::Host { founds, .. }) = &mut self.shared { founds.take() } else { None }
    }

    /// The village that was wanted cannot be there.
    pub fn no_room_for_guest(&mut self) -> String {
        self.founds_for_guest();
        "There is no room for a village there".into()
    }

    pub(super) fn has_done(&mut self, deed: Deed, founded: Option<usize>) {
        if let Some(Shared::Host { done, .. }) = &mut self.shared {
            done.push((deed, founded));
        }
    }

    /// The state for a guest to compare with. It takes a while to work out, so only if there are any.
    pub(super) fn day_done(&mut self) {
        if matches!(self.shared, Some(Shared::Host { .. })) {
            let hash = self.county.state_hash();
            self.has_done(Deed::Day { hash }, None);
        }
    }

    // The guests' side.

    pub(super) fn wish(&mut self, wish: Wish) {
        if let Some(Shared::Guest { wishes, .. }) = &mut self.shared {
            wishes.push(wish);
        }
    }

    /// What the player has wanted since the last time.
    pub fn wishes(&mut self) -> Vec<Wish> {
        if let Some(Shared::Guest { wishes, .. }) = &mut self.shared { std::mem::take(wishes) } else { Vec::new() }
    }

    /// A guest has chosen a place for a village next to the one turned to.
    pub fn wish_village(&mut self, hearth: DVec2, road: RoadPlan) {
        self.wish(Wish::Village { from: self.here, past: self.search.past, hearth: hearth.to_array(), road });
        self.put_tool_away();
    }

    /// The first day on which this copy was not like the host's, if there was one.
    pub fn strayed(&self) -> Option<u64> {
        if let Some(Shared::Guest { strayed, .. }) = &self.shared { *strayed } else { None }
    }

    /// Where the village lies that is founded by this deed: its hearth, the settlement its road comes
    /// from, and the road. Lay it out for `follow`.
    pub fn needs_laid<'a>(&self, deed: &'a Deed) -> Option<(DVec2, Option<(usize, &'a RoadPlan)>)> {
        let Deed::Order { place: Some(p), .. } = deed else { return None };
        let laid = p.lies();
        Some((laid.0, laid.1.and_then(|(k, road)| Some((self.villages.get(k)?.settlement, road)))))
    }

    /// Does what was done in the host's game. True if the player goes to a village that it founded.
    pub fn follow(&mut self, deed: Deed, laid: Option<LaidOut>) -> bool {
        match deed {
            Deed::Day { hash } => {
                self.owed = (self.owed - 1.0).max(0.0);
                self.live_a_day(Some(hash));
                // What a player's own watch over things does to the clock is not for all.
                self.keep_time();
                false
            }
            Deed::Clock(now) => {
                if let Some(Shared::Guest { clock, .. }) = &mut self.shared {
                    *clock = Some(now.clone());
                }
                self.turns.tempo = Tempo::named(&now.tempo).unwrap_or_default();
                self.turns.open &= now.playing.is_none();
                self.turns.playing = now.playing;
                self.keep_time();
                false
            }
            Deed::Order { by, order, bound, .. } => {
                let mine = by == self.seat();
                match self.carry_out(by, order.clone(), bound) {
                    Ok(Some(_)) => {
                        let Some(laid) = laid else {
                            self.stray();
                            return false;
                        };
                        self.move_in(&order, laid.village, laid.road, laid.climate, mine)
                    }
                    Ok(None) => false,
                    Err(_) => {
                        self.stray();
                        false
                    }
                }
            }
        }
    }

    /// The host did not do what the player wanted, and this is why.
    pub fn was_refused(&mut self, why: String) {
        self.refusal = Some(why);
    }

    fn keep_time(&mut self) {
        let Some(Shared::Guest { clock: Some(c), .. }) = &self.shared else { return };
        let (paused, speed) = (c.paused, c.speed);
        (self.paused, self.speed) = (paused, speed.min(self.speeds().len() - 1));
    }

    /// Whether this copy is still like the host's.
    pub(super) fn compare(&mut self, hash: u64) {
        if self.county.state_hash() != hash {
            self.stray();
        }
    }

    fn stray(&mut self) {
        let today = self.today();
        if let Some(Shared::Guest { strayed, .. }) = &mut self.shared {
            strayed.get_or_insert(today);
        }
    }
}

/// Two villages are never as near to each other (m).
const APART_M: f64 = 850.0;

#[cfg(test)]
mod tests {
    use super::super::save::tests::saved;
    use super::super::tests::{play_port, play_two, villages};
    use super::*;

    const BY_SEA: Bound = Bound::at(DVec2::new(5_000.0, 0.0));

    /// The host's game and that of a guest, with what goes from one to the other.
    struct Pair {
        host: TownPlay,
        guest: TownPlay,
        refused: Vec<String>,
    }

    fn laid(k: usize, hearth: DVec2) -> PlayedVillage {
        PlayedVillage { settlement: 20 + k, hearth, ..villages().0 }
    }

    fn sent<T: Serialize + serde::de::DeserializeOwned>(what: &T) -> T {
        serde_json::from_str(&serde_json::to_string(what).expect("can be written")).expect("can be read")
    }

    impl Pair {
        fn new(mut host: TownPlay) -> Self {
            host.host();
            host.paused = false;
            host.deeds(|_| None);
            let save = Save::read(&saved(&host).without_cards().text()).expect("a save");
            let lies = save.villages().into_iter().enumerate();
            let lies = lies.map(|(k, v)| (laid(k, v.hearth), v.from.map_or(Vec::new(), |_| vec![DVec2::ZERO, v.hearth]), Climate::default())).collect();
            let mut guest = TownPlay::join(1, save, lies, |_| 1.0).expect("a game");
            guest.follow(sent(&host.clock_for_guest()), None);
            assert!(guest.county == host.county);
            Self { host, guest, refused: Vec::new() }
        }

        /// What they want and do goes back and forth.
        fn post(&mut self) {
            for wish in self.guest.wishes() {
                match self.host.grant(1, sent(&wish)) {
                    Ok(Some(w)) => {
                        let v = PlayedVillage { settlement: 9, hearth: w.hearth, ..villages().0 };
                        self.host.founded(1, v, vec![DVec2::ZERO, w.hearth], Resources::default(), Climate::default(), |_| 1.0);
                    }
                    Ok(None) => {}
                    Err(why) => self.refused.push(why),
                }
            }
            for deed in self.host.deeds(|_| None) {
                let deed = sent(&deed);
                let new = self.guest.needs_laid(&deed).map(|(hearth, _)| hearth);
                let new = new.map(|hearth| LaidOut { village: laid(self.guest.villages.len(), hearth), road: vec![DVec2::ZERO, hearth], climate: Climate::default() });
                self.guest.follow(deed, new);
            }
            assert_eq!(self.guest.strayed(), None);
            assert!(self.guest.county == self.host.county);
            assert_eq!(self.guest.villages.len(), self.host.villages.len());
        }

        fn pass(&mut self, days: u32) {
            let to = self.host.today() + u64::from(days);
            while self.host.today() < to {
                self.host.paused = false;
                self.host.advance(REAL_DAY_S / 2.0);
                self.guest.advance(REAL_DAY_S / 2.0);
                self.host.end_moment();
                self.post();
            }
        }
    }

    #[test]
    fn a_guest_orders_and_both_see_it_done() {
        let mut p = Pair::new(play_two());
        p.pass(3);
        let build = |plot| Command::Build { plot: PlotId(plot), kind: BuildingKind::House };
        let free: Vec<u32> = p.host.plots().iter().map(|p| p.id()).filter(|id| p.host.town().building_on(*id).is_none()).map(|id| id.0).collect();
        p.guest.order_in(0, build(free[0]));
        assert!(p.guest.refusal.is_none(), "{:?}", p.guest.refusal);
        assert!(p.guest.town().building_on(PlotId(free[0])).is_none(), "not before the host has done it");
        p.host.order_in(0, build(free[1]));
        p.post();
        for t in [&p.host, &p.guest] {
            assert!(free[..2].iter().all(|k| t.county.towns[0].building_on(PlotId(*k)).is_some()));
        }
        // Both want the same plot, and one is first.
        p.guest.order_in(0, build(free[2]));
        p.host.order_in(0, build(free[2]));
        p.post();
        assert_eq!(p.refused.len(), 1);
        p.pass(30);
    }

    #[test]
    fn there_is_one_clock() {
        let mut p = Pair::new(play_two());
        p.guest.advance(REAL_DAY_S * 5.0);
        assert_eq!(p.guest.today(), p.host.today(), "only the host's days pass");
        p.guest.go_on(2);
        p.post();
        assert_eq!((p.host.speed, p.guest.speed, p.guest.paused), (2, 2, false));
        p.guest.pause_or_go_on();
        p.post();
        assert!(p.host.paused && p.guest.paused);
        p.guest.set_tempo(Tempo::STANDARD);
        p.post();
        p.guest.next();
        p.post();
        assert!(p.host.is_running() && p.guest.is_running());
        p.pass(12);
        assert_eq!(p.guest.turns.ended, p.host.turns.ended);
        p.guest.play_alone();
        assert!(p.guest.paused && !p.guest.is_shared());
    }

    #[test]
    fn a_guest_founds_a_village_and_the_host_lays_it_out() {
        let mut host = play_two();
        host.county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 16, Stock::new(640, 480, 160));
        let mut p = Pair::new(host);
        let (at, road) = (DVec2::new(3_000.0, 0.0), RoadPlan::along(&[DVec2::ZERO, DVec2::X]));
        p.guest.go_to(0);
        p.guest.wish_village(at, road.clone());
        p.post();
        assert_eq!((p.refused.len(), p.host.villages.len()), (0, 3), "{:?}", p.refused);
        assert_eq!((p.guest.here, p.host.here), (2, 0), "whoever founded it goes there");
        assert_eq!(p.guest.villages[2].hearth, at);
        p.guest.go_to(0);
        p.guest.wish_village(at + DVec2::X, road);
        p.post();
        assert_eq!((p.refused.len(), p.host.villages.len()), (1, 3), "it is taken");
        p.pass(5);
    }

    #[test]
    fn a_guests_settlers_go_by_sea() {
        let mut p = Pair::new(play_port());
        let order = Order::Embark { from: 0, seed: 1, metres: 3_000 };
        p.guest.bid_bound(order.clone(), Some(BY_SEA)).expect("they can go");
        assert!(p.guest.bound.is_empty());
        p.post();
        assert_eq!((p.guest.bound.len(), p.host.bound.len()), (1, 1), "{:?}", p.refused);
        while p.host.comes_ashore().is_none() {
            p.pass(1);
        }
        assert_eq!(p.guest.comes_ashore(), None, "the host sees to that");
        let v = PlayedVillage { settlement: 9, hearth: DVec2::new(5_000.0, 0.0), ..villages().0 };
        p.host.landed(1, Some(v), Resources::default(), Climate::default(), |_| 1.0);
        p.post();
        assert!(p.guest.bound.is_empty() && p.guest.villages.len() == 2);
        p.pass(3);
        p.guest.wish(Wish::Order { order, bound: None });
        p.post();
        assert_eq!(p.refused.len(), 1, "nobody would know where to");
    }

    #[test]
    fn guests_leave_to_the_host_what_nobody_orders() {
        let mut p = Pair::new(play_two());
        for order in [Order::See { at: (0, 0), radius_m: 9 }, Order::PlaceSettlers { town: 0, found: false }, Order::TurnBack { from: 0 }] {
            p.guest.wish(Wish::Order { order, bound: None });
        }
        p.post();
        assert_eq!(p.refused.len(), 3);
        // One that differs is found out.
        p.guest.county.towns[0].tick += 1;
        p.host.advance(REAL_DAY_S);
        for deed in p.host.deeds(|_| None) {
            p.guest.follow(deed, None);
        }
        assert!(p.guest.strayed().is_some());
    }
}
