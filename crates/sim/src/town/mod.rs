//! The village demo (ADR 0032, step 5): give people jobs and put up buildings so that they get
//! what they need. One village and one class of people: the peasant tier of Iulia's town
//! building proposal.
//!
//! One tick is one day. The sim does not know how long a day lasts on screen or whether it is
//! paused; the presentation decides when to call [`Town::step`].
//!
//! Plots come from outside as opaque ids ([`PlotId`]) and say only what kind of ground they
//! are, where they are and how wooded it is there. What a building on them looks like is up to
//! the presentation.
//!
//! Kept simple on purpose, to find out what is fun first: the village shares one stock,
//! nothing is carried about, woods and game never run out, and there are no seasons. All the numbers are first guesses.

pub mod components;
pub mod systems;

pub use components::*;

use crate::ecs::{Entity, Permille};

/// How many people a house has beds for.
pub const BEDS: u32 = 4;
/// How many people a building that makes a good provides for, fully staffed on the best ground.
pub const FEEDS: u32 = 10;
/// How many people a church serves with all its priests.
pub const SEATS: u32 = 50;
/// How many of those a church serves can have a basic education.
pub const SCHOOLED: Permille = Permille::new(100);
/// How content somebody has to be to learn at church.
pub const LEARNS_AT: Permille = Permille::new(750);
/// Days it takes to learn to read and write, at church or alone.
pub const LEARNING_DAYS: u32 = 20;
/// Buildings this near a huntsman's cabin, in metres, drive off game.
pub const GAME_RANGE_M: u32 = 150;
/// How much of the game each of them drives off.
pub const GAME_LOST: Permille = Permille::new(100);
/// Days of misery in a row before somebody leaves.
pub const LEAVES_AFTER: u32 = 10;
/// Days between newcomers while the village is welcoming.
pub const NEWCOMER_EVERY: u32 = 4;
/// The average contentment at which newcomers come.
pub const WELCOMING: Permille = Permille::new(600);
/// Who is there on the first day.
pub const FIRST_PEOPLE: u32 = 8;
/// What there is on the first day: twenty days' worth, and wood to build with.
pub const FIRST_STOCK: Stock = Stock::new(320, 240, 160);

crate::define_world! {
    /// The village demo's state.
    pub struct Town {
        village: Village,
        plots: Plot,
        buildings: Building,
        peasants: Peasant,
        homes: Home,
        jobs: Job,
    }
}

/// What the player asks for. The only way anything outside the sim changes the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Start a building on a free plot. Builders do the rest.
    Build { plot: PlotId, kind: BuildingKind },
    /// Take down whatever is on a plot, finished or not.
    Demolish { plot: PlotId },
    /// Have `count` people do a job, taking more from the idle or making some idle.
    /// Farmers beyond the places there are get farms started for them, if the village does that.
    SetWorkers { job: Job, count: u32 },
    /// Whether the village starts farms by itself when more farmers are asked for.
    SetBuildsFarms { on: bool },
}

/// Why a command was refused. A refused command changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    UnknownPlot(PlotId),
    /// Something already stands there.
    PlotTaken(PlotId),
    /// The building needs this kind of ground.
    WrongGround(Ground),
    NothingThere(PlotId),
    /// There are only this many places to do the job.
    NoPlaces {
        job: Job,
        places: u32,
    },
    /// Nobody is idle.
    NobodyFree,
    /// It takes this much wood, and there is less.
    NotEnoughWood {
        needs: u32,
    },
    /// More farms are needed and there is no free field for them.
    NoFieldLeft,
}

/// What happened during a day, for the presentation to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Refused {
        index: usize,
        why: CommandError,
    },
    Finished {
        building: Entity,
        kind: BuildingKind,
    },
    /// There was no longer enough of a good for everybody.
    RanOut {
        good: Good,
    },
    /// Somebody got a basic education, at church or by themselves.
    Learnt,
    Arrived,
    Left,
}

impl Town {
    /// A village on its first day: `plots` to build on, the best placed first, of which the first
    /// `FIRST_PEOPLE / BEDS` with village ground already have a house.
    #[must_use]
    pub fn found(seed: u64, plots: impl IntoIterator<Item = Plot>) -> Self {
        let mut w = Self::new(seed);
        let v = w.spawn();
        w.village.insert(
            v,
            Village {
                stock: FIRST_STOCK,
                builds_farms: true,
                ..Village::default()
            },
        );
        for p in plots {
            let e = w.spawn();
            w.plots.insert(e, p);
        }
        let sites: Vec<Entity> = w
            .plots
            .iter()
            .filter(|(_, p)| p.ground == Ground::Village)
            .take(FIRST_PEOPLE.div_ceil(BEDS) as usize)
            .map(|(e, _)| e)
            .collect();
        for plot in sites {
            let kind = BuildingKind::House;
            let work = kind.labour();
            let b = w.spawn();
            w.buildings.insert(b, Building { kind, plot, work });
        }
        for _ in 0..FIRST_PEOPLE {
            w.add_peasant();
        }
        systems::house(&mut w, &mut Vec::new());
        w
    }

