//! What a household does with the land it has to spare behind its house. A house on a large plot has
//! room for one yard, and the more land there is the more comes of it. It takes nobody's job, only
//! people to live there, and what comes of it goes into the village's stock.
//!
//! Households choose for themselves, by what the village is short of ([`Town::yard_wanted`]). What
//! the player has chosen for a house stays.

use super::components::{GRAIN_PER_MEAT, Good, PlotId, Resource};
use super::{CommandError, Event, KEPT_DAYS, Town};
use crate::ecs::{Entity, Fnv, Permille, StateHash};

/// The least land behind a house that a yard fits on, in square metres.
pub const LEAST_LAND: u32 = 150;
/// More land than this is more than a household can look after.
pub const MOST_LAND: u32 = 400;
/// Days until a new yard gives all it can. It gives nothing before.
pub const YARD_DAYS: u32 = 30;
/// Every so many days one household that has done nothing with its land yet sees to it.
const CHOOSES_EVERY: u64 = 5;
/// With less grain than this for everybody, in days, households grow food before anything else.
const PLENTY_DAYS: u32 = 2 * KEPT_DAYS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum YardKind {
    /// Beds of vegetables, that count as grain.
    Garden,
    /// A few animals, fed on grain.
    Pen,
    /// Fruit trees, where the parcel suits them.
    FruitTrees,
}

impl YardKind {
    pub const ALL: [Self; 3] = [Self::Garden, Self::Pen, Self::FruitTrees];

    #[must_use]
    pub const fn makes(self) -> Good {
        match self {
            Self::Garden => Good::Grain,
            Self::Pen => Good::Meat,
            Self::FruitTrees => Good::Fruit,
        }
    }

    /// The resource its parcel must have, if any.
    #[must_use]
    pub const fn needs(self) -> Option<Resource> {
        match self {
            Self::FruitTrees => Some(Resource::Fruit),
            Self::Garden | Self::Pen => None,
        }
    }

    /// What a square metre gives in a day, in thousandths. A person eats one of a kind of food a day.
    const fn yield_of_a_metre(self) -> u32 {
        match self {
            Self::Garden => 5,
            Self::Pen => 2,
            Self::FruitTrees => 4,
        }
    }

    /// What comes of it in a day on so much land, in thousandths, once it is grown and with a full
    /// house.
    #[must_use]
    pub fn output(self, land: u32) -> u32 {
        land.min(MOST_LAND) * self.yield_of_a_metre()
    }
}

/// What has been decided about the land behind a house. Its entity is the house's, so it stays when
/// that is made into a townhouse, and goes with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Yard {
    /// Nothing, if the player wants the land left alone.
    pub kind: Option<YardKind>,
    /// Days since it was begun, up to [`YARD_DAYS`].
    pub days: u32,
}

impl Yard {
    const fn new(kind: Option<YardKind>) -> Self {
        Self { kind, days: 0 }
    }

    #[must_use]
    pub const fn is_grown(&self) -> bool {
        self.days >= YARD_DAYS
    }

    #[must_use]
    pub fn progress(&self) -> Permille {
        Permille::ratio(self.days, YARD_DAYS)
    }
}

impl StateHash for Yard {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(self.kind.map_or(0, |k| k as u8 + 1));
        h.write_u32(self.days);
    }
}

impl Town {
    /// What has been decided about the land behind the house on a plot, if anything has.
    #[must_use]
    pub fn yard_on(&self, plot: PlotId) -> Option<Yard> {
        let (house, _) = self.building_on(plot)?;
        self.yards.get(house).copied()
    }

    /// The land to spare on a plot with a house on it, in square metres.
    #[must_use]
    pub fn spare_land(&self, plot: PlotId) -> u32 {
        self.plot(plot).map_or(0, |(_, p)| p.spare_m2)
    }

