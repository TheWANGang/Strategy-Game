//! Everything a player can have done in a [`County`], as values that can be written down, sent to
//! somebody else and carried out there by one function, [`County::obey`].
//!
//! The rules are deterministic, so two copies that start alike and are given the same orders on the
//! same days stay the same. That is how several people can play in one world: the orders go from
//! one to the other and not the state, and [`County::state_hash`] tells whether the copies agree.
//!
//! An order may come from somebody else's computer, late or made up. So it is looked at as a
//! whole before anything is done, and one that is refused changes nothing. It goes by what it is
//! about and not by a place in a list, as the list may have changed on its way.
//!
//! What the rules cannot know comes with the order: how the [`Land`] of a new village lies. Whoever
//! gives the order lays it out, and the others take their word for it.
//!
//! Every order is the one player's for now. Setting up a game ([`County::add_neighbour`],
//! [`County::add_lane`]) is not an order: those who join are given the county as it is.

use serde::{Deserialize, Serialize};

use super::band::Leg;
use super::charter::{Dues, Stores};
use super::council::{Answer, CouncilError, Matter};
use super::county::{County, FoundError, News, SendError};
use super::crown::{Border, CrownError};
use super::decrees::{Decree, DecreeError};
use super::fishing::Water;
use super::governor::GovernError;
use super::lanes::BoatError;
use super::laws::{Law, LawError};
use super::palace::PalaceError;
use super::refugees::{Gates, RefugeeError, Welcome};
use super::region::{Calling, RegionError, Rule};
use super::roads::ImproveError;
use super::routes::RouteError;
use super::scouts::ScoutError;
use super::settlers::Party;
use super::works::{Project, Share, WorksError};
use super::{Command, CommandError, Good, Plot, PlotId, Resources, Town};

/// More than any village has.
pub const MOST_PLOTS: usize = 10_000;
pub const MOST_WATERS: usize = 1_000;
/// More people than are ever wanted for one job in a town.
pub const MOST_POSTS: u32 = 10_000;
/// Longer than any road or lane.
pub const FURTHEST_M: u32 = 1_000_000;

/// A way that scouts are sent has no more legs.
pub const MOST_LEGS: usize = 10_000;

/// How the land of a new village lies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Land {
    /// For what differs from one village to another.
    pub seed: u64,
    /// As for [`Town::found`](super::Town::found).
    pub plots: Vec<Plot>,
    pub resources: Resources,
    /// Where its boats could fish.
    #[serde(default)]
    pub waters: Vec<Water>,
    /// The villages that boats could sail to from it, by number, and how many metres it is.
    #[serde(default)]
    pub lanes: Vec<(usize, u32)>,
}