    /// Apply `commands` in order, then live through one day. Returns what happened.
    pub fn step(&mut self, commands: &[Command]) -> Vec<Event> {
        let mut events = Vec::new();
        for (index, c) in commands.iter().enumerate() {
            if let Err(why) = self.apply(c) {
                events.push(Event::Refused { index, why });
            }
        }
        systems::schedule().run(self, &mut events);
        self.tick += 1;
        events
    }

    /// Check a command and, if it is allowed, apply it. No time passes, so orders can be given
    /// while the game is paused.
    ///
    /// # Errors
    /// Returns why the command was refused; the state is then unchanged.
    pub fn apply(&mut self, c: &Command) -> Result<(), CommandError> {
        match *c {
            Command::Build { plot, kind } => {
                let at = self.can_build(plot, kind)?;
                self.start(at, kind);
            }
            Command::Demolish { plot } => {
                let (b, old) = self
                    .building_on(plot)
                    .ok_or(CommandError::NothingThere(plot))?;
                self.despawn(b);
                let out: Vec<Entity> = self
                    .homes
                    .iter()
                    .filter(|(_, h)| h.0 == b)
                    .map(|(p, _)| p)
                    .collect();
                for p in out {
                    self.homes.remove(p);
                }
                // Those there is no longer a place for are idle again.
                if let Some((job, _)) = old.kind.places() {
                    let left = self.most(job).unwrap_or(u32::MAX);
                    self.lay_off(job, self.workers(job).saturating_sub(left));
                }
            }
            Command::SetWorkers { job, count } => self.set_workers(job, count)?,
            Command::SetBuildsFarms { on } => {
                if let Some((_, v)) = self.village.iter_mut().next() {
                    v.builds_farms = on;
                }
            }
        }
        Ok(())
    }

    fn set_workers(&mut self, job: Job, count: u32) -> Result<(), CommandError> {
        let now = self.workers(job);
        if count <= now {
            self.lay_off(job, now - count);
            return Ok(());
        }
        let wanted = (count - now) as usize;
        let mut idle: Vec<(bool, Entity)> = self
            .peasants
            .iter()
            .filter(|(e, _)| !self.jobs.contains(*e))
            .map(|(e, p)| (p.is_educated() != (job == Job::Priest), e))
            .collect();
        // Those who can read are kept for where it is needed.
        idle.sort_unstable();
        if self.most(job).is_none_or(|n| count <= n) {
            if idle.len() < wanted {
                return Err(CommandError::NobodyFree);
            }
        } else {
            let most = self.most(job).unwrap_or(0);
            if job != Job::Farmer || !self.builds_farms() {
                return Err(CommandError::NoPlaces { job, places: most });
            }
            if idle.len() < wanted {
                return Err(CommandError::NobodyFree);
            }
            self.start_farms(count - most)?;
        }
        for (_, p) in idle.into_iter().take(wanted) {
            self.jobs.insert(p, job);
        }
        Ok(())
    }

    /// Starts as many farms as it takes for `farmers` more, on the best placed free fields. All
    /// of them or none.
    fn start_farms(&mut self, farmers: u32) -> Result<(), CommandError> {
        let kind = BuildingKind::Farm;
        let farms = farmers.div_ceil(kind.places().map_or(1, |(_, n)| n));
        let free: Vec<Entity> = self
            .plots
            .iter()
            .filter(|(e, p)| p.ground == kind.ground() && !self.is_taken(*e))
            .map(|(e, _)| e)
            .take(farms as usize)
            .collect();
        if count(free.iter()) < farms {
            return Err(CommandError::NoFieldLeft);
        }
        let needs = kind.wood().saturating_mul(farms);
        if self.stock().get(Good::Wood) < needs {
            return Err(CommandError::NotEnoughWood { needs });
        }
        for at in free {
            self.start(at, kind);
        }
        Ok(())
    }

    /// Pays for a building and pegs it out.
    fn start(&mut self, plot: Entity, kind: BuildingKind) {
        self.take_stock(Good::Wood, kind.wood());
        let b = self.spawn();
        let work = 0;
        self.buildings.insert(b, Building { kind, plot, work });
    }

