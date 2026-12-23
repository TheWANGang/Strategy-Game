//! The village demo (ADR 0032, step 5): give people jobs and put up buildings so that they get
//! what they need. One village, one class of people (peasants), five needs.
//!
//! One tick is one day. The sim does not know how long a day lasts on screen or whether it is
//! paused; the presentation decides when to call [`Town::step`].
//!
//! Plots come from outside as opaque ids ([`PlotId`]) and say only what kind of ground they
//! are. Where they are, and what a building on them looks like, is up to the presentation.
//!
//! Kept simple on purpose, to find out what is fun first: the village shares one stock,
//! nothing is carried about, buildings cost only labour, woods and game never run out, and
//! there are no seasons. All the numbers are first guesses.

pub mod components;
pub mod systems;

pub use components::*;

use crate::ecs::{Entity, Permille};

/// How many people a house has beds for.
pub const BEDS: u32 = 4;
/// How many people a church has room for.
pub const SEATS: u32 = 30;
/// Days of misery in a row before somebody leaves.
pub const LEAVES_AFTER: u32 = 10;
/// Days between newcomers while the village is welcoming.
pub const NEWCOMER_EVERY: u32 = 4;
/// The average contentment at which newcomers come.
pub const WELCOMING: Permille = Permille::new(600);
/// Who is there on the first day.
pub const FIRST_PEOPLE: u32 = 8;
/// What there is on the first day: twenty days' worth.
pub const FIRST_STOCK: Stock = Stock::new(320, 160, 160);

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
    SetWorkers { job: Job, count: u32 },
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
    Arrived,
    Left,
}

impl Town {
    /// A village on its first day: `plots` to build on, of which the first
    /// `FIRST_PEOPLE / BEDS` with village ground already have a house.
    #[must_use]
    pub fn found(seed: u64, plots: impl IntoIterator<Item = (PlotId, Ground)>) -> Self {
        let mut w = Self::new(seed);
        let v = w.spawn();
        w.village.insert(
            v,
            Village {
                stock: FIRST_STOCK,
                ..Village::default()
            },
        );
        for (id, ground) in plots {
            let e = w.spawn();
            w.plots.insert(e, Plot { id, ground });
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
                let b = self.spawn();
                let new = Building {
                    kind,
                    plot: at,
                    work: 0,
                };
                self.buildings.insert(b, new);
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
                    let left = self.places(job).unwrap_or(u32::MAX);
                    self.lay_off(job, self.workers(job).saturating_sub(left));
                }
            }
            Command::SetWorkers { job, count } => {
                let now = self.workers(job);
                if count <= now {
                    self.lay_off(job, now - count);
                    return Ok(());
                }
                if let Some(places) = self.places(job).filter(|p| count > *p) {
                    return Err(CommandError::NoPlaces { job, places });
                }
                let wanted = (count - now) as usize;
                let hired: Vec<Entity> = self
                    .peasants
                    .entities()
                    .filter(|p| !self.jobs.contains(*p))
                    .take(wanted)
                    .collect();
                if hired.len() < wanted {
                    return Err(CommandError::NobodyFree);
                }
                for p in hired {
                    self.jobs.insert(p, job);
                }
            }
        }
        Ok(())
    }

    /// Whether `kind` could be started on `plot` now, and the plot's entity if so.
    ///
    /// # Errors
    /// Returns why it could not.
    pub fn can_build(&self, plot: PlotId, kind: BuildingKind) -> Result<Entity, CommandError> {
        let (at, p) = self.plot(plot).ok_or(CommandError::UnknownPlot(plot))?;
        if self.buildings.iter().any(|(_, b)| b.plot == at) {
            return Err(CommandError::PlotTaken(plot));
        }
        if p.ground != kind.ground() {
            return Err(CommandError::WrongGround(kind.ground()));
        }
        Ok(at)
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

    /// How many can do a job, or `None` if there is no limit.
    #[must_use]
    pub fn places(&self, job: Job) -> Option<u32> {
        if job == Job::Builder {
            return None;
        }
        let of = |b: &Building| b.kind.places().filter(|(j, _)| *j == job).map(|(_, n)| n);
        let done = self.buildings.iter().filter(|(_, b)| b.is_finished());
        Some(done.filter_map(|(_, b)| of(b)).sum())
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

    /// What a good gains and loses in a day at full work and full rations.
    #[must_use]
    pub fn flow(&self, g: Good) -> (u32, u32) {
        let made = Job::ALL.into_iter().filter_map(|j| {
            let (good, each) = j.makes()?;
            (good == g).then(|| self.workers(j).saturating_mul(each))
        });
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

    /// Makes `n` of those doing `job` idle, the last to come first.
    fn lay_off(&mut self, job: Job, n: u32) {
        let mut doing: Vec<Entity> = self
            .jobs
            .iter()
            .filter(|(_, j)| **j == job)
            .map(|(p, _)| p)
            .collect();
        for p in doing.drain(..).rev().take(n as usize) {
            self.jobs.remove(p);
        }
    }
}

fn count<T>(all: impl Iterator<Item = T>) -> u32 {
    u32::try_from(all.count()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
