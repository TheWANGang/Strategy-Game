//! Components of the village demo. Each is plain data; the rules live in [`super::systems`].

use serde::{Deserialize, Deserializer, Serialize};

use super::balance::building;
pub use super::balance::people::*;
use super::market::{Books, FIRST_PRICE, FIRST_TAX, POCKET};
use super::saved::{By, row};
use crate::ecs::{Entity, Fnv, Permille, StateHash};

/// A plot's number in whatever laid out the village. The sim never looks behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PlotId(pub u32);

/// What kind of ground a plot is, which decides what can stand on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Ground {
    /// A plot along a street.
    Village,
    /// Open land round the village.
    Field,
    /// By water that carries boats.
    Shore,
}

/// A piece of land something can be built on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plot {
    pub id: PlotId,
    pub ground: Ground,
    /// Where it is, in metres from anywhere, as long as it is the same for every plot.
    pub at: (i32, i32),
    /// How much of the land round it is under trees: 1 is closed forest.
    pub trees: Permille,
    /// The field it is a small part of. It can only be built on once that is
    /// [urbanised](BuildingKind::Urban).
    pub within: Option<PlotId>,
    /// The land left over behind a house if one stands there, in square metres ([`super::yard`]).
    pub spare_m2: u32,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Resource {
    /// There is sea to fish in.
    Fish,
    /// Game in the woods, which hunting uses up ([`super::Town::hunt`]).
    Hunt,
    /// Fruit trees do well here.
    Fruit,
    /// Rock to break stone from.
    Stone,
    /// Ore to dig for.
    Iron,
}

impl Resource {
    pub const ALL: [Self; 5] = [Self::Fish, Self::Hunt, Self::Fruit, Self::Stone, Self::Iron];
}

/// How good the land of a parcel is for growing things. Unlike a [`Resource`], every parcel has some.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Soil {
    Poor,
    #[default]
    Fair,
    Rich,
}

impl Soil {
    pub const ALL: [Self; 3] = [Self::Poor, Self::Fair, Self::Rich];

    /// What farms and vegetable gardens give, in thousandths of what they do on fair soil.
    #[must_use]
    pub const fn grows(self) -> u32 {
        super::balance::soil::GROWS[self as usize]
    }

    /// What comes of `n` that would grow on fair soil.
    pub(super) fn of(self, n: u32) -> u32 {
        let n = u64::from(n) * u64::from(self.grows()) / 1000;
        u32::try_from(n).unwrap_or(u32::MAX)
    }
}

/// What a parcel has by nature: which resources, and how good its soil is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resources {
    #[serde(flatten, with = "By::<Resource>")]
    has: [bool; Resource::ALL.len()],
    /// Not in saves from before there was any difference.
    #[serde(default)]
    soil: Soil,
}

impl Resources {
    /// These and one more.
    #[must_use]
    pub const fn and(mut self, r: Resource) -> Self {
        self.has[r as usize] = true;
        self
    }

    /// These but for one.
    #[must_use]
    pub const fn without(mut self, r: Resource) -> Self {
        self.has[r as usize] = false;
        self
    }

    #[must_use]
    pub const fn has(self, r: Resource) -> bool {
        self.has[r as usize]
    }

    /// The same on other soil.
    #[must_use]
    pub const fn on(mut self, soil: Soil) -> Self {
        self.soil = soil;
        self
    }

    #[must_use]
    pub const fn soil(self) -> Soil {
        self.soil
    }
}

/// How far a player has come, which decides what they may build. It never goes back.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Stage {
    #[default]
    Peasants,
    /// Townsfolk live somewhere: everything can be built.
    Townsfolk,
}

/// What can be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
    #[serde(alias = "Fishery")]
    Dock,
    Church,
    TradingPost,
    /// Stone, out of a field.
    Quarry,
    /// Cider from fruit.
    CiderPress,
    /// A house for townsfolk. A peasant house is made into one, and lived in all the while.
    Townhouse,
    /// Bread from grain.
    Bakery,
    /// Beer from grain.
    Brewery,
    /// Company, as long as there is something to pour.
    Alehouse,
    /// Crafts from stone and wood.
    Workshop,
    IronMine,
    /// Tools from iron.
    Blacksmith,
    /// Teaches far more people to read than a church.
    Schoolhouse,
    /// A lane through a field, with small plots along it for other buildings.
    Urban,
    /// Where somebody keeps the village's ledger for the player ([`super::hall`]).
    GuildHall,
}

