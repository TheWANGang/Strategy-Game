//! Villages that found villages. When a town has no plot left, its mayor looks for a place next
//! door and says some days before that settlers will go there ([`Party`]). The player can refuse,
//! which is respected for a while, or send them off at once.
//!
//! One of the settlers leads the rest. They put up a guild hall first, and whoever leads keeps it
//! from then on, every page of it, until the player takes a page back. So a town left to itself
//! ends in several, and none of them has to be set up by hand.
//!
//! The rules do not know the land. The presentation finds a place for a party that is
//! [looking](County::looking) for one, and lays it out when they [set off](County::sets_off).

use super::county::{County, FOUNDING_GOODS, FoundError};
use super::decrees::Decree;
use super::hall::{Aim, Person, Title};
use super::{
    BuildingKind, CommandError, FIRST_PEOPLE, Good, Ground, Job, KEPT_DAYS, Plot, Resource,
    Resources, Town,
};
use crate::ecs::{Fnv, StateHash};

/// Days between saying that settlers will go and their going.
pub const SETTLERS_NOTICE_DAYS: u64 = 10;
/// For how long a mayor does not ask again when the player has refused.
pub const REFUSED_DAYS: u64 = 120;
/// The same when there was no place to go, which may change as others are founded.
pub const NO_PLACE_DAYS: u64 = 200;
/// The same after some have gone, so that a full town does not send one party after another.
pub const SENT_DAYS: u64 = 90;
/// No town smaller than this sends anybody away.
pub const LEAST_PEOPLE: u32 = 4 * FIRST_PEOPLE;
/// What the settlers' guild hall takes, besides [`FOUNDING_GOODS`].
const FOR_THE_HALL: u32 = BuildingKind::GuildHall.wood();

/// Who goes when too few are idle: those whose work can best be done without first.
const GO_FIRST: [Job; 16] = [
    Job::Crafter,
    Job::Bartender,
    Job::Brewer,
    Job::CiderMaker,
    Job::Miner,
    Job::Smith,
    Job::Digger,
    Job::Builder,
    Job::Hunter,
    Job::Herder,
    Job::TreeKeeper,
    Job::Fisher,
    Job::Farmer,
    Job::Woodcutter,
    Job::Teacher,
    Job::Priest,
];

/// Settlers whom a mayor means to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Party {
    /// The tick they go on, once there is a place for them.
    goes: Option<u64>,
}

impl Party {
    #[must_use]
    pub const fn goes(&self) -> Option<u64> {
        self.goes
    }
}

/// What a village has to do with settlers, on the entity of the village.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settlers {
    /// Whoever led the settlers here, until there is a hall for them.
    leader: Option<Person>,
    /// What the player asked of the mayor who sent them.
    aim: Option<Aim>,
    party: Option<Party>,
    /// The tick from which the mayor may think of it again.
    rests: u64,
}

impl Town {
    fn settlers(&self) -> Option<&Settlers> {
        self.settlers.iter().next().map(|(_, s)| s)
    }

    fn settlers_mut(&mut self) -> Option<&mut Settlers> {
        let village = self.village.iter().next().map(|(e, _)| e)?;
        if self.settlers.get(village).is_none() {
            self.settlers.insert(village, Settlers::default());
        }
        self.settlers.get_mut(village)
    }

    /// Whoever leads the settlers here and has no hall yet.
    #[must_use]
    pub fn leader(&self) -> Option<&Person> {
        self.settlers()?.leader.as_ref()
    }

    /// The settlers the mayor means to send.
    #[must_use]
    pub fn party(&self) -> Option<&Party> {
        self.settlers()?.party.as_ref()
    }

    /// Whoever led the settlers here takes the hall, with what they should work towards.
    pub(super) fn leader_takes_over(&mut self) -> Option<(Person, Option<Aim>)> {
        self.leader()?;
        let s = self.settlers_mut()?;
        Some((s.leader.take()?, s.aim))
    }

