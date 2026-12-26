//! What each town thinks of the player. It leans one way or the other for reasons that can be
//! seen ([`County::why`]), and its loyalty follows a little every day. A town that has come to think
//! ill of the player drags its feet: decrees are not heeded, keepers take their time and half the
//! tax stays there. If it gets worse it says that it will leave, some turns ahead, and the days
//! until then only pass while its loyalty is not growing. Then it is a village of nobody's, which
//! trades with the player as a neighbour does. It can be won back, by the same reasons and with
//! goods, and comes back when the player will have it ([`County::welcome`]).
//!
//! The first town is the player's seat and never leaves, until a crown moves the seat to a capital
//! ([`super::crown`]). A kingdom's council hears a town before it goes, and can hold it back for a
//! while ([`super::council`]).
//!
//! Whatever else can change who holds a town, such as a battle, does so through
//! [`County::let_go`] and [`County::take`], and changes what a town thinks with [`County::stir`].

use serde::{Deserialize, Serialize};

pub use super::balance::loyalty::*;
use super::council::{HELD_DAYS, Matter};
use super::county::County;
use super::crown::Border;
use super::decrees::{Decree, Word};
use super::hall::{Duty, Hall};
use super::{Class, Good, Need, Town};
use crate::ecs::{Fnv, Permille, StateHash};

/// What the player's towns are together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Rank {
    #[default]
    Town,
    /// From [`CONFEDERATION`] towns.
    Confederation,
    /// Once the player has raised a crown.
    Kingdom,
}

/// How a town stands to the player, the worst first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Faith {
    /// It will leave unless something changes.
    Leaving,
    /// It drags its feet.
    Wavering,
    #[default]
    Steady,
}

/// Something that counts for or against the player in a town.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// What any town would think.
    Start,
    /// Whether everybody there is fed, warm and housed.
    Needs,
    Happiness,
    Tax,
    /// How far it is to the player's seat, or to the governor's.
    Distance,
    Governor,
    /// How often their governor or mayor was slighted.
    Grudge,
    /// What was decreed and is so there, less what is forbidden that they need.
    Decrees,
    /// Goods that the player's towns have sent.
    Goods,
    /// How much happier the player's towns are than a village that has left.
    OthersLives,
    /// What the council decided.
    Council,
    /// What the player's towns pay into their treasury.
    Dues,
    /// Food that goes from towns with plenty to those that are short of it.
    Stores,
    /// How closely the crown rules the region that the town is in.
    Rule,
    /// A capital with more than a town hall.
    Court,
    /// The great works, and what the town carries of the one under way.
    Works,
    /// The lasting laws of the kingdom.
    Laws,
    /// A border that keeps the merchants of a village that has left out, or tolls them.
    Border,
}

/// What a town has made up its mind about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// It drags its feet from now on.
    Wavers,
    /// It no longer does.
    Steadies,
    /// It will leave in so many days.
    Warns {
        days: u32,
    },
    /// It will stay after all.
    Relents,
    Left,
    /// It would come back, or no longer would.
    WouldReturn,
    ThinksAgain,
}

/// What a town and the player are to each other. The seat has none, nor does a neighbour who was
/// never the player's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Tie {
    town: usize,
    loyalty: Permille,
    /// For goods sent there. It wears off.
    thanks: Permille,
    faith: Faith,
    /// Days that have passed since it said it would leave.
    waited: u32,
    /// Days for which the council still holds it back, and whether it ever did since then.
    held: u32,
    was_held: bool,
    /// For what the council decided. It wears off.
    council: i32,
    /// It would come back.
    offers: bool,
}

impl Tie {
    pub(super) const fn is_of(&self, town: usize) -> bool {
        self.town == town
    }

    const fn new(town: usize, loyalty: Permille) -> Self {
        Self {
            town,
            loyalty,
            thanks: Permille::ZERO,
            faith: Faith::Steady,
            waited: 0,
            held: 0,
            was_held: false,
            council: 0,
            offers: false,
        }
    }
}

/// `by` points more or less, as far as there are.
fn moved(p: Permille, by: i32) -> Permille {
    let to = (i32::from(p.get()) + by).clamp(0, 1000);
    Permille::new(u16::try_from(to).unwrap_or(0))
}