impl BuildingKind {
    pub const ALL: [Self; 21] = [
        Self::House,
        Self::Farm,
        Self::Orchard,
        Self::AnimalFarm,
        Self::WoodcuttersHut,
        Self::HuntsmansCabin,
        Self::Dock,
        Self::Church,
        Self::TradingPost,
        Self::Quarry,
        Self::CiderPress,
        Self::Townhouse,
        Self::Bakery,
        Self::Brewery,
        Self::Alehouse,
        Self::Workshop,
        Self::IronMine,
        Self::Blacksmith,
        Self::Schoolhouse,
        Self::Urban,
        Self::GuildHall,
    ];

    /// How far the player must have come to build it. The first townhouse is what gets them
    /// there: it takes somebody in the village who would rise, and nothing else.
    #[must_use]
    pub const fn stage(self) -> Stage {
        match self {
            Self::Townhouse
            | Self::Bakery
            | Self::Brewery
            | Self::Alehouse
            | Self::Workshop
            | Self::IronMine
            | Self::Blacksmith
            | Self::Schoolhouse
            | Self::Urban => Stage::Townsfolk,
            _ => Stage::Peasants,
        }
    }

    /// The ground it has to stand on.
    #[must_use]
    pub const fn ground(self) -> Ground {
        match self {
            Self::Farm
            | Self::Orchard
            | Self::AnimalFarm
            | Self::Quarry
            | Self::IronMine
            | Self::Urban => Ground::Field,
            Self::Dock => Ground::Shore,
            _ => Ground::Village,
        }
    }

    /// Days of one builder's work it takes to put up.
    #[must_use]
    pub const fn labour(self) -> u32 {
        building(self).labour
    }

    /// The wood it takes, paid when it is started.
    #[must_use]
    pub const fn wood(self) -> u32 {
        building(self).wood
    }

    /// The stone it takes, paid with the wood.
    #[must_use]
    pub const fn stone(self) -> u32 {
        building(self).stone
    }

    /// Who works there and how many it takes to run it fully, if anybody does. With fewer it
    /// does its share.
    #[must_use]
    pub const fn places(self) -> Option<(Job, u32)> {
        let job = match self {
            Self::Farm => Job::Farmer,
            Self::Orchard => Job::TreeKeeper,
            Self::AnimalFarm => Job::Herder,
            Self::WoodcuttersHut => Job::Woodcutter,
            Self::HuntsmansCabin => Job::Hunter,
            Self::Dock => Job::Fisher,
            Self::Church => Job::Priest,
            Self::Quarry => Job::Digger,
            Self::CiderPress => Job::CiderMaker,
            Self::Bakery => Job::Baker,
            Self::Brewery => Job::Brewer,
            Self::Alehouse => Job::Bartender,
            Self::Workshop => Job::Crafter,
            Self::IronMine => Job::Miner,
            Self::Blacksmith => Job::Smith,
            Self::Schoolhouse => Job::Teacher,
            Self::House | Self::TradingPost | Self::Townhouse | Self::Urban | Self::GuildHall => {
                return None;
            }
        };
        Some((job, building(self).staff))
    }

    /// What it makes, if it makes a good.
    #[must_use]
    pub const fn makes(self) -> Option<Good> {
        match self {
            Self::Farm => Some(Good::Grain),
            Self::Orchard => Some(Good::Fruit),
            Self::WoodcuttersHut => Some(Good::Wood),
            Self::HuntsmansCabin | Self::AnimalFarm | Self::Dock => Some(Good::Meat),
            Self::Quarry => Some(Good::Stone),
            Self::CiderPress => Some(Good::Cider),
            Self::Bakery => Some(Good::Bread),
            Self::Brewery => Some(Good::Beer),
            Self::Workshop => Some(Good::Crafts),
            Self::IronMine => Some(Good::Iron),
            Self::Blacksmith => Some(Good::Tools),
            Self::House
            | Self::Church
            | Self::TradingPost
            | Self::Townhouse
            | Self::Alehouse
            | Self::Schoolhouse
            | Self::Urban
            | Self::GuildHall => None,
        }
    }