    /// Whether the house on `plot` could have a yard of this kind, and the house if so.
    ///
    /// # Errors
    /// Returns why it could not.
    pub fn can_have_yard(&self, plot: PlotId, kind: YardKind) -> Result<Entity, CommandError> {
        let house = self.house_on(plot)?;
        if self.spare_land(plot) < LEAST_LAND {
            return Err(CommandError::NoSpareLand(plot));
        }
        match kind.needs().filter(|r| !self.has(*r)) {
            Some(r) => Err(CommandError::NoResource(r)),
            None => Ok(house),
        }
    }

    fn house_on(&self, plot: PlotId) -> Result<Entity, CommandError> {
        let on = self.building_on(plot).filter(|(_, b)| b.beds() > 0);
        on.map(|(e, _)| e).ok_or(CommandError::NoHome(plot))
    }

    /// The player's word on a yard. The same again changes nothing, another starts from bare ground.
    pub(super) fn set_yard(
        &mut self,
        plot: PlotId,
        kind: Option<YardKind>,
    ) -> Result<(), CommandError> {
        let house = match kind {
            Some(kind) => self.can_have_yard(plot, kind)?,
            None => self.house_on(plot)?,
        };
        if self.yards.get(house).is_none_or(|y| y.kind != kind) {
            self.yards.insert(house, Yard::new(kind));
        }
        Ok(())
    }

    /// What a household would do with its land as things are: grow food while there is little grain,
    /// and otherwise whatever else to eat there is least of. Animals only where there is grain for
    /// them.
    #[must_use]
    pub fn yard_wanted(&self) -> YardKind {
        let stock = self.stock();
        if stock.get(Good::Grain) < self.population() * PLENTY_DAYS {
            return YardKind::Garden;
        }
        let number = |kind| {
            self.yards
                .iter()
                .filter(|(_, y)| y.kind == Some(kind))
                .count()
        };
        [YardKind::FruitTrees, YardKind::Pen]
            .into_iter()
            .filter(|k| k.needs().is_none_or(|r| self.has(r)))
            .min_by_key(|k| (stock.get(k.makes()), number(*k)))
            .unwrap_or(YardKind::Garden)
    }

    /// What all yards of a kind give in a day, in thousandths, given all it takes. Where there are
    /// fewer people than beds, every house has its share of them.
    pub(super) fn yards_make(&self, kind: YardKind) -> u32 {
        let grown = self.yards.iter();
        let grown = grown.filter(|(_, y)| y.kind == Some(kind) && y.is_grown());
        let land = grown.filter_map(|(house, _)| {
            let b = self.buildings.get(house)?;
            Some(kind.output(self.plots.get(b.plot)?.spare_m2))
        });
        let all = land.sum();
        if kind.needs().is_some_and(|r| !self.has(r)) {
            return 0;
        }
        match self.beds() {
            0 => 0,
            beds => Permille::ratio(self.population().min(beds), beds).of(all),
        }
    }
}

