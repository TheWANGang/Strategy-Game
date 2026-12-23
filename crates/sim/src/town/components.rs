//! Components of the village demo. Each is plain data; the rules live in [`super::systems`].

use crate::ecs::{Entity, Fnv, Permille, StateHash};

/// A plot's number in whatever laid out the village. The sim never looks behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlotId(pub u32);

/// What kind of ground a plot is, which decides what can stand on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ground {
    /// A plot along a street.
    Village,
    /// Open land round the village.
    Field,
}

/// A piece of land something can be built on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plot {
    pub id: PlotId,
    pub ground: Ground,
    /// Where it is, in metres from anywhere, as long as it is the same for every plot.
    pub at: (i32, i32),
    /// How much of the land round it is under trees: 1 is closed forest.
    pub trees: Permille,
    /// It lies by a river, a lake or the sea.
    pub by_water: bool,
}

impl Plot {
    /// Whether another plot is within `metres` of this one.
    #[must_use]
    pub fn is_near(&self, other: &Self, metres: u32) -> bool {
        let off = |a: i32, b: i32| i64::from(a.abs_diff(b));
        let (x, y) = (off(self.at.0, other.at.0), off(self.at.1, other.at.1));
        let far = i64::from(metres);
        x <= far && y <= far && x * x + y * y <= far * far
    }
}

/// Something a parcel has by nature, that some buildings cannot do without.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Resource {
    /// There is sea to fish in.
    Fish,
    /// Game in the woods, which hunting uses up ([`super::Town::hunt`]).
    Hunt,
    /// Fruit trees do well here.
    Fruit,
}

impl Resource {
    pub const ALL: [Self; 3] = [Self::Fish, Self::Hunt, Self::Fruit];
}

/// Which resources a parcel has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Resources([bool; Resource::ALL.len()]);

impl Resources {
    /// These and one more.
    #[must_use]
    pub const fn and(mut self, r: Resource) -> Self {
        self.0[r as usize] = true;
        self
    }

    /// These but for one.
    #[must_use]
    pub const fn without(mut self, r: Resource) -> Self {
        self.0[r as usize] = false;
        self
    }

    #[must_use]
    pub const fn has(self, r: Resource) -> bool {
        self.0[r as usize]
    }
}

/// Grain animals eat for each unit of meat they give.
pub const GRAIN_PER_MEAT: u32 = 3;

/// What can be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BuildingKind {
    House,
    Farm,
    /// Fruit trees, where the parcel suits them.
    Orchard,
    /// Animals kept for meat, fed on grain.
    AnimalFarm,
    WoodcuttersHut,
    HuntsmansCabin,
    /// Meat for few hands and nothing else, where there is fish, on a plot by water.
    Fishery,
    Church,
    TradingPost,
}

impl BuildingKind {
    pub const ALL: [Self; 9] = [
        Self::House,
        Self::Farm,
        Self::Orchard,
        Self::AnimalFarm,
        Self::WoodcuttersHut,
        Self::HuntsmansCabin,
        Self::Fishery,
        Self::Church,
        Self::TradingPost,
    ];

    /// The ground it has to stand on.
    #[must_use]
    pub const fn ground(self) -> Ground {
        match self {
            Self::Farm | Self::Orchard | Self::AnimalFarm => Ground::Field,
            _ => Ground::Village,
        }
    }

    /// Days of one builder's work it takes to put up.
    #[must_use]
    pub const fn labour(self) -> u32 {
        match self {
            Self::House => 24,
            Self::Farm | Self::Orchard | Self::AnimalFarm => 20,
            Self::WoodcuttersHut | Self::HuntsmansCabin | Self::Fishery => 16,
            Self::Church => 90,
            Self::TradingPost => 60,
        }
    }

    /// The wood it takes, paid when it is started.
    #[must_use]
    pub const fn wood(self) -> u32 {
        match self {
            Self::House | Self::WoodcuttersHut | Self::HuntsmansCabin | Self::Fishery => 0,
            Self::Farm | Self::Orchard | Self::AnimalFarm => 10,
            Self::Church => 60,
            Self::TradingPost => 120,
        }
    }

    /// Who works there and how many it takes to run it fully, if anybody does. With fewer it
    /// does its share.
    #[must_use]
    pub const fn places(self) -> Option<(Job, u32)> {
        match self {
            Self::Farm => Some((Job::Farmer, 4)),
            Self::Orchard => Some((Job::TreeKeeper, 4)),
            Self::AnimalFarm => Some((Job::Herder, 2)),
            Self::WoodcuttersHut => Some((Job::Woodcutter, 2)),
            Self::HuntsmansCabin => Some((Job::Hunter, 3)),
            Self::Fishery => Some((Job::Fisher, 2)),
            Self::Church => Some((Job::Priest, 2)),
            Self::House | Self::TradingPost => None,
        }
    }