    /// Whether a village has one at most.
    #[must_use]
    pub const fn is_only_one(self) -> bool {
        matches!(self, Self::GuildHall)
    }

    /// The resource its parcel must have, if any.
    #[must_use]
    pub const fn needs(self) -> Option<Resource> {
        match self {
            Self::HuntsmansCabin => Some(Resource::Hunt),
            Self::Orchard => Some(Resource::Fruit),
            Self::Quarry => Some(Resource::Stone),
            Self::IronMine => Some(Resource::Iron),
            _ => None,
        }
    }

    /// What it makes in a day, fully staffed on the best ground, if it makes a good. A person
    /// eats one of each kind of food they have, and a home burns one wood.
    #[must_use]
    pub const fn output(self) -> u32 {
        building(self).output
    }

    /// What else comes of the work in a day, fully staffed, whatever the land is like. It goes up
    /// and down with what it [makes](BuildingKind::makes).
    #[must_use]
    pub const fn makes_too(self) -> Option<(Good, u32)> {
        match self {
            // What is pruned, and old trees.
            Self::Orchard => Some((Good::Wood, 4)),
            _ => None,
        }
    }

    /// What it uses up for each [`BuildingKind::lot`] it makes, if anything.
    #[must_use]
    pub const fn uses(self) -> &'static [(Good, u32)] {
        match self {
            Self::AnimalFarm => &[(Good::Grain, GRAIN_PER_MEAT)],
            Self::CiderPress => &[(Good::Fruit, 1)],
            Self::Bakery | Self::Brewery => &[(Good::Grain, 1)],
            Self::Workshop => &[(Good::Stone, 1), (Good::Wood, 1)],
            Self::Blacksmith => &[(Good::Iron, 1)],
            _ => &[],
        }
    }

    /// How many units it makes at a time.
    #[must_use]
    pub const fn lot(self) -> u32 {
        match self {
            Self::CiderPress => CIDER_PER_FRUIT,
            Self::Bakery => BREAD_PER_GRAIN,
            Self::Brewery => BEER_PER_GRAIN,
            Self::Workshop => CRAFTS_PER_LOT,
            _ => 1,
        }
    }

    /// Whether it makes twice as much with tools. Each that is worked in wears out one a day.
    #[must_use]
    pub const fn takes_tools(self) -> bool {
        matches!(self, Self::Farm | Self::Quarry)
    }
}

/// Something built, or being built, on a plot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

    /// The beds in it.
    #[must_use]
    pub fn beds(&self) -> u32 {
        match (self.kind, self.is_finished()) {
            (BuildingKind::Townhouse, true) => super::TOWNHOUSE_BEDS,
            // Those of the house it was.
            (BuildingKind::Townhouse, false) | (BuildingKind::House, true) => super::BEDS,
            _ => 0,
        }
    }

    /// How far it is built.
    #[must_use]
    pub fn progress(&self) -> Permille {
        Permille::ratio(self.work, self.kind.labour())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
    /// Breaks stone in a quarry.
    Digger,
    CiderMaker,
    Miner,
    Baker,
    Brewer,
    Bartender,
    Crafter,
    Smith,
    /// Has to have a high education to do any good.
    Teacher,
}