fn points(p: Permille) -> i32 {
    i32::from(p.get())
}

fn for_happiness(over: i32) -> i32 {
    let each = if over < 0 { PER_UNHAPPY } else { PER_HAPPY };
    over * each / 10
}

impl Town {
    /// The share that is taken of what people save, over everybody who lives here.
    pub(super) fn usual_tax(&self) -> Permille {
        let of = |c: Class| u64::from(self.tax(c).get()) * u64::from(self.of_class(c));
        let sum: u64 = Class::ALL.into_iter().map(of).sum();
        let mean = sum.checked_div(u64::from(self.population())).unwrap_or(0);
        Permille::new(u16::try_from(mean).unwrap_or(1000))
    }

    /// From now on it answers to nobody. Whoever keeps the hall sees to everything.
    fn goes_its_own_way(&mut self) {
        self.forget_settlers();
        self.hears(Word::default());
        if self.keeper().is_none() {
            let first = self.hall().and_then(|h| h.candidates().first());
            if let Some(name) = first.map(|p| p.name) {
                _ = self.appoint(name);
            }
        }
        _ = self.guide(None);
        for duty in Duty::ALL {
            _ = self.hand_over(duty, true);
        }
    }
}

impl County {
    /// What the player's towns are together. Those where nobody lives do not count.
    #[must_use]
    pub fn rank(&self) -> Rank {
        self.rank_now()
    }

    /// How many days a turn has, so that a warning is some turns long however long they are.
    pub fn set_turn_days(&mut self, days: u32) {
        self.turn_days = days;
    }

    /// Days between a town saying that it will leave and its going.
    #[must_use]
    pub fn warning_days(&self) -> u32 {
        LEAST_WARNING_DAYS.max(self.turn_days.saturating_mul(WARNING_TURNS))
    }

    fn tie(&self, town: usize) -> Option<&Tie> {
        self.ties.iter().find(|t| t.town == town)
    }

    fn tie_mut(&mut self, town: usize) -> Option<&mut Tie> {
        if town == self.seat() || town >= self.towns.len() {
            return None;
        }
        let at = self.ties.iter().position(|t| t.town == town);
        let at = at.or_else(|| {
            self.is_players(town).then(|| {
                self.ties.push(Tie::new(town, FIRST_LOYALTY));
                self.ties.len() - 1
            })
        })?;
        self.ties.get_mut(at)
    }

    /// How loyal a town is, or what a village that has left thinks of the player. None for the
    /// player's seat, and for a neighbour who was never theirs.
    #[must_use]
    pub fn loyalty(&self, town: usize) -> Option<Permille> {
        let new = (town != self.seat() && self.is_players(town)).then_some(FIRST_LOYALTY);
        self.tie(town).map(|t| t.loyalty).or(new)
    }

    /// How one of the player's towns stands to them.
    #[must_use]
    pub fn faith(&self, town: usize) -> Faith {
        let own = self.tie(town).filter(|_| self.is_players(town));
        own.map_or(Faith::Steady, |t| t.faith)
    }

    /// In how many days a town leaves if its loyalty goes on not growing.
    #[must_use]
    pub fn leaves_in(&self, town: usize) -> Option<u32> {
        let is_leaving = self.faith(town) == Faith::Leaving;
        let tie = self.tie(town).filter(|_| is_leaving)?;
        let mut heard = self.matters().iter();
        let heard = heard.find(|b| b.matter == Matter::Leave(town));
        let days = match heard {
            _ if tie.held > 0 => tie.held,
            Some(b) => u32::try_from(b.until.saturating_sub(self.today())).unwrap_or(0),
            None => self.warning_days().saturating_sub(tie.waited),
        };
        Some(days.max(1))
    }

    /// Whether a village was the player's and is not now.
    #[must_use]
    pub fn has_left(&self, town: usize) -> bool {
        self.tie(town).is_some() && !self.is_players(town)
    }

    /// Whether a village that has left would come back.
    #[must_use]
    pub fn would_return(&self, town: usize) -> bool {
        self.has_left(town) && self.tie(town).is_some_and(|t| t.offers)
    }