    /// Whether `kind` could be started on `plot` now, and the plot's entity if so.
    ///
    /// # Errors
    /// Returns why it could not.
    pub fn can_build(&self, plot: PlotId, kind: BuildingKind) -> Result<Entity, CommandError> {
        let (at, p) = self.plot(plot).ok_or(CommandError::UnknownPlot(plot))?;
        if self.is_taken(at) {
            return Err(CommandError::PlotTaken(plot));
        }
        if p.ground != kind.ground() {
            return Err(CommandError::WrongGround(kind.ground()));
        }
        let needs = kind.wood();
        if self.stock().get(Good::Wood) < needs {
            return Err(CommandError::NotEnoughWood { needs });
        }
        Ok(at)
    }

    fn is_taken(&self, plot: Entity) -> bool {
        self.buildings.iter().any(|(_, b)| b.plot == plot)
    }

    fn plot(&self, id: PlotId) -> Option<(Entity, Plot)> {
        let mut all = self.plots.iter();
        all.find(|(_, p)| p.id == id).map(|(e, p)| (e, *p))
    }

    /// What stands or is going up on a plot.
    #[must_use]
    pub fn building_on(&self, id: PlotId) -> Option<(Entity, Building)> {
        let (at, _) = self.plot(id)?;
        let mut all = self.buildings.iter();
        all.find(|(_, b)| b.plot == at).map(|(e, b)| (e, *b))
    }

    /// Finished buildings of a kind, oldest first.
    pub fn finished(&self, kind: BuildingKind) -> impl Iterator<Item = (Entity, &Building)> {
        self.buildings
            .iter()
            .filter(move |(_, b)| b.kind == kind && b.is_finished())
    }

    #[must_use]
    pub fn population(&self) -> u32 {
        count(self.peasants.iter())
    }

    /// Beds in finished houses, taken or not.
    #[must_use]
    pub fn beds(&self) -> u32 {
        count(self.finished(BuildingKind::House)).saturating_mul(BEDS)
    }

    #[must_use]
    pub fn workers(&self, job: Job) -> u32 {
        count(self.jobs.iter().filter(|(_, j)| **j == job))
    }

    /// People without a job.
    #[must_use]
    pub fn idle(&self) -> u32 {
        self.population() - count(self.jobs.iter())
    }

    /// People with a basic education.
    #[must_use]
    pub fn educated(&self) -> u32 {
        count(self.peasants.iter().filter(|(_, p)| p.is_educated()))
    }

    /// Whether the village starts farms by itself when more farmers are asked for.
    #[must_use]
    pub fn builds_farms(&self) -> bool {
        self.village
            .iter()
            .next()
            .is_some_and(|(_, v)| v.builds_farms)
    }

    /// How many can do a job now, in finished buildings, or `None` if there is no limit.
    #[must_use]
    pub fn places(&self, job: Job) -> Option<u32> {
        let kind = job.workplace()?;
        Some(count(self.finished(kind)).saturating_mul(kind.places().map_or(0, |(_, n)| n)))
    }

    /// How many can be given a job. Where farms are started by themselves farmers build
    /// theirs first, so there it counts those going up.
    #[must_use]
    pub fn most(&self, job: Job) -> Option<u32> {
        if job != Job::Farmer || !self.builds_farms() {
            return self.places(job);
        }
        let farms = self
            .buildings
            .iter()
            .filter(|(_, b)| b.kind == BuildingKind::Farm);
        Some(count(farms).saturating_mul(BuildingKind::Farm.places().map_or(0, |(_, n)| n)))
    }

    /// How good a place `plot` is for a building of a kind: trees round a woodcutter's hut, and
    /// few buildings, finished or not, round a huntsman's cabin. Other buildings do not care.
    #[must_use]
    pub fn suits(&self, plot: PlotId, kind: BuildingKind) -> Permille {
        self.plot(plot)
            .map_or(Permille::ZERO, |(e, p)| self.suits_at(e, &p, kind))
    }

    fn suits_at(&self, at: Entity, p: &Plot, kind: BuildingKind) -> Permille {
        match kind {
            BuildingKind::WoodcuttersHut => p.trees,
            BuildingKind::HuntsmansCabin => {
                let near = self.buildings.iter().filter(|(_, b)| {
                    let other = self.plots.get(b.plot);
                    b.plot != at && other.is_some_and(|o| p.is_near(o, GAME_RANGE_M))
                });
                near.fold(Permille::ONE, |left, _| left.saturating_sub(GAME_LOST))
            }
            _ => Permille::ONE,
        }
    }