    /// What it makes, if it makes a good.
    #[must_use]
    pub const fn makes(self) -> Option<Good> {
        match self {
            Self::Farm => Some(Good::Grain),
            Self::Orchard => Some(Good::Fruit),
            Self::WoodcuttersHut => Some(Good::Wood),
            Self::HuntsmansCabin | Self::AnimalFarm | Self::Fishery => Some(Good::Meat),
            Self::House | Self::Church | Self::TradingPost => None,
        }
    }

    /// Whether it can only stand by water.
    #[must_use]
    pub const fn by_water(self) -> bool {
        matches!(self, Self::Fishery)
    }

    /// The resource its parcel must have, if any.
    #[must_use]
    pub const fn needs(self) -> Option<Resource> {
        match self {
            Self::Fishery => Some(Resource::Fish),
            Self::HuntsmansCabin => Some(Resource::Hunt),
            Self::Orchard => Some(Resource::Fruit),
            _ => None,
        }
    }

    /// What it makes in a day, fully staffed on the best ground, if it makes a good. A person
    /// eats one of each kind of food they have, and a home burns one wood.
    #[must_use]
    pub const fn output(self) -> u32 {
        match self {
            Self::Farm => 15,
            Self::Orchard => 12,
            Self::WoodcuttersHut | Self::AnimalFarm | Self::Fishery => 10,
            // Twice the other meat, while the game lasts.
            Self::HuntsmansCabin => 20,
            Self::House | Self::Church | Self::TradingPost => 0,
        }
    }

    /// What it uses up for each unit it makes, if anything.
    #[must_use]
    pub const fn uses(self) -> Option<(Good, u32)> {
        match self {
            Self::AnimalFarm => Some((Good::Grain, GRAIN_PER_MEAT)),
            _ => None,
        }
    }
}

/// Something built, or being built, on a plot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Building {
    pub kind: BuildingKind,
    pub plot: Entity,
    /// Days of work done on it so far, up to [`BuildingKind::labour`].
    pub work: u32,
}

impl Building {
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.work >= self.kind.labour()
    }

    /// How far it is built.
    #[must_use]
    pub fn progress(&self) -> Permille {
        Permille::ratio(self.work, self.kind.labour())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Job {
    Farmer,
    /// Looks after an orchard.
    TreeKeeper,
    /// Looks after animals.
    Herder,
    Woodcutter,
    Hunter,
    Fisher,
    /// Has to have a basic education to do any good.
    Priest,
    Builder,
}

impl Job {
    pub const ALL: [Self; 8] = [
        Self::Farmer,
        Self::TreeKeeper,
        Self::Herder,
        Self::Woodcutter,
        Self::Hunter,
        Self::Fisher,
        Self::Priest,
        Self::Builder,
    ];

    /// Where it is done, unless it is done anywhere.
    #[must_use]
    pub const fn workplace(self) -> Option<BuildingKind> {
        match self {
            Self::Farmer => Some(BuildingKind::Farm),
            Self::TreeKeeper => Some(BuildingKind::Orchard),
            Self::Herder => Some(BuildingKind::AnimalFarm),
            Self::Woodcutter => Some(BuildingKind::WoodcuttersHut),
            Self::Hunter => Some(BuildingKind::HuntsmansCabin),
            Self::Fisher => Some(BuildingKind::Fishery),
            Self::Priest => Some(BuildingKind::Church),
            Self::Builder => None,
        }
    }

    /// Whether they put up a workplace of their own when there is none for them, if the village
    /// does that ([`Village::builds_farms`]): those who work a field.
    #[must_use]
    pub fn builds_own(self) -> bool {
        self.workplace().map(BuildingKind::ground) == Some(Ground::Field)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Good {
    Grain,
    Wood,
    Meat,
    Fruit,
}

impl Good {
    pub const ALL: [Self; 4] = [Self::Grain, Self::Wood, Self::Meat, Self::Fruit];
    /// Those people eat.
    pub const FOOD: [Self; 3] = [Self::Grain, Self::Fruit, Self::Meat];

    /// Whether people without work can gather it for themselves.
    #[must_use]
    pub const fn is_gathered(self) -> bool {
        matches!(self, Self::Grain | Self::Wood)
    }
}

/// What a peasant asks of the village. Each can be met by one or more goods or buildings; a
/// peasant is content with one of them for each (Iulia's table of demands: other classes will
/// ask for more).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Need {
    /// Any one kind of food.
    Food,
    /// Wood for the fire at home.
    Warmth,
    /// A bed in a house.
    Shelter,
    /// A second kind of food.
    Variety,
    /// A church to go to.
    Community,
    /// Beer, wine or mead. Nothing makes any yet.
    Drinks,
    /// A trading post. Without one nobody moves in either ([`super::systems::arrive`]).
    Connection,
}

impl Need {
    pub const ALL: [Self; 7] = [
        Self::Food,
        Self::Warmth,
        Self::Shelter,
        Self::Variety,
        Self::Community,
        Self::Drinks,
        Self::Connection,
    ];

    /// Whether it is something people cannot live without. The others are wants: they make
    /// life better, and nobody leaves for lack of them.
    #[must_use]
    pub const fn is_basic(self) -> bool {
        matches!(self, Self::Food | Self::Warmth | Self::Shelter)
    }
}

/// What people are, which decides what they need and what they may do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    #[default]
    Peasant,
}

/// What people have learnt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Education {
    #[default]
    None,
    /// Can read and write.
    Basic,
}