/// Yards grow and give what they do. One household in a while that has land to spare chooses what to
/// do with it. Animals are fed out of what grain there is to spare ([`Town::spare`]), before the
/// herders' are.
pub fn tend(w: &mut Town, _: &mut Vec<Event>) {
    for kind in [YardKind::Garden, YardKind::FruitTrees] {
        w.add_thousandths(kind.makes(), w.yards_make(kind));
    }
    let ready = w.whole(5, w.yards_make(YardKind::Pen));
    let meat = ready.min(w.spare(&w.stock(), Good::Grain) / GRAIN_PER_MEAT);
    if w.take_stock(Good::Grain, meat * GRAIN_PER_MEAT) {
        w.add_stock(Good::Meat, meat);
        w.has_used(Good::Grain, meat * GRAIN_PER_MEAT);
    }
    for (_, y) in w.yards.iter_mut() {
        y.days = (y.days + 1).min(YARD_DAYS);
    }
    if (w.tick + 1).is_multiple_of(CHOOSES_EVERY) {
        let idle = w.buildings.iter().find(|(e, b)| {
            let land = w.plots.get(b.plot).map_or(0, |p| p.spare_m2);
            b.beds() > 0 && land >= LEAST_LAND && w.yards.get(*e).is_none()
        });
        if let Some(house) = idle.map(|(e, _)| e) {
            let kind = w.yard_wanted();
            w.yards.insert(house, Yard::new(Some(kind)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        BuildingKind, Command, Ground, Plot, Resources, Stock, TOWNHOUSE_BEDS, Town,
    };
    use super::*;

    const LARGE: PlotId = PlotId(0);
    const SMALL: PlotId = PlotId(1);

    /// Two houses, on a large plot and a small one, and an empty large plot. No fields.
    fn village(grain: u32, resources: Resources) -> Town {
        let plots = [300, LEAST_LAND - 1, 300];
        let plots = (0u32..).zip(plots).map(|(id, spare_m2)| Plot {
            id: PlotId(id),
            ground: Ground::Village,
            at: (0, 0),
            trees: Permille::ONE,
            by_water: false,
            within: None,
            spare_m2,
        });
        Town::with(3, plots, 8, Stock::new(grain, 400, 0)).with_resources(resources)
    }

    fn choose(w: &mut Town, plot: PlotId, kind: Option<YardKind>) -> Result<(), CommandError> {
        w.apply(&Command::SetYard { plot, kind })
    }

    fn live(w: &mut Town, days: u32) {
        (0..days).for_each(|_| drop(w.step(&[])));
    }

    #[test]
    fn only_a_finished_house_with_land_to_spare_has_a_yard() {
        let garden = Some(YardKind::Garden);
        let mut w = village(400, Resources::default());
        let was = w.state_hash();
        assert_eq!(
            choose(&mut w, SMALL, garden),
            Err(CommandError::NoSpareLand(SMALL))
        );
        let empty = PlotId(2);
        assert_eq!(
            choose(&mut w, empty, garden),
            Err(CommandError::NoHome(empty))
        );
        let trees = Some(YardKind::FruitTrees);
        let none = CommandError::NoResource(Resource::Fruit);
        assert_eq!(choose(&mut w, LARGE, trees), Err(none));
        assert_eq!(w.state_hash(), was, "a refused command changes nothing");
        let build = Command::Build {
            plot: empty,
            kind: BuildingKind::House,
        };
        assert_eq!(w.apply(&build), Ok(()));
        assert_eq!(
            choose(&mut w, empty, garden),
            Err(CommandError::NoHome(empty))
        );
        assert_eq!(choose(&mut w, LARGE, garden), Ok(()));
        let y = w.yard_on(LARGE).expect("a yard");
        assert_eq!((y.kind, y.days), (garden, 0));
        assert_ne!(w.state_hash(), was);
    }

    #[test]
    fn a_garden_gives_by_its_land_once_it_has_grown() {
        let mut w = village(400, Resources::default());
        let mut bare = w.clone();
        assert_eq!(choose(&mut w, LARGE, Some(YardKind::Garden)), Ok(()));
        assert_eq!(choose(&mut bare, LARGE, None), Ok(()));
        let lead = |w: &Town, bare: &Town| {
            w.stock()
                .get(Good::Grain)
                .saturating_sub(bare.stock().get(Good::Grain))
        };
        live(&mut w, YARD_DAYS);
        live(&mut bare, YARD_DAYS);
        assert_eq!(lead(&w, &bare), 0, "nothing is ripe yet");
        assert_eq!(w.flow(Good::Grain).0, 1, "what is shown is whole");
        live(&mut w, 20);
        live(&mut bare, 20);
        let grown = 20 * YardKind::Garden.output(300) / 1000;
        assert!(lead(&w, &bare).abs_diff(grown) <= 1, "{}", lead(&w, &bare));
        assert_eq!(
            YardKind::Garden.output(MOST_LAND),
            YardKind::Garden.output(5_000)
        );
        // Fewer people, less done.
        let full = w.yards_make(YardKind::Garden);
        for (_, g) in w.groups.iter_mut() {
            g.amount = 1;
        }
        assert!(w.yards_make(YardKind::Garden) < full);
    }

    #[test]
    fn animals_eat_only_what_grain_is_to_spare() {
        for (grain, some) in [(400, true), (20, false)] {
            let mut w = village(grain, Resources::default());
            assert_eq!(choose(&mut w, LARGE, Some(YardKind::Pen)), Ok(()));
            live(&mut w, YARD_DAYS);
            let was = w.stock();
            (0..10).for_each(|_| tend(&mut w, &mut Vec::new()));
            let [meat, eaten] = [
                w.stock().get(Good::Meat) - was.get(Good::Meat),
                was.get(Good::Grain) - w.stock().get(Good::Grain),
            ];
            assert_eq!((meat > 0, eaten), (some, meat * GRAIN_PER_MEAT), "{grain}");
        }
    }

    #[test]
    fn a_household_chooses_by_what_there_is_least_of_and_the_players_word_stays() {
        let fruit = Resources::default().and(Resource::Fruit);
        for (grain, has, wants) in [
            (20, fruit, YardKind::Garden),
            (400, fruit, YardKind::FruitTrees),
            (400, Resources::default(), YardKind::Pen),
        ] {
            let mut w = village(grain, has);
            assert_eq!(w.yard_wanted(), wants);
            live(&mut w, 10);
            assert_eq!(w.yard_on(LARGE).and_then(|y| y.kind), Some(wants));
            assert_eq!(w.yard_on(SMALL), None);
        }
        let mut w = village(20, fruit);
        assert_eq!(choose(&mut w, LARGE, None), Ok(()));
        live(&mut w, 60);
        assert_eq!(w.yard_on(LARGE).map(|y| y.kind), Some(None));
        // Asking for what is there already does not start it again.
        for days in [0, 7] {
            assert_eq!(choose(&mut w, LARGE, Some(YardKind::Garden)), Ok(()));
            assert_eq!(w.yard_on(LARGE).map(|y| y.days), Some(days));
            live(&mut w, 7);
        }
        assert_eq!(choose(&mut w, LARGE, Some(YardKind::Pen)), Ok(()));
        assert_eq!(w.yard_on(LARGE).map(|y| y.days), Some(0));
    }

    #[test]
    fn a_yard_outlasts_the_cottage_but_not_the_house() {
        let mut w = village(400, Resources::default());
        assert_eq!(choose(&mut w, LARGE, Some(YardKind::Garden)), Ok(()));
        live(&mut w, YARD_DAYS);
        let made = w.yards_make(YardKind::Garden);
        let (at, _) = w.plot(LARGE).expect("a plot");
        w.start(at, BuildingKind::Townhouse);
        assert_eq!(
            w.yards_make(YardKind::Garden),
            made,
            "it is lived in all the while"
        );
        for (_, b) in w.buildings.iter_mut() {
            b.work = b.kind.labour();
        }
        assert!(w.beds() >= TOWNHOUSE_BEDS);
        assert!(w.yard_on(LARGE).is_some_and(|y| y.is_grown()));
        assert_eq!(w.apply(&Command::Demolish { plot: LARGE }), Ok(()));
        assert_eq!(w.yard_on(LARGE), None);
        assert_eq!(
            (w.yards_make(YardKind::Garden), w.yards.iter().count()),
            (0, 0)
        );
    }

    #[test]
    fn the_same_orders_give_the_same_village() {
        let run = || {
            let mut w = village(200, Resources::default().and(Resource::Fruit));
            live(&mut w, 12);
            let _ = choose(&mut w, LARGE, Some(YardKind::Pen));
            live(&mut w, 200);
            w.state_hash()
        };
        assert_eq!(run(), run());
    }
}