    /// Whether nothing more can be built by a street, and no lane can be laid now to change that.
    #[must_use]
    pub fn is_full(&self) -> bool {
        let lanes = !self.is_decreed(Decree::KeepFields);
        let lane = |p: &Plot| lanes && self.can_build(p.id, BuildingKind::Urban).is_ok();
        let free = |p: &Plot| {
            p.ground == Ground::Village && self.is_open(p) && self.building_on(p.id).is_none()
        };
        let mut lanes = self.buildings.iter().map(|(_, b)| b);
        let coming = lanes.any(|b| b.kind == BuildingKind::Urban && self.is_going_up(b));
        !coming && self.plots.iter().all(|(_, p)| !free(p) && !lane(p))
    }

    /// The wood to keep for settlers, on top of any other.
    pub(super) fn kept_for_settlers(&self, good: Good) -> u32 {
        let of = FOUNDING_GOODS.iter().find(|f| f.0 == good);
        let hall = if good == Good::Wood { FOR_THE_HALL } else { 0 };
        self.party().and(of).map_or(0, |f| f.1 + hall)
    }

    /// The player lets the settlers go at once, as soon as there is a place and what they need, or
    /// has them stay.
    pub(super) fn send_settlers(&mut self, go: bool) -> Result<(), CommandError> {
        let now = self.tick;
        if self.party().is_none() {
            return Err(CommandError::NoSettlers);
        }
        let Some(s) = self.settlers_mut() else {
            return Err(CommandError::NoSettlers);
        };
        if go {
            s.party = Some(Party { goes: Some(now) });
        } else {
            (s.party, s.rests) = (None, now + REFUSED_DAYS);
        }
        Ok(())
    }

    /// What is still missing before settlers can go: people, or goods for them that would not
    /// leave the others here cold and hungry.
    ///
    /// # Errors
    /// Returns the first thing there is too little of.
    pub fn can_send_settlers(&self) -> Result<(), FoundError> {
        if self.population() < LEAST_PEOPLE {
            let needs = LEAST_PEOPLE;
            return Err(FoundError::TooFewPeople { needs });
        }
        for (good, n) in FOUNDING_GOODS {
            let kept = match good {
                Good::Wood => self.hearths() * KEPT_DAYS + FOR_THE_HALL,
                _ => self.draws() * KEPT_DAYS,
            };
            let needs = n + kept;
            if self.stock().get(good) < needs {
                return Err(FoundError::NotEnough { good, needs });
            }
        }
        Ok(())
    }

    /// Sees to it that `n` are idle, if need be by taking them off their work.
    fn free_up(&mut self, n: u32) {
        for job in GO_FIRST {
            let short = n.saturating_sub(self.idle());
            self.lay_off(job, short.min(self.workers(job)));
        }
    }
}

impl County {
    /// Mayors of full towns think of sending settlers, and those who are mayor no longer do not.
    pub(super) fn think_of_settlers(&mut self) {
        for k in self.share_with(0) {
            let t = &self.towns[k];
            let is_mayor = t.hall().and_then(super::hall::Hall::title) == Some(Title::Mayor);
            let goes = is_mayor && !t.is_decreed(Decree::StayHome);
            let rests = t.settlers().map_or(0, |s| s.rests);
            let party = match t.party() {
                Some(_) if goes => continue,
                Some(_) => None,
                None if goes
                    && t.tick >= rests
                    && t.population() >= LEAST_PEOPLE
                    && t.is_full() =>
                {
                    Some(Party { goes: None })
                }
                None => continue,
            };
            if let Some(s) = self.towns[k].settlers_mut() {
                s.party = party;
            }
        }
    }

    /// The village whose settlers want a place to go. Answer with [`County::place_found`] or
    /// [`County::no_place`].
    #[must_use]
    pub fn looking(&self) -> Option<usize> {
        let looks = |t: &Town| t.party().is_some_and(|p| p.goes.is_none());
        (0..self.towns.len()).find(|k| looks(&self.towns[*k]))
    }

    /// There is a place for the settlers of a village. They go in [`SETTLERS_NOTICE_DAYS`].
    pub fn place_found(&mut self, town: usize) {
        let Some(t) = self.towns.get_mut(town).filter(|t| t.party().is_some()) else {
            return;
        };
        let goes = Some(t.tick + SETTLERS_NOTICE_DAYS);
        if let Some(p) = t.settlers_mut().and_then(|s| s.party.as_mut()) {
            p.goes = p.goes.or(goes);
        }
    }

