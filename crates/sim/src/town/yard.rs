//! What a household does with the land it has to spare behind its house. A house on a large plot has
//! room for one yard. What comes of it goes into the village's stock.
//!
//! Most yards grow food: the more land the more of it, and it takes nobody's job, only people to
//! live there. Households choose among those for themselves, by what the village is short of
//! ([`Town::yard_wanted`]). What the player has chosen for a house stays.
//!
//! Behind a townhouse the player can have a workshop put up instead. It is one more place to do a
//! job that is otherwise done in a building of its own, filled and paid like any other.

use super::components::{Building, BuildingKind, GRAIN_PER_MEAT, Good, Job, PlotId, Resource};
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
/// The wood that a workshop behind a house takes, and as much stone, paid when it is begun.
pub const WORKSHOP_COST: u32 = 20;
/// How many work in one.
pub const WORKSHOP_PLACES: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum YardKind {
    /// Beds of vegetables, that count as grain.
    Garden,
    /// A few animals, fed on grain.
    Pen,
    /// Fruit trees, where the parcel suits them.
    FruitTrees,
    /// Beer from grain.
    Brewhouse,
    /// Tools from iron.
    Smithy,
    /// Crafts from stone and wood.
    CraftShop,
}

impl YardKind {
    pub const ALL: [Self; 6] = [
        Self::Garden,
        Self::Pen,
        Self::FruitTrees,
        Self::Brewhouse,
        Self::Smithy,
        Self::CraftShop,
    ];
    /// Those that give food by their land.
    pub const FOOD: [Self; 3] = [Self::Garden, Self::Pen, Self::FruitTrees];

    /// The building whose work is done there, if it is a workshop.
    #[must_use]
    pub const fn works_as(self) -> Option<BuildingKind> {
        match self {
            Self::Brewhouse => Some(BuildingKind::Brewery),
            Self::Smithy => Some(BuildingKind::Blacksmith),
            Self::CraftShop => Some(BuildingKind::Workshop),
            Self::Garden | Self::Pen | Self::FruitTrees => None,
        }
    }

    /// Who works there, if it is a workshop.
    #[must_use]
    pub fn job(self) -> Option<Job> {
        let (job, _) = self.works_as()?.places()?;
        Some(job)
    }

    #[must_use]
    pub const fn makes(self) -> Good {
        match self {
            Self::Garden => Good::Grain,
            Self::Pen => Good::Meat,
            Self::FruitTrees => Good::Fruit,
            Self::Brewhouse => Good::Beer,
            Self::Smithy => Good::Tools,
            Self::CraftShop => Good::Crafts,
        }
    }

    /// The resource its parcel must have, if any.
    #[must_use]
    pub const fn needs(self) -> Option<Resource> {
        match self {
            Self::FruitTrees => Some(Resource::Fruit),
            _ => None,
        }
    }

    /// What a square metre gives in a day, in thousandths. A person eats one of a kind of food a day.
    const fn yield_of_a_metre(self) -> u32 {
        match self {
            Self::Garden => 5,
            Self::Pen => 2,
            Self::FruitTrees => 4,
            Self::Brewhouse | Self::Smithy | Self::CraftShop => 0,
        }
    }

    /// The food that comes of it in a day on so much land, in thousandths, once it is grown and with
    /// a full house.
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