    /// What counts for and against the player in a town, in thousandths, the most first after
    /// [`Reason::Start`]. Nothing for a town without [loyalty](County::loyalty).
    #[must_use]
    pub fn why(&self, town: usize) -> Vec<(Reason, i32)> {
        if self.loyalty(town).is_none() {
            return Vec::new();
        }
        let thanks = self.tie(town).map_or(0, |t| points(t.thanks));
        let mut all = if self.is_players(town) {
            let t = &self.towns[town];
            let basic = [Need::Food, Need::Warmth, Need::Shelter];
            let worst = basic.map(|n| points(t.need(n))).into_iter().min();
            let lacks = WELL_KEPT - worst.unwrap_or(0);
            let needs = -lacks.max(0) * NEGLECT / WELL_KEPT;
            let tax = points(t.usual_tax()) - FAIR_TAX;
            let tax = if tax > 0 {
                -(tax * PER_TAX_ABOVE).min(MOST_FOR_TAX)
            } else {
                -tax * PER_TAX_BELOW
            };
            let (dues, stores) = self.for_charter(town);
            vec![
                (Reason::Dues, dues),
                (Reason::Stores, stores),
                (Reason::Rule, self.for_rule(town)),
                (Reason::Court, self.for_court()),
                (Reason::Works, self.for_works(town)),
                (Reason::Laws, self.for_laws(town)),
                (Reason::Needs, needs),
                (
                    Reason::Happiness,
                    for_happiness(points(t.happiness()) - CONTENT),
                ),
                (Reason::Tax, tax),
                (Reason::Governor, self.for_governor(town)),
                (Reason::Grudge, self.for_grudge(town)),
                (Reason::Decrees, self.for_decrees(town)),
                (Reason::Goods, thanks / 2),
                (Reason::Council, self.tie(town).map_or(0, |t| t.council)),
            ]
        } else {
            let better = points(self.own_happiness()) - points(self.towns[town].happiness());
            let better = (better / 2).clamp(-MOST_FOR_LIVES, MOST_FOR_LIVES);
            let border = match self.border() {
                Border::Open => 0,
                Border::Toll => -FOR_TOLL,
                Border::Closed => -FOR_CLOSED,
            };
            vec![
                (Reason::OthersLives, better),
                (Reason::Goods, thanks),
                (Reason::Border, border),
            ]
        };
        all.push((Reason::Distance, -self.for_distance(town)));
        all.retain(|(_, by)| *by != 0);
        all.sort_by_key(|(_, by)| std::cmp::Reverse(by.abs()));
        let start = if self.is_players(town) {
            START
        } else {
            START_ONCE_LEFT
        };
        all.insert(0, (Reason::Start, start));
        all
    }

    /// Where the loyalty of a town goes as things are.
    #[must_use]
    pub fn leans_to(&self, town: usize) -> Permille {
        moved(
            Permille::ZERO,
            self.why(town).into_iter().map(|w| w.1).sum(),
        )
    }

    /// The average happiness of everybody in the player's towns.
    pub(super) fn own_happiness(&self) -> Permille {
        let own = self
            .share_with(self.seat())
            .into_iter()
            .map(|k| &self.towns[k]);
        let of = |t: &Town| (u64::from(t.population()), u64::from(t.happiness().get()));
        let (n, sum) = own
            .map(of)
            .fold((0, 0), |(n, sum), (m, h)| (n + m, sum + m * h));
        let mean = sum.checked_div(n).unwrap_or(0);
        Permille::new(u16::try_from(mean).unwrap_or(1000))
    }

    fn for_distance(&self, town: usize) -> i32 {
        // What no road goes to is as far as can be.
        let from = |seat: usize| self.away(seat, town).unwrap_or(u32::MAX);
        let cost = |metres: u32| {
            let far = metres.saturating_sub(NEAR_M).saturating_mul(PER_KM) / 1000;
            i32::try_from(far).unwrap_or(MOST_FOR_DISTANCE)
        };
        // A regional capital is nearer still.
        let part = if self.region_of(town).is_some() { 4 } else { 2 };
        let governed = self.governed_from(town).map(|seat| cost(from(seat)) / part);
        let far = cost(from(self.seat()));
        governed.map_or(far, |g| g.min(far)).min(MOST_FOR_DISTANCE)
    }