impl Job {
    pub const ALL: [Self; 17] = [
        Self::Farmer,
        Self::TreeKeeper,
        Self::Herder,
        Self::Woodcutter,
        Self::Hunter,
        Self::Fisher,
        Self::Priest,
        Self::Builder,
        Self::Digger,
        Self::CiderMaker,
        Self::Miner,
        Self::Baker,
        Self::Brewer,
        Self::Bartender,
        Self::Crafter,
        Self::Smith,
        Self::Teacher,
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
            Self::Fisher => Some(BuildingKind::Dock),
            Self::Priest => Some(BuildingKind::Church),
            Self::Digger => Some(BuildingKind::Quarry),
            Self::CiderMaker => Some(BuildingKind::CiderPress),
            Self::Miner => Some(BuildingKind::IronMine),
            Self::Baker => Some(BuildingKind::Bakery),
            Self::Brewer => Some(BuildingKind::Brewery),
            Self::Bartender => Some(BuildingKind::Alehouse),
            Self::Crafter => Some(BuildingKind::Workshop),
            Self::Smith => Some(BuildingKind::Blacksmith),
            Self::Teacher => Some(BuildingKind::Schoolhouse),
            Self::Builder => None,
        }
    }

    /// Whether only townsfolk who can read may do it.
    #[must_use]
    pub const fn is_for_townsfolk(self) -> bool {
        matches!(
            self,
            Self::Brewer | Self::Crafter | Self::Smith | Self::Teacher
        )
    }

    /// Whether it is not for everybody ([`Job::suits`]).
    #[must_use]
    pub const fn is_choosy(self) -> bool {
        matches!(self, Self::Priest) || self.is_for_townsfolk()
    }

    /// Whether people of a kind may be given it, of any use or not yet.
    #[must_use]
    pub fn is_open_to(self, k: &Kind) -> bool {
        !self.is_for_townsfolk() || k.class == Class::Townsfolk && k.is_educated()
    }

    /// Whether people of a kind are of any use at it. A priest who cannot read yet and a teacher
    /// without a high education may be given the job all the same, and learn.
    #[must_use]
    pub fn suits(self, k: &Kind) -> bool {
        match self {
            Self::Priest => k.is_educated(),
            Self::Teacher => self.is_open_to(k) && k.education >= Education::High,
            _ => self.is_open_to(k),
        }
    }

    /// Whether they put up a workplace of their own when there is none for them, if the village
    /// does that ([`Village::builds_farms`]): those who work on a farm.
    #[must_use]
    pub const fn builds_own(self) -> bool {
        matches!(self, Self::Farmer | Self::TreeKeeper | Self::Herder)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Good {
    Grain,
    Wood,
    Meat,
    Fruit,
    Cider,
    Beer,
    /// Rough or as bricks: it is all one.
    Stone,
    Iron,
    Tools,
    Crafts,
    Bread,
}

impl Good {
    pub const ALL: [Self; 11] = [
        Self::Grain,
        Self::Wood,
        Self::Meat,
        Self::Fruit,
        Self::Cider,
        Self::Beer,
        Self::Stone,
        Self::Iron,
        Self::Tools,
        Self::Crafts,
        Self::Bread,
    ];
    /// Those people eat.
    pub const FOOD: [Self; 4] = [Self::Grain, Self::Fruit, Self::Meat, Self::Bread];

    pub(super) fn is_food(self) -> bool {
        Self::FOOD.contains(&self)
    }

    /// Those people drink. Nothing makes wine or mead yet.
    pub const DRINKS: [Self; 2] = [Self::Beer, Self::Cider];

    /// How many in a thousand go bad each day. Grain keeps for long, and what is fresh does not.
    /// Drinks keep, so pressing or brewing saves what there is too much of.
    #[must_use]
    pub const fn spoils(self) -> u32 {
        match self {
            Self::Grain => 5,
            Self::Fruit | Self::Meat => 20,
            // Stale in no time, so there is no use in baking for the winter.
            Self::Bread => 40,
            _ => 0,
        }
    }

    /// Whether people without work can gather it for themselves.
    #[must_use]
    pub const fn is_gathered(self) -> bool {
        matches!(self, Self::Grain | Self::Wood)
    }
}

/// What people ask of the village. Each can be met by one or more goods or buildings, and how
/// many different ones it takes depends on their class ([`Class::asks`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Need {
    /// Food, of one kind or more.
    Food,
    /// Wood for the fire at home.
    Warmth,
    /// A bed in a house.
    Shelter,
    /// One more kind of food than they need.
    Variety,
    /// A church or an alehouse to go to.
    Community,
    /// Beer or cider, and in time wine or mead.
    Drinks,
    /// A trading post.
    Connection,
    /// Things from a workshop.
    Crafts,
}