    /// There is nowhere for the settlers of a village to go.
    pub fn no_place(&mut self, town: usize) {
        let Some(t) = self.towns.get_mut(town) else {
            return;
        };
        let rests = t.tick + NO_PLACE_DAYS;
        if let Some(s) = t.settlers_mut() {
            (s.party, s.rests) = (None, rests);
        }
    }

    /// Whether the settlers of a village go today: it is time, and there is what they need.
    /// Answer with [`County::settle`].
    #[must_use]
    pub fn sets_off(&self, town: usize) -> bool {
        self.towns.get(town).is_some_and(|t| {
            let due = t.party().and_then(Party::goes);
            due.is_some_and(|d| d <= t.tick) && t.can_send_settlers().is_ok()
        })
    }

    /// How good a place is for settlers from a village: what its land has that none of the player's
    /// does counts for most, then room, then a short road.
    #[must_use]
    pub fn likes(&self, has: Resources, plots: u32, road_m: u32) -> u32 {
        let own = self.share_with(0);
        let new = Resource::ALL.into_iter().filter(|r| {
            let known = own.iter().any(|k| self.towns[*k].has(*r));
            has.has(*r) && !known
        });
        let new = u32::try_from(new.count()).unwrap_or(0);
        let near = 5_000u32.saturating_sub(road_m) / 100;
        new * 40 + plots.min(60) + near
    }

    /// Founds a village as [`County::found`] does, with the settlers a mayor has sent: those who
    /// are idle and as many more as it takes. One of them leads it.
    ///
    /// # Errors
    /// As [`Town::can_send_settlers`] and [`County::found`]; the state is then unchanged.
    pub fn settle(
        &mut self,
        from: usize,
        past: Option<usize>,
        seed: u64,
        plots: impl IntoIterator<Item = Plot>,
        resources: Resources,
        road_m: u32,
    ) -> Result<usize, FoundError> {
        let old = self.towns.get(from).ok_or(FoundError::UnknownVillage)?;
        old.can_send_settlers()?;
        self.way(from, past.unwrap_or(from))
            .ok_or(FoundError::UnknownVillage)?;
        if !self.is_players(from) {
            return Err(FoundError::NotYours);
        }
        self.towns[from].free_up(FIRST_PEOPLE);
        let to = self.begin(from, past, seed, plots, resources, road_m)?;
        let named: Vec<u32> = self
            .towns
            .iter()
            .flat_map(|t| [t.keeper(), t.leader()])
            .flatten()
            .map(|p| p.name)
            .collect();
        let old = &mut self.towns[from];
        old.take_stock(Good::Wood, FOR_THE_HALL);
        let aim = old.hall().and_then(super::hall::Hall::aim);
        let rests = old.tick + SENT_DAYS;
        if let Some(s) = old.settlers_mut() {
            (s.party, s.rests) = (None, rests);
        }
        let new = &mut self.towns[to];
        new.add_stock(Good::Wood, FOR_THE_HALL);
        let leader = new.come_forward(&named).first().copied();
        if let Some(s) = new.settlers_mut() {
            (s.leader, s.aim) = (leader, aim);
        }
        let hall = BuildingKind::GuildHall;
        let at = new.best_plot(hall).map(|p| new.can_build(p, hall));
        if let Some(Ok(at)) = at {
            new.start(at, hall);
        }
        self.joins_province(to, from);
        Ok(to)
    }
}

impl StateHash for Settlers {
    fn hash_into(&self, h: &mut Fnv) {
        self.leader.hash_into(h);
        h.write_u8(self.aim.map_or(0, |a| a as u8 + 1));
        h.write_u8(match self.party {
            None => 0,
            Some(Party { goes: None }) => 1,
            Some(Party { goes: Some(_) }) => 2,
        });
        h.write_u64(self.party.and_then(|p| p.goes).unwrap_or(0));
        h.write_u64(self.rests);
    }
}

#[cfg(test)]
mod tests;