    fn for_governor(&self, town: usize) -> i32 {
        let hall = self
            .governed_from(town)
            .and_then(|seat| self.towns[seat].hall());
        hall.map_or(0, |h: &Hall| {
            let like = |t| h.keeper().is_some_and(|k| k.is(t));
            let liked = LIKED.iter().filter(|(t, _)| like(*t));
            let wing = if h.wing() == Permille::ONE { WING } else { 0 };
            GOVERNED + wing + liked.map(|(_, by)| by).sum::<i32>()
        })
    }

    fn for_decrees(&self, town: usize) -> i32 {
        let t = &self.towns[town];
        let of = |d: Decree| match d {
            // What is taken is a reason of its own.
            Decree::Tax(_) => 0,
            Decree::StayHome if t.is_full() => -SHUT_IN,
            _ if t.does(d) == Some(true) => PROVIDED,
            _ => 0,
        };
        self.decrees().iter().map(|s| of(s.decree)).sum()
    }

    /// How much of a good a town has use for and does not have, or asks for.
    pub(super) fn lacks(&self, town: usize, good: Good) -> u32 {
        let t = &self.towns[town];
        let short = t.uses(good).saturating_sub(t.stock().get(good));
        let asked = self.request(town, good).map_or(0, |r| r.amount);
        short.max(asked)
    }

    /// Goods from one of the player's towns have come that it was short of.
    pub(super) fn is_thanked(&mut self, town: usize, amount: u32) {
        if let Some(t) = self.tie_mut(town) {
            let more = amount.saturating_mul(PER_GOOD).min(1000);
            let thanks = t.thanks.saturating_add(Permille::ratio(more, 1000));
            t.thanks = thanks.min(MOST_THANKS);
        }
    }

    /// A day of thinking in every town. Returns what they have made up their minds about, and
    /// those whose warning is over.
    pub(super) fn think(&mut self) -> (Vec<(usize, Change)>, Vec<usize>) {
        let (mut out, mut would_leave) = (Vec::new(), Vec::new());
        let warning = self.warning_days();
        for k in 0..self.towns.len() {
            let own = self.is_players(k);
            let to = self.leans_to(k);
            let lived = self.towns[k].population() > 0;
            let Some(t) = self.tie_mut(k).filter(|_| lived) else {
                continue;
            };
            let was = t.loyalty;
            t.thanks = t.thanks.saturating_sub(THANKS_WEAR);
            t.council -= t.council.signum();
            t.loyalty = to.clamp(was.saturating_sub(WANES), was.saturating_add(GROWS));
            if !own {
                let offers = t.loyalty >= if t.offers { STILL_RETURNS } else { RETURNS };
                if offers != t.offers {
                    t.offers = offers;
                    let is = if offers {
                        Change::WouldReturn
                    } else {
                        Change::ThinksAgain
                    };
                    out.push((k, is));
                }
                continue;
            }
            let grows = t.loyalty > was;
            let before = t.faith;
            t.faith = match before {
                Faith::Leaving if t.loyalty < RELENTS => Faith::Leaving,
                _ if t.loyalty < LEAVES => Faith::Leaving,
                Faith::Steady if t.loyalty >= WAVERS => Faith::Steady,
                _ if t.loyalty >= STEADIES => Faith::Steady,
                _ => Faith::Wavering,
            };
            match (before, t.faith) {
                (Faith::Leaving, Faith::Leaving) => {
                    if t.held > 0 {
                        t.held -= 1;
                        continue;
                    }
                    t.waited = warning.min(t.waited + u32::from(!grows));
                    if t.was_held {
                        // Nobody is held back twice.
                        if self.let_go(k) {
                            out.push((k, Change::Left));
                        }
                    } else if t.waited >= warning {
                        would_leave.push(k);
                    }
                }
                (_, Faith::Leaving) => {
                    (t.waited, t.held, t.was_held) = (0, 0, false);
                    out.push((k, Change::Warns { days: warning }));
                }
                (Faith::Leaving, _) => out.push((k, Change::Relents)),
                (Faith::Steady, Faith::Wavering) => out.push((k, Change::Wavers)),
                (Faith::Wavering, Faith::Steady) => out.push((k, Change::Steadies)),
                _ => {}
            }
        }
        (out, would_leave)
    }