impl Need {
    pub const ALL: [Self; 8] = [
        Self::Food,
        Self::Warmth,
        Self::Shelter,
        Self::Variety,
        Self::Community,
        Self::Drinks,
        Self::Connection,
        Self::Crafts,
    ];

    /// Whether it is something people cannot live without. The others are wants: they make
    /// life better, and nobody leaves for lack of them.
    #[must_use]
    pub const fn is_basic(self) -> bool {
        matches!(self, Self::Food | Self::Warmth | Self::Shelter)
    }
}

/// What people are, which decides what they need and what they may do.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Class {
    #[default]
    Peasant,
    /// Peasants who could read and were happy, and got a place in a townhouse.
    Townsfolk,
}

impl Class {
    pub const ALL: [Self; 2] = [Self::Peasant, Self::Townsfolk];

    /// How many different things it takes to meet a need in full: with fewer it is met in
    /// part. None if this class does not ask for it.
    #[must_use]
    pub const fn asks(self, n: Need) -> u32 {
        match (self, n) {
            (Self::Peasant, Need::Crafts) => 0,
            (Self::Townsfolk, Need::Food | Need::Community | Need::Drinks) => 2,
            _ => 1,
        }
    }

    /// Whether it makes them a little happier, though they do not ask for it and miss nothing
    /// without it ([`PLEASURE`]).
    #[must_use]
    pub const fn enjoys(self, n: Need) -> bool {
        matches!((self, n), (Self::Peasant, Need::Crafts))
    }

    /// How many of them share a home, and so a fire.
    #[must_use]
    pub const fn share_a_home(self) -> u32 {
        match self {
            Self::Peasant => super::BEDS,
            Self::Townsfolk => super::TOWNHOUSE_BEDS,
        }
    }
}

/// What people have learnt.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Education {
    #[default]
    None,
    /// Can read and write.
    Basic,
    /// Knows a lot about the world as well. Only teachers have it so far.
    High,
}

/// Where people learn. In each somebody can be learning at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lessons {
    /// A priest who cannot read, alone.
    Priest,
    Church,
    /// A teacher without a high education, alone.
    Teacher,
    School,
}

impl Lessons {
    pub const COUNT: usize = 4;
}

impl Education {
    /// How many levels it is above none.
    #[must_use]
    pub const fn level(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Basic => 1,
            Self::High => 2,
        }
    }

    /// The one above it, or the highest.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::None => Self::Basic,
            Self::Basic | Self::High => Self::High,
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
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(default)]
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

/// A group of people of one kind. What cannot be counted off in whole people, how well each
/// need is met and how long life has been too hard, is held as the average over the group; it
/// stays right as people come and go because groups mix by their size ([`Group::mix`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub kind: Kind,
    pub amount: u32,
    #[serde(with = "By::<Need>")]
    met: [Permille; Need::ALL.len()],
    /// Days in a row that life here has been too hard.
    pub misery: u32,
    /// The money they have, all together ([`COIN`](super::market::COIN)).
    pub purse: u32,
}

impl Group {
    /// `amount` people with every need met this far, who have just come. They have had nothing
    /// that they would not ask for.
    #[must_use]
    pub const fn new(kind: Kind, amount: u32, met: Permille) -> Self {
        let mut all = [met; Need::ALL.len()];
        if kind.class.enjoys(Need::Crafts) {
            all[Need::Crafts as usize] = Permille::ZERO;
        }
        Self {
            kind,
            amount,
            met: all,
            misery: 0,
            purse: amount * POCKET,
        }
    }

    /// How well a need is met. Means nothing if they do not ask for it ([`Group::asks`]).
    #[must_use]
    pub const fn need(&self, n: Need) -> Permille {
        self.met[n as usize]
    }