/// How much more work people do for each level of education, in thousandths of a day's work.
pub const PER_LEVEL: u32 = 100;

impl Education {
    /// How many levels it is above none.
    #[must_use]
    pub const fn level(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Basic => 1,
        }
    }
}

/// How people feel: their happiness in four stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mood {
    Rebellious,
    Unhappy,
    Content,
    Happy,
}

impl Mood {
    /// The stage a happiness falls in: a quarter each.
    #[must_use]
    pub const fn at(happiness: Permille) -> Self {
        match happiness.get() {
            0..250 => Self::Rebellious,
            250..500 => Self::Unhappy,
            500..750 => Self::Content,
            _ => Self::Happy,
        }
    }

    /// How much of a day's work people do in a day, before their education counts.
    #[must_use]
    pub const fn speed(self) -> Permille {
        match self {
            Self::Rebellious => Permille::new(800),
            Self::Unhappy => Permille::new(900),
            Self::Content | Self::Happy => Permille::ONE,
        }
    }
}

/// What sets one group of people apart from another. There is one group of each kind at most.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Kind {
    pub class: Class,
    pub education: Education,
    /// What they do, if anything.
    pub job: Option<Job>,
}

impl Kind {
    #[must_use]
    pub fn is_educated(&self) -> bool {
        self.education >= Education::Basic
    }
}

/// How happy people are who have all they cannot live without, and nothing else.
pub const FROM_NEEDS: Permille = Permille::new(350);

/// A group of people of one kind. What cannot be counted off in whole people, how well each
/// need is met and how long life has been too hard, is held as the average over the group; it
/// stays right as people come and go because groups mix by their size ([`Group::mix`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub kind: Kind,
    pub amount: u32,
    met: [Permille; Need::ALL.len()],
    /// Days in a row that life here has been too hard.
    pub misery: u32,
}

impl Group {
    /// `amount` people with every need met this far.
    #[must_use]
    pub const fn new(kind: Kind, amount: u32, met: Permille) -> Self {
        Self {
            kind,
            amount,
            met: [met; Need::ALL.len()],
            misery: 0,
        }
    }

    #[must_use]
    pub const fn need(&self, n: Need) -> Permille {
        self.met[n as usize]
    }

    pub fn set_need(&mut self, n: Need, to: Permille) {
        self.met[n as usize] = to;
    }

    /// From 0 to 1: [`FROM_NEEDS`] when they have all they cannot live without, and the rest
    /// when they have all they want as well.
    #[must_use]
    pub fn happiness(&self) -> Permille {
        let average = |basic: bool| {
            let of = Need::ALL.iter().filter(|n| n.is_basic() == basic);
            let (sum, n) = of.fold((0, 0), |(sum, n), need| {
                (sum + u32::from(self.need(*need).get()), n + 1000)
            });
            (sum, n)
        };
        let part = |(sum, n): (u32, u32), counts: Permille| sum * u32::from(counts.get()) / n;
        let wants = Permille::ONE.saturating_sub(FROM_NEEDS);
        let all = part(average(true), FROM_NEEDS) + part(average(false), wants);
        Permille::new(u16::try_from(all).unwrap_or(1000))
    }

    #[must_use]
    pub fn mood(&self) -> Mood {
        Mood::at(self.happiness())
    }