/// Something that the player wants done. Towns go by their numbers in [`County::towns`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    /// For one town. What jobs pay and what is taxed is the same everywhere, so that goes for all
    /// the player's towns.
    Town {
        town: usize,
        command: Command,
    },

    // Goods and the ways between towns.
    Send {
        from: usize,
        to: usize,
        good: Good,
        amount: u32,
    },
    /// Takes back what waits for room on the road, the longest there first.
    CallOff {
        from: usize,
        to: usize,
        good: Good,
        /// Whether it is for a great work.
        for_works: bool,
    },
    Ask {
        town: usize,
        good: Good,
        amount: u32,
    },
    SetRoute {
        from: usize,
        to: usize,
        good: Good,
        days: u32,
    },
    /// So much every day ([`County::send_daily`]).
    SendDaily {
        from: usize,
        to: usize,
        good: Good,
        a_day: u32,
    },
    EndRoute {
        from: usize,
        to: usize,
        good: Good,
    },
    ImproveRoad {
        from: usize,
        to: usize,
    },
    BuildBoat {
        from: usize,
        to: usize,
    },

    // New villages.
    /// As [`County::found`].
    Found {
        from: usize,
        past: Option<usize>,
        road_m: u32,
        land: Land,
    },
    /// There is a place for the settlers of a mayor, or there is none.
    PlaceSettlers {
        town: usize,
        found: bool,
    },
    /// Those settlers are where they were going ([`County::settle`]).
    Settle {
        from: usize,
        past: Option<usize>,
        road_m: u32,
        land: Land,
    },
    /// Settlers go by sea.
    Embark {
        from: usize,
        seed: u64,
        metres: u32,
    },
    /// The first who have come to their shore ([`County::lands`]) go ashore, if they are from this
    /// town.
    Land {
        from: usize,
        land: Land,
    },
    /// They come home instead.
    TurnBack {
        from: usize,
    },

    // All towns together.
    Decree(Decree),
    Repeal(Decree),
    Give {
        town: usize,
        governor: usize,
    },
    TakeBack {
        town: usize,
    },
    /// Has a village that left come back.
    Welcome {
        town: usize,
    },
    NameRealm(String),
    SetColours(u8),
    SetDues(Dues),
    SetStores(Stores),

    // A kingdom.
    RaiseCrown {
        name: String,
        colours: u8,
        capital: usize,
    },
    SetBorder(Border),
    LetCouncilSettle(bool),
    Answer {
        matter: Matter,
        answer: Answer,
    },
    RaiseHall,
    MakeLaw(Law),
    UnmakeLaw(Law),
    BeginWork(Project),
    GiveUpWork,
    SetShare {
        town: usize,
        share: Share,
    },
    DrawRegions,
    NameRegion {
        seat: usize,
        name: String,
    },
    RuleRegion {
        seat: usize,
        rule: Rule,
    },
    CallRegion {
        seat: usize,
        calling: Option<Calling>,
    },
    VisitRegion {
        seat: usize,
    },
    MoveCapital {
        seat: usize,
        to: usize,
    },

    // Unseen land.
    /// Scouts go out of a village, and wait `at` a place there ([`County::send_scouts`]).
    SendScouts {
        from: usize,
        at: (i32, i32),
    },
    /// As [`County::order_scouts`]. The way starts where they were in the morning of the day `on`,
    /// so it is of no use on another.
    LeadScouts {
        id: u32,
        on: u64,
        way: Vec<Leg>,
        homeward: bool,
    },
    /// The land round a place has been seen ([`County::see`]). How far one sees from there depends
    /// on how the land lies, so somebody has to say.
    See {
        at: (i32, i32),
        radius_m: u32,
    },

    // Those who have left their homes.
    /// What is said to some who wait at a town, by their number.
    Meet {
        party: u32,
        welcome: Welcome,
    },
    SetGates(Gates),

    /// How many days a turn has ([`County::set_turn_days`]).
    SetTurnDays(u32),
}

/// Why an order was not carried out. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The town is not the player's, or there is none.
    NotYours,
    /// What it is about is not there, not yet or no longer, or is as it should be already.
    NothingToDo,
    /// No village can be on land like that.
    BadLand,
    /// Nobody could want so many ([`MOST_POSTS`]).
    TooMany,
    Town(CommandError),
    Send(SendError),
    Route(RouteError),
    Road(ImproveError),
    Boat(BoatError),
    Found(FoundError),
    Decree(DecreeError),
    Govern(GovernError),
    Crown(CrownError),
    Council(CouncilError),
    Palace(PalaceError),
    Law(LawError),
    Works(WorksError),
    Region(RegionError),
    Scout(ScoutError),
    Refugees(RefugeeError),
}

macro_rules! refusals {
    ($($from:ty => $to:ident),* $(,)?) => {
        $(impl From<$from> for Refusal {
            fn from(why: $from) -> Self {
                Self::$to(why)
            }
        })*
    };
}
refusals!(
    CommandError => Town,
    SendError => Send,
    RouteError => Route,
    ImproveError => Road,
    BoatError => Boat,
    FoundError => Found,
    DecreeError => Decree,
    GovernError => Govern,
    CrownError => Crown,
    CouncilError => Council,
    PalaceError => Palace,
    LawError => Law,
    WorksError => Works,
    RegionError => Region,
    ScoutError => Scout,
    RefugeeError => Refugees,
);

