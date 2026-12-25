//! Governors. A mayor whom the player gives other towns to look after is their governor. Whoever
//! keeps the hall in each of those still does the work there, but goes by the governor's
//! [traits](super::hall::Trait) and not by their own, so that a province has one character.
//!
//! It follows from what is kept, as every title does: a governor who is no longer mayor of their
//! own town has no say in the others until there is a mayor there again.

use super::county::County;
use super::hall::{Duty, Hall, Title, Trait};
use super::{Event, Town};
use crate::ecs::Permille;

/// Days of looking after other towns for the hall to have grown a wing for it.
pub const WING_DAYS: u32 = 90;

/// Why a town was not given to a governor. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GovernError {
    /// One of them is not the player's, or there is no such town.
    NotYours,
    /// Nobody governs a town from itself.
    SameTown,
    /// Only a mayor can be given other towns.
    NoMayor,
    /// Whoever is to govern is under another governor.
    IsGoverned,
    /// The town to be given has others under it.
    Governs,
    /// Nobody could look after the town: it has no finished hall, or nobody lives there.
    NoHall,
}

impl Hall {
    /// How far the wing for the other towns has come.
    #[must_use]
    pub fn wing(&self) -> Permille {
        Permille::ratio(self.governed, WING_DAYS)
    }
}

impl County {
    /// The town whose mayor was given this one, whether they have a say now or not.
    #[must_use]
    pub fn given_to(&self, town: usize) -> Option<usize> {
        self.given.iter().find(|g| g.0 == town).map(|g| g.1)
    }

    /// The town from which this one is governed now.
    #[must_use]
    pub fn governed_from(&self, town: usize) -> Option<usize> {
        self.given_to(town).filter(|seat| self.has_mayor(*seat))
    }

    /// The towns that are governed from this one now.
    #[must_use]
    pub fn governs(&self, seat: usize) -> Vec<usize> {
        let all = self.given.iter().filter(|g| g.1 == seat);
        let all = all.filter(|_| self.has_mayor(seat));
        all.map(|g| g.0).collect()
    }

    /// What the keeper of a town is called.
    #[must_use]
    pub fn title(&self, town: usize) -> Option<Title> {
        if self.governs(town).is_empty() {
            self.towns.get(town)?.hall()?.title()
        } else {
            Some(Title::Governor)
        }
    }

    fn has_mayor(&self, town: usize) -> bool {
        let hall = self.towns.get(town).and_then(Town::hall);
        hall.and_then(Hall::title) == Some(Title::Mayor)
    }

    /// Whether a town could be given to the mayor of `seat`.
    ///
    /// # Errors
    /// Returns the first thing that is in the way.
    pub fn can_give(&self, town: usize, seat: usize) -> Result<(), GovernError> {
        let is_ours = |k: usize| k < self.towns.len() && self.is_players(k);
        if !is_ours(town) || !is_ours(seat) {
            return Err(GovernError::NotYours);
        }
        if town == seat {
            return Err(GovernError::SameTown);
        }
        if !self.has_mayor(seat) {
            return Err(GovernError::NoMayor);
        }
        if self.given_to(seat).is_some() {
            return Err(GovernError::IsGoverned);
        }
        if self.given.iter().any(|g| g.1 == town) {
            return Err(GovernError::Governs);
        }
        let hall = self.towns[town].hall();
        let anybody = hall.is_some_and(|h| h.keeper().is_some() || !h.candidates().is_empty());
        if anybody {
            Ok(())
        } else {
            Err(GovernError::NoHall)
        }
    }

    /// Gives a town, with every page of its ledger, to the mayor of `seat`. If nobody keeps its
    /// hall, the governor puts in whoever is most like them. The player can still take back any
    /// page there.
    ///
    /// # Errors
    /// As [`County::can_give`]; the state is then unchanged.
    pub fn give(&mut self, town: usize, seat: usize) -> Result<(), GovernError> {
        self.can_give(town, seat)?;
        let governor = self.towns[seat].keeper().copied();
        let like = governor.map(|p| p.traits);
        let t = &mut self.towns[town];
        if t.keeper().is_none() {
            let all = t.hall().map_or(&[][..], Hall::candidates);
            let alike =
                |of: [Trait; 2]| like.map_or(0, |l| of.iter().filter(|a| l.contains(a)).count());
            let best =
                (0..all.len()).max_by_key(|k| (alike(all[*k].traits), std::cmp::Reverse(*k)));
            let name = best.map(|k| all[k].name).ok_or(GovernError::NoHall)?;
            t.appoint(name).map_err(|_| GovernError::NoHall)?;
        }
        for duty in Duty::ALL {
            t.hand_over(duty, true).map_err(|_| GovernError::NoHall)?;
        }
        self.given.retain(|g| g.0 != town);
        self.given.push((town, seat));
        self.pass_word();
        Ok(())
    }

    /// Takes a town from its governor. Whoever keeps it goes on as they see fit. False if nobody
    /// governed it.
    pub fn take_from_governor(&mut self, town: usize) -> bool {
        let had = self.given.len();
        self.given.retain(|g| g.0 != town);
        self.pass_word();
        self.given.len() < had
    }

    /// A village founded from a governed town, or from the governor's own, is theirs too.
    pub(super) fn joins_province(&mut self, new: usize, from: usize) {
        let own = Some(from).filter(|k| !self.governs(*k).is_empty());
        if let Some(seat) = self.governed_from(from).or(own) {
            self.given.push((new, seat));
        }
    }

    /// A day of governing: the hall grows with it.
    pub(super) fn govern(&mut self) -> Vec<(usize, Event)> {
        let mut events = Vec::new();
        for k in 0..self.towns.len() {
            let governs = !self.governs(k).is_empty();
            let Some(h) = self.towns[k].hall_mut() else {
                continue;
            };
            if governs && !h.was_governor {
                events.push((k, Event::BecameGovernor));
            }
            h.was_governor = governs;
            if governs && h.governed < WING_DAYS {
                h.governed += 1;
                if h.governed == WING_DAYS {
                    events.push((k, Event::HallGrewWing));
                }
            }
        }
        events
    }
}

#[cfg(test)]
pub(in crate::town) mod tests;