    /// How much work each of them does, in thousandths of a day's work: less if unhappy, more for
    /// each level of education, whatever the job. The two add up.
    #[must_use]
    pub fn speed(&self) -> u32 {
        u32::from(self.mood().speed().get()) + PER_LEVEL * self.kind.education.level()
    }

    /// Whether something they cannot live without has been met for less than `share` of them.
    #[must_use]
    pub fn lacks(&self, share: Permille) -> bool {
        let mut basic = Need::ALL.iter().filter(|n| n.is_basic());
        basic.any(|n| self.need(*n) < share)
    }

    /// Takes in the people of `other`, whatever kind they were: the averages come to lie
    /// between the two, nearer the larger group's.
    pub(super) fn mix(&mut self, other: &Self) {
        let (a, b) = (u64::from(self.amount), u64::from(other.amount));
        let all = a + b;
        if all == 0 {
            return;
        }
        // To the nearest, so that moving people one by one does not wear the average down.
        let mean = |x: u64, y: u64| (x * a + y * b + all / 2) / all;
        for (mine, theirs) in self.met.iter_mut().zip(other.met) {
            let to = mean(u64::from(mine.get()), u64::from(theirs.get()));
            *mine = Permille::new(u16::try_from(to).unwrap_or(1000));
        }
        let misery = mean(u64::from(self.misery), u64::from(other.misery));
        self.misery = u32::try_from(misery).unwrap_or(u32::MAX);
        self.amount = self.amount.saturating_add(other.amount);
    }
}

/// What the village holds, shared by everybody.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stock([u32; Good::ALL.len()]);

impl Stock {
    /// No fruit: that has to be grown first.
    #[must_use]
    pub const fn new(grain: u32, wood: u32, meat: u32) -> Self {
        Self([grain, wood, meat, 0])
    }

    #[must_use]
    pub const fn get(&self, g: Good) -> u32 {
        self.0[g as usize]
    }

    pub(super) fn add(&mut self, g: Good, n: u32) {
        let have = &mut self.0[g as usize];
        *have = have.saturating_add(n);
    }

    /// Takes `n` if there is that much. False, and nothing taken, if not.
    pub(super) fn take(&mut self, g: Good, n: u32) -> bool {
        let have = &mut self.0[g as usize];
        let enough = *have >= n;
        if enough {
            *have -= n;
        }
        enough
    }
}

/// The village itself: one entity holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Village {
    pub stock: Stock,
    /// What its parcel has by nature.
    pub resources: Resources,
    /// Thousandths of meat still running about in its woods.
    pub hunt: u32,
    /// Days since somebody last moved in or the village last put newcomers off.
    pub since_arrival: u32,
    /// Of each good, whether there was enough yesterday for all who would have had it.
    pub enough: [bool; Good::ALL.len()],
    /// Whether farms are started by themselves when more farmers or herders are asked for.
    pub builds_farms: bool,
    /// Days the one who is learning to read alone, and the one at church, have been at it.
    pub learning: [u32; 2],
    /// Thousandths of a day's work left over from yesterday, of farmers building their farm, of
    /// builders and of herders building theirs: work goes into a building by whole days, whatever
    /// people's speed. Then of meat still on the hoof, and of tree keepers planting theirs.
    pub spare_work: [u32; 5],
    /// The same of each good.
    pub spare_goods: [u32; Good::ALL.len()],
}

impl StateHash for Plot {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u32(self.id.0);
        h.write_u8(self.ground as u8);
        h.write_u32(self.at.0.cast_unsigned());
        h.write_u32(self.at.1.cast_unsigned());
        self.trees.hash_into(h);
        self.by_water.hash_into(h);
    }
}

impl StateHash for Building {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(self.kind as u8);
        self.plot.hash_into(h);
        h.write_u32(self.work);
    }
}

impl StateHash for Group {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(self.kind.class as u8);
        h.write_u8(self.kind.education as u8);
        h.write_u8(self.kind.job.map_or(0, |j| j as u8 + 1));
        h.write_u32(self.amount);
        for m in self.met {
            m.hash_into(h);
        }
        h.write_u32(self.misery);
    }
}

impl StateHash for Village {
    fn hash_into(&self, h: &mut Fnv) {
        for n in self.stock.0 {
            h.write_u32(n);
        }
        for r in self.resources.0 {
            r.hash_into(h);
        }
        h.write_u32(self.hunt);
        h.write_u32(self.since_arrival);
        for s in self.enough {
            s.hash_into(h);
        }
        self.builds_farms.hash_into(h);
        for days in self
            .learning
            .into_iter()
            .chain(self.spare_work)
            .chain(self.spare_goods)
        {
            h.write_u32(days);
        }
    }
}