/// For what only says whether it was done.
const fn done(it_was: bool) -> Result<(), Refusal> {
    if it_was {
        Ok(())
    } else {
        Err(Refusal::NothingToDo)
    }
}

impl Command {
    /// Whether this is the same in all the player's towns.
    #[must_use]
    pub const fn is_for_all(&self) -> bool {
        matches!(
            self,
            Self::SetSalary { .. }
                | Self::SetAutoSalary { .. }
                | Self::SetSubsidy { .. }
                | Self::SetTax { .. }
        )
    }
}

impl Land {
    /// Whether the rules can work with it in a county of so many towns.
    fn is_sound(&self, towns: usize) -> bool {
        let mut ids: Vec<PlotId> = self.plots.iter().map(|p| p.id).collect();
        ids.sort_unstable();
        ids.dedup();
        let known = |p: &Plot| p.within.is_none_or(|f| ids.binary_search(&f).is_ok());
        !self.plots.is_empty()
            && self.plots.len() <= MOST_PLOTS
            && ids.len() == self.plots.len()
            && self.plots.iter().all(known)
            && self.waters.len() <= MOST_WATERS
            && self
                .lanes
                .iter()
                .all(|(to, metres)| *to < towns && *metres <= FURTHEST_M)
    }
}

impl County {
    /// Carries out an order of the player's. No time passes. Returns the number of the village that
    /// was founded by it, if one was.
    ///
    /// # Errors
    /// Returns why it was refused; the state is then unchanged.
    pub fn obey(&mut self, order: &Order) -> Result<Option<usize>, Refusal> {
        match order {
            Order::Found {
                from,
                past,
                road_m,
                land,
            } => {
                self.look_at(land, *road_m)?;
                let (plots, has) = (land.plots.iter().copied(), land.resources);
                let new = self.found(*from, *past, land.seed, plots, has, *road_m)?;
                self.lie(new, land);
                Ok(Some(new))
            }
            Order::Settle {
                from,
                past,
                road_m,
                land,
            } => {
                self.look_at(land, *road_m)?;
                self.own(*from)?;
                done(self.sets_off(*from))?;
                let (plots, has) = (land.plots.iter().copied(), land.resources);
                let new = self.settle(*from, *past, land.seed, plots, has, *road_m)?;
                self.lie(new, land);
                Ok(Some(new))
            }
            Order::Land { from, land } => {
                self.look_at(land, 0)?;
                let at = self.ashore(*from)?;
                let (plots, has) = (land.plots.iter().copied(), land.resources);
                let new = self.land(at, land.seed, plots, has);
                let new = new.ok_or(Refusal::NothingToDo)?;
                self.lie(new, land);
                Ok(Some(new))
            }
            _ => self.carry_out(order).map(|()| None),
        }
    }

    /// Carries out the orders one after the other and then lets a day pass. Returns what happened,
    /// and which orders were refused, by their place among them.
    ///
    /// For several copies of one county this is all there is to a day.
    pub fn live(&mut self, orders: &[Order]) -> (News, Vec<(usize, Refusal)>) {
        let mut refused = Vec::new();
        for (n, order) in orders.iter().enumerate() {
            if let Err(why) = self.obey(order) {
                refused.push((n, why));
            }
        }
        (self.step(), refused)
    }