    #[must_use]
    pub const fn asks(&self, n: Need) -> bool {
        self.kind.class.asks(n) > 0
    }

    pub fn set_need(&mut self, n: Need, to: Permille) {
        self.met[n as usize] = to;
    }

    /// From 0 to 1: [`FROM_NEEDS`] when they have all they cannot live without, and the rest
    /// when they have all they want as well. What their class does not ask for does not count, but
    /// for a little more if they enjoy it ([`PLEASURE`]).
    #[must_use]
    pub fn happiness(&self) -> Permille {
        let average = |basic: bool| {
            let of = Need::ALL.iter();
            let of = of.filter(|n| n.is_basic() == basic && self.asks(**n));
            let (sum, n) = of.fold((0, 0), |(sum, n), need| {
                (sum + u32::from(self.need(*need).get()), n + 1000)
            });
            (sum, n)
        };
        let part = |(sum, n): (u32, u32), counts: Permille| sum * u32::from(counts.get()) / n;
        let wants = Permille::ONE.saturating_sub(FROM_NEEDS);
        let all = part(average(true), FROM_NEEDS) + part(average(false), wants);
        let enjoyed = Need::ALL.iter().filter(|n| self.kind.class.enjoys(**n));
        let more: u32 = enjoyed
            .map(|n| PLEASURE.of(u32::from(self.need(*n).get())))
            .sum();
        Permille::new(u16::try_from(all + more).unwrap_or(1000).min(1000))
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
        self.purse = self.purse.saturating_add(other.purse);
    }
}

/// What the village holds, shared by everybody.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stock(#[serde(with = "By::<Good>")] [u32; Good::ALL.len()]);

impl Stock {
    /// Nothing else: that has to be grown or made first.
    #[must_use]
    pub const fn new(grain: u32, wood: u32, meat: u32) -> Self {
        let mut all = [0; Good::ALL.len()];
        all[Good::Grain as usize] = grain;
        all[Good::Wood as usize] = wood;
        all[Good::Meat as usize] = meat;
        Self(all)
    }

    /// The same, but with this much of one good.
    #[must_use]
    pub const fn with(mut self, g: Good, n: u32) -> Self {
        self.0[g as usize] = n;
        self
    }

    #[must_use]
    pub const fn get(&self, g: Good) -> u32 {
        self.0[g as usize]
    }