    /// Whether the house on `plot` could have a yard of this kind now, and the house if so.
    ///
    /// # Errors
    /// Returns why it could not.
    pub fn can_have_yard(&self, plot: PlotId, kind: YardKind) -> Result<Entity, CommandError> {
        let house = self.house_on(plot)?;
        if self.spare_land(plot) < LEAST_LAND {
            return Err(CommandError::NoSpareLand(plot));
        }
        if let Some(r) = kind.needs().filter(|r| !self.has(*r)) {
            return Err(CommandError::NoResource(r));
        }
        if kind.works_as().is_some() {
            let b = self.buildings.get(house);
            if !b.is_some_and(|b| b.kind == BuildingKind::Townhouse && b.is_finished()) {
                return Err(CommandError::NoTownhouse(plot));
            }
            let needs = WORKSHOP_COST;
            if self.stock().get(Good::Wood) < needs {
                return Err(CommandError::NotEnoughWood { needs });
            }
            if self.stock().get(Good::Stone) < needs {
                return Err(CommandError::NotEnoughStone { needs });
            }
        }
        Ok(house)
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
        let house = self.house_on(plot)?;
        let was = self.yards.get(house).copied();
        if was.is_some_and(|y| y.kind == kind) {
            return Ok(());
        }
        if let Some(kind) = kind {
            self.can_have_yard(plot, kind)?;
            if kind.works_as().is_some() {
                self.take_stock(Good::Wood, WORKSHOP_COST);
                self.take_stock(Good::Stone, WORKSHOP_COST);
            }
        }
        self.yards.insert(house, Yard::new(kind));
        if let Some(job) = was.and_then(|y| y.kind?.job()) {
            self.close_posts(job);
        }
        Ok(())
    }

    /// The finished workshops behind houses where the work of a kind of building is done.
    #[must_use]
    pub fn workshops(&self, of: BuildingKind) -> u32 {
        let all = self.yards.iter();
        let there =
            all.filter(|(_, y)| y.is_grown() && y.kind.and_then(YardKind::works_as) == Some(of));
        super::count(there)
    }