    /// What the council decided counts for or against the crown in a town.
    pub(super) fn minds_council(&mut self, town: usize, by: i32) {
        if let Some(t) = self.tie_mut(town) {
            t.council = (t.council + by).clamp(-MOST_FOR_COUNCIL, MOST_FOR_COUNCIL);
        }
    }

    /// The council holds back a town that would leave.
    pub(super) fn hold(&mut self, town: usize) {
        if let Some(t) = self.tie_mut(town) {
            (t.held, t.was_held) = (HELD_DAYS, true);
        }
    }

    /// Whether the council holds a town back that would leave.
    #[must_use]
    pub fn is_held(&self, town: usize) -> bool {
        self.faith(town) == Faith::Leaving && self.tie(town).is_some_and(|t| t.held > 0)
    }

    pub(super) fn binds(&mut self, town: usize, loyalty: Permille) {
        self.ties.retain(|t| t.town != town);
        self.ties.push(Tie::new(town, loyalty));
    }

    /// Changes what a town thinks of the player by so many thousandths, at once. False if it does
    /// not think anything of them ([`County::loyalty`]).
    pub fn stir(&mut self, town: usize, by: i32) -> bool {
        let tie = self.tie_mut(town);
        tie.is_some_and(|t| {
            t.loyalty = moved(t.loyalty, by);
            true
        })
    }

    /// One of the player's towns is nobody's from now on, with its share of the treasury. False,
    /// and nothing changed, if it is not the player's or is their seat.
    pub fn let_go(&mut self, town: usize) -> bool {
        if town == self.seat() || !self.is_players(town) {
            return false;
        }
        let own = self.share_with(town);
        let all: u32 = own.iter().map(|k| self.towns[*k].population()).sum();
        let left = self.towns[self.seat()].treasury();
        let share = Permille::ratio(self.towns[town].population(), all).of(left);
        let share = share.min(MOST_TAKEN);
        for k in own {
            self.towns[k].set_treasury(left - share);
        }
        self.towns[town].set_treasury(share);
        if let Some(t) = self.tie_mut(town) {
            *t = Tie::new(town, t.loyalty);
        }
        self.set_neighbour(town, true);
        self.given.retain(|g| g.0 != town && g.1 != town);
        self.requests.retain(|r| r.village != town);
        self.towns[town].goes_its_own_way();
        true
    }

    /// A village that is not the player's is theirs from now on, whatever it thinks of that, with
    /// all it has. False, and nothing changed, if there is none or it is theirs already.
    pub fn take(&mut self, town: usize, loyalty: Permille) -> bool {
        if town >= self.towns.len() || self.is_players(town) {
            return false;
        }
        self.set_neighbour(town, false);
        let both = self.towns[self.seat()].treasury();
        let both = both.saturating_add(self.towns[town].treasury());
        self.towns[town].set_treasury(both);
        self.share_treasury(town);
        self.requests.retain(|r| r.village != town);
        self.binds(town, loyalty);
        true
    }

    /// Has a village that [would](County::would_return) come back. False if it would not.
    pub fn welcome(&mut self, town: usize) -> bool {
        let loyalty = self.loyalty(town).filter(|_| self.would_return(town));
        loyalty.is_some_and(|l| self.take(town, l))
    }
}

impl StateHash for Tie {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u64(self.town as u64);
        self.loyalty.hash_into(h);
        self.thanks.hash_into(h);
        h.write_u8(self.faith as u8);
        h.write_u32(self.waited);
        h.write_u32(self.held);
        self.was_held.hash_into(h);
        self.council.unsigned_abs().hash_into(h);
        (self.council < 0).hash_into(h);
        self.offers.hash_into(h);
    }
}

#[cfg(test)]
mod tests;