    /// What everybody doing a job makes in a day. They go to the best places first.
    #[must_use]
    pub fn makes(&self, job: Job) -> u32 {
        let Some(kind) = job.workplace() else {
            return 0;
        };
        let (Some(good), Some((_, places))) = (kind.makes(), kind.places()) else {
            return 0;
        };
        let mut at: Vec<Permille> = self
            .finished(kind)
            .filter_map(|(_, b)| Some(self.suits_at(b.plot, self.plots.get(b.plot)?, kind)))
            .collect();
        at.sort_unstable_by(|a, b| b.cmp(a));
        let mut hands = self.workers(job);
        let mut share = 0u32;
        for suits in at {
            let here = hands.min(places);
            hands -= here;
            share = share.saturating_add(here * u32::from(suits.get()));
        }
        // Divided once, at the end, so that no more than a part of one unit is lost.
        share.saturating_mul(FEEDS * good.ration()) / (places * 1000)
    }

    /// How many people the churches serve: each priest who can read has a share of the seats.
    #[must_use]
    pub fn seats(&self) -> u32 {
        let able = self.jobs.iter().filter(|(e, j)| {
            **j == Job::Priest && self.peasants.get(*e).is_some_and(Peasant::is_educated)
        });
        let each = SEATS / BuildingKind::Church.places().map_or(1, |(_, n)| n);
        let priests = count(able).min(self.places(Job::Priest).unwrap_or(0));
        priests.saturating_mul(each)
    }

    /// How well a need is met, averaged over everybody. Zero in an empty village.
    #[must_use]
    pub fn need(&self, n: Need) -> Permille {
        self.average(|p| p.need(n))
    }

    /// The average contentment.
    #[must_use]
    pub fn contentment(&self) -> Permille {
        self.average(Peasant::contentment)
    }

    fn average(&self, of: impl Fn(&Peasant) -> Permille) -> Permille {
        let sum: u32 = self
            .peasants
            .iter()
            .map(|(_, p)| u32::from(of(p).get()))
            .sum();
        Permille::ratio(sum, self.population().saturating_mul(1000))
    }

    /// What the village holds.
    #[must_use]
    pub fn stock(&self) -> Stock {
        self.village
            .iter()
            .next()
            .map(|(_, v)| v.stock)
            .unwrap_or_default()
    }

    /// What a good gains and loses in a day at full rations.
    #[must_use]
    pub fn flow(&self, g: Good) -> (u32, u32) {
        let at_it = |j: &Job| j.workplace().and_then(BuildingKind::makes) == Some(g);
        let made = Job::ALL.into_iter().filter(at_it).map(|j| self.makes(j));
        (made.sum(), self.population().saturating_mul(g.ration()))
    }

    fn add_stock(&mut self, g: Good, n: u32) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.stock.add(g, n);
        }
    }

    fn take_stock(&mut self, g: Good, n: u32) -> bool {
        let mut all = self.village.iter_mut();
        all.next().is_some_and(|(_, v)| v.stock.take(g, n))
    }

    /// Notes whether somebody went without a good today. True if that is news.
    fn set_short(&mut self, g: Good, short: bool) -> bool {
        self.village.iter_mut().next().is_some_and(|(_, v)| {
            let was = std::mem::replace(&mut v.short[g as usize], short);
            short && !was
        })
    }

    fn since_arrival(&self) -> u32 {
        self.village
            .iter()
            .next()
            .map_or(0, |(_, v)| v.since_arrival)
    }

    fn set_since_arrival(&mut self, days: u32) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.since_arrival = days;
        }
    }

    fn add_peasant(&mut self) -> Entity {
        let p = self.spawn();
        self.peasants.insert(p, Peasant::new(Permille::new(700)));
        p
    }

    /// Makes `n` of those doing `job` idle, the last to come first, but priests who cannot read
    /// yet before those who can.
    fn lay_off(&mut self, job: Job, n: u32) {
        let able = |e| job == Job::Priest && self.peasants.get(e).is_some_and(Peasant::is_educated);
        let mut doing: Vec<(bool, std::cmp::Reverse<Entity>)> = self
            .jobs
            .iter()
            .filter(|(_, j)| **j == job)
            .map(|(p, _)| (able(p), std::cmp::Reverse(p)))
            .collect();
        doing.sort_unstable();
        for (_, std::cmp::Reverse(p)) in doing.into_iter().take(n as usize) {
            self.jobs.remove(p);
        }
    }
}

fn count<T>(all: impl Iterator<Item = T>) -> u32 {
    u32::try_from(all.count()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