    pub fn add(&mut self, g: Good, n: u32) {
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Village {
    pub stock: Stock,
    /// What its parcel has by nature.
    pub resources: Resources,
    /// Thousandths of meat still running about in its woods.
    pub hunt: u32,
    /// Days since somebody last moved in or the village last put newcomers off.
    pub since_arrival: u32,
    /// Of each good, whether there was enough yesterday for all who would have had it.
    #[serde(with = "By::<Good>")]
    pub enough: [bool; Good::ALL.len()],
    /// How far the player has come, here or in another village.
    pub stage: Stage,
    /// Whether farms are started by themselves when more farmers or herders are asked for.
    pub builds_farms: bool,
    /// Days of lessons so far for whoever is next to learn, by [`Lessons`].
    #[serde(with = "row")]
    pub learning: [u32; Lessons::COUNT],
    /// Thousandths of a day's work left over from yesterday, of farmers building their farm, of
    /// builders and of herders building theirs: work goes into a building by whole days, whatever
    /// people's speed. Then of meat still on the hoof, of tree keepers planting theirs, and of meat
    /// in the pens behind houses.
    #[serde(with = "row")]
    pub spare_work: [u32; 6],
    /// The same of each good, or as much as does not make a whole [`BuildingKind::lot`].
    #[serde(with = "By::<Good>")]
    pub spare_goods: [u32; Good::ALL.len()],
    /// The player's money. All villages share it ([`County`](super::county::County)).
    pub treasury: u32,
    /// The last tick on which the player had something put up here.
    pub placed: Option<u64>,
    /// Yesterday's.
    pub books: Books,
    /// What each job pays a day.
    #[serde(with = "By::<Job>")]
    pub salaries: [u32; Job::ALL.len()],
    /// How many the treasury pays to do each job.
    #[serde(with = "By::<Job>")]
    pub posts: [u32; Job::ALL.len()],
    /// The share of its unspent money that each class pays in a day.
    #[serde(serialize_with = "By::<Class>::serialize", deserialize_with = "taxes")]
    pub taxes: [Permille; Class::ALL.len()],
    /// Which salaries follow from what the job makes, as the player has not set them.
    #[serde(serialize_with = "By::<Job>::serialize", deserialize_with = "auto_pay")]
    pub auto_pay: [bool; Job::ALL.len()],
    /// Which of those rise as far as it takes to fill the posts.
    #[serde(with = "By::<Job>")]
    pub subsidised: [bool; Job::ALL.len()],
    /// Thousandths of each good that have gone bad and do not make a whole one yet.
    #[serde(with = "By::<Good>")]
    pub spoilt: [u32; Good::ALL.len()],
    /// What each good costs here.
    #[serde(serialize_with = "By::<Good>::serialize", deserialize_with = "prices")]
    pub prices: [u32; Good::ALL.len()],
    /// What workshops and farms have used up today.
    #[serde(with = "By::<Good>")]
    pub used: [u32; Good::ALL.len()],
    /// The water its boats are sent to fish ([`super::fishing`]).
    pub fishes: Option<super::fishing::WaterId>,
    /// The share of its people who are away at a great work ([`super::works`]).
    pub away: Permille,
    /// Whether its church is a cathedral.
    pub cathedral: bool,
    /// Whoever left today, until the county sees where they go.
    #[serde(default)]
    pub(super) left: Option<Group>,
}

// What a class, a job or a good that is not in a save starts with (`Town::with`).

fn taxes<'de, D: Deserializer<'de>>(from: D) -> Result<[Permille; Class::ALL.len()], D::Error> {
    By::<Class>::or(from, FIRST_TAX)
}

fn auto_pay<'de, D: Deserializer<'de>>(from: D) -> Result<[bool; Job::ALL.len()], D::Error> {
    By::<Job>::or(from, true)
}

fn prices<'de, D: Deserializer<'de>>(from: D) -> Result<[u32; Good::ALL.len()], D::Error> {
    By::<Good>::or(from, FIRST_PRICE)
}

impl StateHash for Plot {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u32(self.id.0);
        h.write_u8(self.ground as u8);
        h.write_u32(self.at.0.cast_unsigned());
        h.write_u32(self.at.1.cast_unsigned());
        self.trees.hash_into(h);
        h.write_u32(self.within.map_or(u32::MAX, |f| f.0));
        h.write_u32(self.spare_m2);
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
        h.write_u32(self.purse);
    }
}

impl StateHash for Village {
    fn hash_into(&self, h: &mut Fnv) {
        for n in self.stock.0 {
            h.write_u32(n);
        }
        for r in self.resources.has {
            r.hash_into(h);
        }
        h.write_u8(self.resources.soil as u8);
        h.write_u32(self.hunt);
        h.write_u32(self.since_arrival);
        for s in self.enough {
            s.hash_into(h);
        }
        h.write_u8(self.stage as u8);
        self.builds_farms.hash_into(h);
        h.write_u64(self.placed.map_or(0, |day| day + 1));
        for days in self
            .learning
            .into_iter()
            .chain(self.spare_work)
            .chain(self.spare_goods)
            .chain(self.salaries)
            .chain(self.posts)
            .chain([self.treasury])
            .chain(self.prices)
            .chain(self.used)
            .chain(self.spoilt)
            .chain([self.books.sales, self.books.tax])
            .chain([self.books.paid, self.books.owed])
            .chain([self.books.sold, self.books.bought])
        {
            h.write_u32(days);
        }
        for auto in self.auto_pay.into_iter().chain(self.subsidised) {
            auto.hash_into(h);
        }
        for t in self.taxes {
            t.hash_into(h);
        }
        h.write_u32(self.fishes.map_or(u32::MAX, |w| w.0));
        self.away.hash_into(h);
        self.cathedral.hash_into(h);
    }
}