    /// All that founds no village.
    fn carry_out(&mut self, order: &Order) -> Result<(), Refusal> {
        match *order {
            Order::Found { .. } | Order::Settle { .. } | Order::Land { .. } => {
                debug_assert!(false, "seen to by `obey`");
                return Err(Refusal::NothingToDo);
            }
            Order::Town { town, command } => self.command(town, command)?,
            Order::Send {
                from,
                to,
                good,
                amount,
            } => self.send(from, to, good, amount)?,
            Order::CallOff {
                from,
                to,
                good,
                for_works,
            } => {
                let mut all = self.waiting().iter();
                let is_it = (from, to, good, for_works);
                let at = all.position(|l| (l.from, l.to, l.good, l.for_works) == is_it);
                done(at.is_some_and(|at| self.call_off(at)))?;
            }
            Order::Ask { town, good, amount } => {
                self.own(town)?;
                done(self.ask(town, good, amount))?;
            }
            Order::SetRoute {
                from,
                to,
                good,
                days,
            } => self.set_route(from, to, good, days)?,
            Order::SendDaily {
                from,
                to,
                good,
                a_day,
            } => self.send_daily(from, to, good, a_day)?,
            Order::EndRoute { from, to, good } => {
                let mut all = self.routes().iter();
                let at = all.position(|r| (r.from, r.to, r.good) == (from, to, good));
                done(at.is_some_and(|at| self.end_route(at)))?;
            }
            Order::ImproveRoad { from, to } => self.improve(from, to)?,
            Order::BuildBoat { from, to } => self.build_boat(from, to)?,
            Order::PlaceSettlers { town, found } => {
                self.own(town)?;
                let party = self.towns[town].party();
                done(party.is_some_and(|p: &Party| !found || p.goes().is_none()))?;
                if found {
                    self.place_found(town);
                } else {
                    self.no_place(town);
                }
            }
            Order::Embark { from, seed, metres } => {
                if metres > FURTHEST_M {
                    return Err(Refusal::BadLand);
                }
                self.embark(from, seed, metres)?;
            }
            Order::TurnBack { from } => {
                let at = self.ashore(from)?;
                self.turn_back(at);
            }
            Order::Meet { party, welcome } => self.meet(party, welcome)?,
            Order::SetGates(to) => done(self.set_gates(to))?,
            Order::SetTurnDays(days) => self.set_turn_days(days),
            Order::SendScouts { .. } | Order::LeadScouts { .. } | Order::See { .. } => {
                self.scout(order)?;
            }
            _ => self.rule(order)?,
        }
        Ok(())
    }

    /// What is about unseen land.
    fn scout(&mut self, order: &Order) -> Result<(), Refusal> {
        let near = |(x, y): (i32, i32)| x.unsigned_abs().max(y.unsigned_abs()) <= FURTHEST_M;
        match order {
            Order::SendScouts { from, at } => {
                near(*at).then_some(()).ok_or(Refusal::BadLand)?;
                self.send_scouts(*from, *at)?;
            }
            Order::LeadScouts {
                id,
                on,
                way,
                homeward,
            } => {
                if way.len() > MOST_LEGS || !way.iter().all(|l| near(l.to)) {
                    return Err(Refusal::BadLand);
                }
                let today = self.towns.first().map(|t| t.tick);
                done(today == Some(*on) && self.scouts().iter().any(|s| s.id == *id))?;
                self.order_scouts(*id, way.iter().copied(), *homeward);
            }
            Order::See { at, radius_m } => {
                if !near(*at) || *radius_m > FURTHEST_M {
                    return Err(Refusal::BadLand);
                }
                done(self.see(*at, *radius_m) > 0)?;
            }
            _ => return Err(Refusal::NothingToDo),
        }
        Ok(())
    }

