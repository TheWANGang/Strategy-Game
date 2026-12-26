//! A village that has been there for long and looks after itself: the player's neighbour. It is
//! run by the same rules as the player's own, but has all it will ever have from the start. There
//! is a bed for everybody and none to spare, so it stays as large as it is, and whoever leaves is
//! soon replaced. What it has too much of, merchants take elsewhere ([`super::merchants`]).
//!
//! It cheats a little ([`Town::gets_by`]), only when it is in need and by so little that nobody
//! should notice: it is there for the player to trade with, not to be looked after.

pub use super::balance::settled::*;
use super::{BEDS, BuildingKind, Good, Ground, Job, Plot, Resources, Stock, Town};

impl Town {
    /// A village like that on `plots` (as for [`Town::found`]), in a parcel with `resources`.
    #[must_use]
    pub fn settled(seed: u64, plots: impl IntoIterator<Item = Plot>, resources: Resources) -> Self {
        use BuildingKind as B;
        let mut w = Self::with(seed, plots, 0, Stock::default()).with_resources(resources);
        let room = w
            .plots
            .iter()
            .filter(|(_, p)| p.ground == Ground::Village && p.within.is_none());
        let room = u32::try_from(room.count()).unwrap_or(u32::MAX);
        let people = PEOPLE.min(room.saturating_sub(NOT_HOUSES) * BEDS).max(BEDS);
        let houses = people / BEDS;
        // Enough grain for the animals as well as for everybody.
        for (kind, n) in [
            (B::Farm, people.div_ceil(8)),
            (B::AnimalFarm, people.div_ceil(24)),
            (B::Orchard, 1),
            (B::Dock, 1),
            (B::WoodcuttersHut, people.div_ceil(24)),
            (B::Church, 1),
            (B::TradingPost, 1),
            (B::House, houses.saturating_sub(w.count(B::House))),
        ] {
            for _ in 0..n {
                w.has_always_had(kind);
            }
        }
        // Without an orchard there is nothing to press.
        if w.count(B::Orchard) > 0 {
            w.has_always_had(B::CiderPress);
        }
        for (good, each) in [
            (Good::Grain, people),
            (Good::Wood, houses),
            (Good::Meat, people / 4),
        ] {
            w.add_stock(good, each * PUT_BY);
        }
        w.set_posts(Job::Builder, 0);
        w.set_treasury(TREASURY);
        w.add_people(people);
        // Nothing is ever built here.
        for (_, v) in w.village.iter_mut() {
            v.builds_farms = false;
        }
        w
    }

    /// What a neighbour has of late found, or lost, by no work of its own. Prices hardly notice:
    /// of what is short it finds half of a day's worth, and what it loses costs next to nothing.
    pub(super) fn gets_by(&mut self) {
        if self.treasury() < POOR {
            self.set_treasury(self.treasury() + FINDS);
        }
        let people = self.population();
        for (good, a_day) in [
            (Good::Grain, people),
            (Good::Wood, self.wood_ahead(people.div_ceil(BEDS), 1)),
        ] {
            if self.stock().get(good) < a_day * SHORT_DAYS {
                self.add_stock(good, a_day.div_ceil(2));
            }
        }
        // Its boats go wherever is nearest.
        if self.boats_lie_idle()
            && let Some(near) = self.fishing_waters().first()
        {
            let sent = self.send_to_fish(Some(near.id));
            debug_assert!(sent.is_ok(), "there is a dock");
        }
        for good in Good::ALL {
            let over = self.stock().get(good).saturating_sub(MOST);
            self.take_stock(good, over);
        }
    }

    fn count(&self, kind: BuildingKind) -> u32 {
        u32::try_from(self.finished(kind).count()).unwrap_or(u32::MAX)
    }

    /// Puts up a building at once and for nothing on the best plot for it, if there is any.
    fn has_always_had(&mut self, kind: BuildingKind) {
        // It is paid for like any other, so there has to be enough for that.
        let wood = kind.wood();
        self.add_stock(Good::Wood, wood);
        let plots = self.plots.iter().map(|(_, p)| p.id);
        let can = plots.filter(|p| self.can_build(*p, kind).is_ok());
        // The first of those that are as good, which is the nearest to the middle.
        let best = can.max_by_key(|p| (self.suits(*p, kind), std::cmp::Reverse(*p)));
        let at = best.and_then(|plot| self.can_build(plot, kind).ok());
        self.take_stock(Good::Wood, wood);
        if let Some(plot) = at {
            let b = self.spawn();
            let work = kind.labour();
            self.buildings
                .insert(b, super::Building { kind, plot, work });
            self.open_posts(kind);
        }
    }
}
