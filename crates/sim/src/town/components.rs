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
}

/// What can be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BuildingKind {
    House,
    Farm,
    WoodcuttersHut,
    HuntsmansHouse,
    Church,
}

impl BuildingKind {
    pub const ALL: [Self; 5] = [
        Self::House,
        Self::Farm,
        Self::WoodcuttersHut,
        Self::HuntsmansHouse,
        Self::Church,
    ];

    /// The ground it has to stand on.
    #[must_use]
    pub const fn ground(self) -> Ground {
        match self {
            Self::Farm => Ground::Field,
            _ => Ground::Village,
        }
    }

    /// Days of one builder's work it takes to put up.
    #[must_use]
    pub const fn labour(self) -> u32 {
        match self {
            Self::House => 24,
            Self::Farm => 20,
            Self::WoodcuttersHut | Self::HuntsmansHouse => 16,
            Self::Church => 90,
        }
    }

    /// Who works there and how many it has room for, if anybody does.
    #[must_use]
    pub const fn places(self) -> Option<(Job, u32)> {
        match self {
            Self::Farm => Some((Job::Farmer, 3)),
            Self::WoodcuttersHut => Some((Job::Woodcutter, 2)),
            Self::HuntsmansHouse => Some((Job::Hunter, 2)),
            Self::House | Self::Church => None,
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
    Woodcutter,
    Hunter,
    Builder,
}

impl Job {
    pub const ALL: [Self; 4] = [Self::Farmer, Self::Woodcutter, Self::Hunter, Self::Builder];

    /// What one worker brings in each day, if the job makes a good.
    #[must_use]
    pub const fn makes(self) -> Option<(Good, u32)> {
        match self {
            Self::Farmer => Some((Good::Wheat, 9)),
            Self::Woodcutter => Some((Good::Firewood, 6)),
            Self::Hunter => Some((Good::Meat, 6)),
            Self::Builder => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Good {
    Wheat,
    Firewood,
    Meat,
}

impl Good {
    pub const ALL: [Self; 3] = [Self::Wheat, Self::Firewood, Self::Meat];

    /// What one peasant uses each day.
    #[must_use]
    pub const fn ration(self) -> u32 {
        match self {
            Self::Wheat => 2,
            Self::Firewood | Self::Meat => 1,
        }
    }
}

/// What a peasant wants. Goods are used up; a home and a church are places to have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Need {
    Wheat,
    Firewood,
    Meat,
    Home,
    Church,
}

impl Need {
    pub const ALL: [Self; 5] = [
        Self::Wheat,
        Self::Firewood,
        Self::Meat,
        Self::Home,
        Self::Church,
    ];

    /// How much it counts towards contentment. The weights add up to 10.
    #[must_use]
    pub const fn weight(self) -> u32 {
        match self {
            Self::Wheat => 3,
            Self::Firewood | Self::Meat | Self::Home => 2,
            Self::Church => 1,
        }
    }
}

/// A peasant: how well each need is met (0 not at all, 1 fully), and how many days in a row
/// life here has been too hard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peasant {
    met: [Permille; Need::ALL.len()],
    pub misery: u32,
}

impl Peasant {
    #[must_use]
    pub const fn new(met: Permille) -> Self {
        Self {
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

    /// All the needs together, by weight.
    #[must_use]
    pub fn contentment(&self) -> Permille {
        let sum: u32 = Need::ALL
            .iter()
            .map(|&n| n.weight() * u32::from(self.need(n).get()))
            .sum();
        Permille::ratio(sum, 10_000)
    }
}

/// The house a peasant lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Home(pub Entity);

/// What the village holds, shared by everybody.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stock([u32; Good::ALL.len()]);

impl Stock {
    #[must_use]
    pub const fn new(wheat: u32, firewood: u32, meat: u32) -> Self {
        Self([wheat, firewood, meat])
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
    /// Days since somebody last moved in or the village last put newcomers off.
    pub since_arrival: u32,
    /// Of each good, whether somebody went without yesterday.
    pub short: [bool; Good::ALL.len()],
}

impl StateHash for Plot {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u32(self.id.0);
        h.write_u8(self.ground as u8);
    }
}

impl StateHash for Building {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(self.kind as u8);
        self.plot.hash_into(h);
        h.write_u32(self.work);
    }
}

impl StateHash for Job {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(*self as u8);
    }
}

impl StateHash for Peasant {
    fn hash_into(&self, h: &mut Fnv) {
        for m in self.met {
            m.hash_into(h);
        }
        h.write_u32(self.misery);
    }
}

impl StateHash for Home {
    fn hash_into(&self, h: &mut Fnv) {
        self.0.hash_into(h);
    }
}

impl StateHash for Village {
    fn hash_into(&self, h: &mut Fnv) {
        for n in self.stock.0 {
            h.write_u32(n);
        }
        h.write_u32(self.since_arrival);
        for s in self.short {
            s.hash_into(h);
        }
    }
}