    /// What is about all towns together.
    fn rule(&mut self, order: &Order) -> Result<(), Refusal> {
        match order {
            Order::Decree(d) => self.decree(*d)?,
            Order::Repeal(d) => {
                // Looked up first, as with some below: word goes round whether or not it was there.
                done(self.decrees().iter().any(|s| s.decree == *d))?;
                self.repeal(*d);
            }
            Order::Give { town, governor } => self.give(*town, *governor)?,
            Order::TakeBack { town } => {
                done(self.given.iter().any(|g| g.0 == *town))?;
                self.take_from_governor(*town);
            }
            Order::Welcome { town } => done(self.welcome(*town))?,
            Order::NameRealm(name) => done(self.name_realm(name))?,
            Order::SetColours(to) => done(self.set_colours(*to))?,
            Order::SetDues(to) => done(self.set_dues(*to))?,
            Order::SetStores(to) => done(self.set_stores(*to))?,
            Order::RaiseCrown {
                name,
                colours,
                capital,
            } => self.raise_crown(name, *colours, *capital)?,
            Order::SetBorder(to) => done(self.set_border(*to))?,
            Order::LetCouncilSettle(on) => done(self.let_council_settle(*on))?,
            Order::Answer { matter, answer } => self.answer(*matter, *answer)?,
            Order::RaiseHall => _ = self.raise_hall()?,
            Order::MakeLaw(law) => self.make_law(*law)?,
            Order::UnmakeLaw(law) => self.unmake_law(*law)?,
            Order::BeginWork(p) => self.begin_work(*p)?,
            Order::GiveUpWork => done(self.give_up_work())?,
            Order::SetShare { town, share } => {
                self.own(*town)?;
                done(self.set_share(*town, *share))?;
            }
            Order::DrawRegions => _ = self.draw_regions()?,
            Order::NameRegion { seat, name } => done(self.name_region(*seat, name))?,
            Order::RuleRegion { seat, rule } => {
                done(self.region(*seat).is_some())?;
                self.rule_region(*seat, *rule);
            }
            Order::CallRegion { seat, calling } => done(self.call_region(*seat, *calling))?,
            Order::VisitRegion { seat } => self.visit(*seat)?,
            Order::MoveCapital { seat, to } => self.move_capital(*seat, *to)?,
            // Named one by one, so that a new order cannot be forgotten here.
            Order::Town { .. }
            | Order::Send { .. }
            | Order::CallOff { .. }
            | Order::Ask { .. }
            | Order::SetRoute { .. }
            | Order::SendDaily { .. }
            | Order::EndRoute { .. }
            | Order::ImproveRoad { .. }
            | Order::BuildBoat { .. }
            | Order::Found { .. }
            | Order::PlaceSettlers { .. }
            | Order::Settle { .. }
            | Order::Embark { .. }
            | Order::Land { .. }
            | Order::TurnBack { .. }
            | Order::SendScouts { .. }
            | Order::LeadScouts { .. }
            | Order::See { .. }
            | Order::Meet { .. }
            | Order::SetGates(_)
            | Order::SetTurnDays(_) => {
                debug_assert!(false, "seen to by `carry_out`");
                return Err(Refusal::NothingToDo);
            }
        }
        Ok(())
    }

    fn command(&mut self, town: usize, command: Command) -> Result<(), Refusal> {
        self.own(town)?;
        if matches!(command, Command::SetPosts { count, .. } if count > MOST_POSTS) {
            return Err(Refusal::TooMany);
        }
        // The town it is given in first. What goes for all is refused nowhere.
        self.towns[town].apply(&command)?;
        if command.is_for_all() {
            for k in self.share_with(town).into_iter().filter(|k| *k != town) {
                let same: Result<(), CommandError> = self.towns[k].apply(&command);
                debug_assert!(same.is_ok(), "{same:?}");
            }
        }
        Ok(())
    }

    fn own(&self, town: usize) -> Result<(), Refusal> {
        if self.is_players(town) {
            Ok(())
        } else {
            Err(Refusal::NotYours)
        }
    }

    fn look_at(&self, land: &Land, road_m: u32) -> Result<(), Refusal> {
        // The new village may not have a lane to itself, so only those there are now count.
        if road_m <= FURTHEST_M && land.is_sound(self.towns.len()) {
            Ok(())
        } else {
            Err(Refusal::BadLand)
        }
    }

    /// Those from a town whose turn it is to go ashore.
    fn ashore(&self, from: usize) -> Result<usize, Refusal> {
        let at = self.lands().filter(|at| self.voyages()[*at].from == from);
        at.ok_or(Refusal::NothingToDo)
    }

    /// What there is to know of a new village's waters.
    fn lie(&mut self, new: usize, land: &Land) {
        let t: &mut Town = &mut self.towns[new];
        t.set_waters(land.waters.iter().copied());
        for (to, metres) in &land.lanes {
            self.add_lane(*to, new, *metres);
        }
    }
}

#[cfg(test)]
mod tests;