    /// Of a building that is about to go: the job done behind it.
    pub(super) fn job_behind(&self, house: Entity, b: &Building) -> Option<Job> {
        self.yards.get(house).filter(|_| b.beds() > 0)?.kind?.job()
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
pub fn tend(w: &mut Town, events: &mut Vec<Event>) {
    for kind in [YardKind::Garden, YardKind::FruitTrees] {
        w.add_thousandths(kind.makes(), w.yards_make(kind));
    }
    let ready = w.whole(5, w.yards_make(YardKind::Pen));
    let meat = ready.min(w.spare(&w.stock(), Good::Grain) / GRAIN_PER_MEAT);
    if w.take_stock(Good::Grain, meat * GRAIN_PER_MEAT) {
        w.add_stock(Good::Meat, meat);
        w.has_used(Good::Grain, meat * GRAIN_PER_MEAT);
    }
    let mut ready = Vec::new();
    for (_, y) in w.yards.iter_mut() {
        let was = y.is_grown();
        y.days = (y.days + 1).min(YARD_DAYS);
        ready.extend(y.kind.filter(|_| y.is_grown() && !was));
    }
    for kind in ready {
        if let Some(job) = kind.job() {
            w.open_posts_for(job, WORKSHOP_PLACES);
            events.push(Event::WorkshopReady { kind });
        }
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
        Class, Command, Education, Ground, Plot, Resources, Stock, TOWNHOUSE_BEDS, Town,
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

    /// The village with a finished townhouse on the large plot, one of its people fit for any job
    /// but teaching, and stone and iron.
    fn with_townhouse(stone: u32) -> Town {
        let mut w = village(400, Resources::default());
        let (at, _) = w.plot(LARGE).expect("a plot");
        w.start(at, BuildingKind::Townhouse);
        for (_, b) in w.buildings.iter_mut() {
            b.work = b.kind.labour();
        }
        w.add_stock(Good::Stone, stone);
        w.add_stock(Good::Iron, 100);
        let (first, _) = w.groups.iter().next().expect("people");
        let mut able = w.take_out(first, 2).expect("two of them");
        able.kind.class = Class::Townsfolk;
        able.kind.education = Education::Basic;
        able.kind.job = None;
        w.join(able);
        w
    }

    #[test]
    fn only_a_townhouse_has_a_workshop_and_it_is_paid_for_once() {
        let smithy = Some(YardKind::Smithy);
        let mut w = village(400, Resources::default());
        w.add_stock(Good::Stone, 100);
        let no = Err(CommandError::NoTownhouse(LARGE));
        assert_eq!(choose(&mut w, LARGE, smithy), no);
        let (at, _) = w.plot(LARGE).expect("a plot");
        w.start(at, BuildingKind::Townhouse);
        assert_eq!(choose(&mut w, LARGE, smithy), no, "it is not finished");

        let mut w = with_townhouse(WORKSHOP_COST - 1);
        let was = w.state_hash();
        let needs = WORKSHOP_COST;
        assert_eq!(
            choose(&mut w, LARGE, smithy),
            Err(CommandError::NotEnoughStone { needs })
        );
        assert_eq!(w.state_hash(), was, "a refused command changes nothing");

        w.add_stock(Good::Stone, 1);
        let wood = w.stock().get(Good::Wood);
        for _ in 0..2 {
            assert_eq!(choose(&mut w, LARGE, smithy), Ok(()));
            let left = [Good::Wood, Good::Stone].map(|g| w.stock().get(g));
            assert_eq!(left, [wood - WORKSHOP_COST, 0]);
        }
    }

    #[test]
    fn a_workshop_is_one_more_place_for_its_job() {
        for kind in YardKind::ALL {
            let Some((job, of)) = kind.job().zip(kind.works_as()) else {
                continue;
            };
            let mut w = with_townhouse(200);
            assert_eq!(choose(&mut w, LARGE, Some(kind)), Ok(()));
            let mut events = Vec::new();
            (1..YARD_DAYS).for_each(|_| tend(&mut w, &mut events));
            assert_eq!((w.places(job), w.posts(job)), (Some(0), 0), "{kind:?}");
            assert!(events.is_empty());
            tend(&mut w, &mut events);
            assert_eq!(events, [Event::WorkshopReady { kind }]);
            assert_eq!((w.places(job), w.posts(job)), (Some(1), 1), "{kind:?}");

            w.fill(job, 1);
            assert_eq!(w.workers(job), 1, "{kind:?}");
            let (_, full) = of.places().expect("places");
            let fair = w.hands(job) * of.output() / full;
            assert!(w.makes_thousandths(job).abs_diff(fair) <= 1, "{kind:?}");
            let was = w.stock();
            (0..10).for_each(|_| w.turn(job));
            let made = w.stock().get(kind.makes()) - was.get(kind.makes());
            assert!(made > 0, "{kind:?}");
            for (g, n) in of.uses() {
                let used = was.get(*g) - w.stock().get(*g);
                assert_eq!(used, made / of.lot() * n, "{kind:?} {g:?}");
            }
        }
    }

    #[test]
    fn whoever_worked_in_a_workshop_is_idle_when_it_goes() {
        let ways = [
            Command::Demolish { plot: LARGE },
            Command::SetYard {
                plot: LARGE,
                kind: Some(YardKind::Garden),
            },
            Command::SetYard {
                plot: LARGE,
                kind: None,
            },
        ];
        for way in ways {
            let mut w = with_townhouse(200);
            assert_eq!(choose(&mut w, LARGE, Some(YardKind::Brewhouse)), Ok(()));
            (0..YARD_DAYS).for_each(|_| tend(&mut w, &mut Vec::new()));
            w.fill(Job::Brewer, 1);
            let people = w.population();
            assert_eq!(w.workers(Job::Brewer), 1);
            assert_eq!(w.apply(&way), Ok(()));
            assert_eq!((w.workers(Job::Brewer), w.posts(Job::Brewer)), (0, 0));
            assert_eq!(w.population(), people);
        }
    }

    #[test]
    fn no_household_starts_a_workshop_by_itself() {
        let mut w = with_townhouse(200);
        live(&mut w, 30);
        let kind = w.yard_on(LARGE).and_then(|y| y.kind).expect("a yard");
        assert_eq!(kind.works_as(), None);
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
