//! The village demo (ADR 0032, step 5): put up buildings and pay people to work in them, so that
//! they get what they need. Money goes round between the player and the people ([`market`]). Two classes of people: the peasant and townsfolk tiers of Iulia's town building
//! proposal. A [`Town`] is one village; a [`county::County`] is several that send each other goods.
//!
//! People are not modelled one by one but in groups ([`Group`]): everybody of the same class,
//! education and job is one entry with an amount.
//!
//! One tick is one day. The sim does not know how long a day lasts on screen or whether it is
//! paused; the presentation decides when to call [`Town::step`].
//!
//! Plots come from outside as opaque ids ([`PlotId`]) and say only what kind of ground they
//! are, where they are and how wooded it is there. What a building on them looks like is up to
//! the presentation.
//!
//! Kept simple on purpose, to find out what is fun first: the village shares one stock,
//! nothing is carried about inside it, and woods never run out. All the numbers are first guesses.

use serde::{Deserialize, Serialize};

pub mod balance;
pub mod band;
pub mod charter;
pub mod components;
pub mod council;
pub mod county;
pub mod crown;
pub mod decrees;
pub mod fishing;
pub mod friends;
pub mod governor;
pub mod hall;
mod keeper;
pub mod lanes;
pub mod laws;
pub mod loyalty;
pub mod market;
pub mod merchants;
pub mod orders;
pub mod palace;
pub mod refugees;
pub mod region;
pub mod requests;
pub mod roads;
pub mod routes;
mod saved;
pub mod scouts;
pub mod season;
pub mod settled;
pub mod settlers;
pub mod shares;
pub mod systems;
pub mod transport;
pub mod voyage;
pub mod wishes;
pub mod works;
pub mod yard;

pub use balance::town::*;
pub use components::*;
use market::{FIRST_TREASURY, MOST_PAY, Shopping, expects};

use crate::ecs::{Entity, Permille};

crate::define_world! {
    /// The village demo's state.
    #[derive(Serialize, Deserialize)]
    #[serde(default = "Town::empty")]
    pub struct Town {
        village: Village,
        plots: Plot,
        buildings: Building,
        groups: Group,
        halls: hall::Hall,
        yards: yard::Yard,
        settlers: settlers::Settlers,
        words: decrees::Word,
        waters: fishing::Water,
        shares: shares::Share,
    }
}

/// What the player asks for. The only way anything outside the sim changes the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// Start a building on a free plot. Builders do the rest. A townhouse is made out of a
    /// finished house instead, for peasants who can read and are happy ([`Town::rising`]).
    Build { plot: PlotId, kind: BuildingKind },
    /// Take down whatever is on a plot, finished or not.
    Demolish { plot: PlotId },
    /// Have the household on a plot use its spare land for this from now on, or for nothing. Until
    /// the player says so it chooses for itself ([`yard`]).
    SetYard {
        plot: PlotId,
        kind: Option<yard::YardKind>,
    },
    /// Pay for `count` people to do a job. Idle people take it at once if there are any who would
    /// do it for what it [pays](market::expects), and others later ([`market::hire`]).
    /// Farmers, tree keepers and herders beyond the places there are get farms started for them, if the village
    /// does that.
    SetPosts { job: Job, count: u32 },
    /// What everybody who does a job gets a day, in hundredths of a coin, from now on.
    SetSalary { job: Job, pay: u32 },
    /// The share of what a class has not spent in the evening that the treasury takes.
    SetTax { class: Class, rate: Permille },
    /// Leaves what a job pays to itself again, after [`Command::SetSalary`].
    SetAutoSalary { job: Job },
    /// Whether what a job pays rises by itself as far as it takes to have all its posts filled.
    /// That makes it automatic, and [`Command::SetSalary`] ends it.
    SetSubsidy { job: Job, on: bool },
    /// Whether the village starts farms by itself when more people are asked for who work on one.
    SetBuildsFarms { on: bool },
    /// Give the hall to whoever of those who came forward has this name ([`hall::Person::name`]).
    Appoint { name: u32 },
    /// Put the keeper out of the hall, and have others come forward.
    Dismiss,
    /// Leave a page of the ledger to the keeper, or take it back.
    HandOver { duty: hall::Duty, on: bool },
    /// Tell the keeper not to do what they mean to do next on a page.
    Strike { duty: hall::Duty },
    /// What the keeper should work towards on every page they have, or nothing in particular.
    Guide { aim: Option<hall::Aim> },
    /// Let the settlers whom the mayor means to send go now, or have them stay ([`settlers`]).
    SendSettlers { go: bool },
    /// Send the boats of the docks to fish this water, or call them back ([`fishing`]).
    Fish { water: Option<fishing::WaterId> },
    /// How much of a good a kind of workplace gets in a day, or let the village see to it again
    /// ([`shares`]).
    SetShare {
        kind: BuildingKind,
        good: Good,
        a_day: Option<u32>,
    },
}

/// Why a command was refused. A refused command changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    UnknownPlot(PlotId),
    /// Something already stands there.
    PlotTaken(PlotId),
    /// The building needs this kind of ground.
    WrongGround(Ground),
    /// The village's parcel does not have what the building needs.
    NoResource(Resource),
    /// There is no finished dock for boats to go out from.
    NoDock,
    /// No boat from here gets to that water, or not in time to fish.
    OutOfReach(fishing::WaterId),
    NothingThere(PlotId),
    /// The plot is part of a field that is not urbanised.
    NotUrban(PlotId),
    /// The field has no small plots to be made into.
    NoSmallPlots(PlotId),
    /// Something stands on one of the small plots of an urbanised field.
    SmallPlotsTaken(PlotId),
    /// There are only this many places to do the job.
    NoPlaces {
        job: Job,
        places: u32,
    },
    /// It takes this much wood, and there is less.
    NotEnoughWood {
        needs: u32,
    },
    /// As with wood.
    NotEnoughStone {
        needs: u32,
    },
    /// The player has not come so far yet.
    NotYet(Stage),
    /// A townhouse can only be made out of a finished house.
    NoHouse(PlotId),
    /// Nobody can live on that plot: only a finished house has a yard.
    NoHome(PlotId),
    /// The plot has too little land behind the house for a yard.
    NoSpareLand(PlotId),
    /// Only behind a finished townhouse is there a workshop.
    NoTownhouse(PlotId),
    /// There is no happy peasant here who can read, to live in a townhouse.
    NobodyRises,
    /// More farms are needed and there is no free field for them.
    NoFieldLeft,
    /// A village has only one of these.
    OnlyOne(BuildingKind),
    /// There is no finished hall.
    NoHall,
    /// Nobody of that name has come forward.
    NotStanding,
    /// Nobody keeps the hall.
    NoKeeper,
    /// The keeper does not mean to do anything there.
    NothingPlanned,
    /// The mayor does not mean to send any.
    NoSettlers,
    /// Nobody makes anything out of that good there.
    NoUseFor {
        kind: BuildingKind,
        good: Good,
    },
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
    /// Somebody can work in a workshop behind a townhouse from now on.
    WorkshopReady {
        kind: yard::YardKind,
    },
    /// There was no longer enough of a good for everybody.
    RanOut {
        good: Good,
    },
    /// The treasury had too little to pay everybody in full.
    CouldNotPay,
    /// The last of the game was killed: there will never be any again, and the cabins are ruins.
    HuntedOut,
    /// Somebody got a basic education, at church or by themselves.
    Learnt,
    /// Peasants became townsfolk.
    Rose {
        count: u32,
    },
    Arrived,
    Left,
    /// The hall is finished, and some would like to keep it.
    CameForward,
    /// The keeper has done something.
    Kept {
        order: hall::Order,
        why: hall::Why,
    },
    /// The hall has grown a room for a page.
    HallGrew {
        duty: hall::Duty,
    },
    BecameMayor,
    /// The mayor looks after other towns too.
    BecameGovernor,
    /// The hall has grown a wing, for the other towns.
    HallGrewWing,
    /// The capital's hall is more than a town hall now.
    HallRaised {
        grade: palace::Grade,
    },
    /// Whoever led the settlers here has a hall, and looks after everything in it.
    LeaderKeepsHall,
}

impl Town {
    /// Where a save takes what it does not have from.
    fn empty() -> Self {
        Self::new(0)
    }

    /// A village on its first day: `plots` to build on, the best placed first, of which the first
    /// `FIRST_PEOPLE / BEDS` with village ground already have a house.
    #[must_use]
    pub fn found(seed: u64, plots: impl IntoIterator<Item = Plot>) -> Self {
        Self::with(seed, plots, FIRST_PEOPLE, FIRST_STOCK)
    }

    /// As [`Town::found`], with other numbers of people and goods.
    #[must_use]
    pub fn with(
        seed: u64,
        plots: impl IntoIterator<Item = Plot>,
        people: u32,
        stock: Stock,
    ) -> Self {
        let mut w = Self::new(seed);
        let v = w.spawn();
        w.village.insert(
            v,
            Village {
                stock,
                builds_farms: true,
                treasury: FIRST_TREASURY,
                placed: None,
                auto_pay: [true; Job::ALL.len()],
                taxes: [market::FIRST_TAX; Class::ALL.len()],
                prices: [market::FIRST_PRICE; Good::ALL.len()],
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
            .filter(|(_, p)| p.ground == Ground::Village && p.within.is_none())
            .take(FIRST_PEOPLE.div_ceil(BEDS) as usize)
            .map(|(e, _)| e)
            .collect();
        for plot in sites {
            let kind = BuildingKind::House;
            let work = kind.labour();
            let b = w.spawn();
            w.buildings.insert(b, Building { kind, plot, work });
        }
        w.set_posts(Job::Builder, FIRST_BUILDERS);
        w.add_people(people);
        w.set_fair_salaries();
        w
    }

    /// The same village in a parcel with these resources. Without this there are none.
    #[must_use]
    pub fn with_resources(mut self, resources: Resources) -> Self {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.resources = resources;
            v.hunt = if resources.has(Resource::Hunt) {
                HUNT_FULL * 1000
            } else {
                0
            };
        }
        self
    }

    /// Whether the village's parcel has a resource.
    #[must_use]
    pub fn has(&self, r: Resource) -> bool {
        let mut all = self.village.iter();
        all.next().is_some_and(|(_, v)| v.resources.has(r))
    }

    /// How good the soil of the village's parcel is.
    #[must_use]
    pub fn soil(&self) -> Soil {
        let mut all = self.village.iter();
        all.next()
            .map_or(Soil::default(), |(_, v)| v.resources.soil())
    }

    fn hunt_thousandths(&self) -> u32 {
        self.village.iter().next().map_or(0, |(_, v)| v.hunt)
    }

    /// The meat still to be hunted in the parcel, of [`HUNT_FULL`] at most.
    #[must_use]
    pub fn hunt(&self) -> u32 {
        self.hunt_thousandths().div_ceil(1000)
    }

    /// What `now` thousandths of meat in the woods win back in a day. As long as any is left that
    /// is something; once none is, nothing.
    fn hunt_grows(now: u32) -> u32 {
        let (now, full) = (u64::from(now), u64::from(HUNT_FULL) * 1000);
        if now == 0 || now >= full {
            return 0;
        }
        let grown = now * (full - now) * u64::from(HUNT_GROWS.get()) / (full * 1000);
        u32::try_from(grown.clamp(1, full - now)).unwrap_or(u32::MAX)
    }

    /// What is left of `now` thousandths of meat in the woods when `killed` are taken in a day.
    fn hunt_after(now: u32, killed: u32) -> u32 {
        match now.saturating_sub(killed) {
            0 => 0,
            left => (left + Self::hunt_grows(now)).min(HUNT_FULL * 1000),
        }
    }

    /// In how many days the last of the game will be killed if hunting goes on as it does now, if
    /// that is within a few hundred.
    #[must_use]
    pub fn hunt_lasts(&self) -> Option<u32> {
        let killed = self.makes_thousandths(Job::Hunter);
        let mut left = self.hunt_thousandths();
        if killed == 0 {
            return None;
        }
        (1..=400).find(|_| {
            left = Self::hunt_after(left, killed);
            left == 0
        })
    }

    /// By how much the game in the woods grows (or shrinks, if below 0) in a day.
    #[must_use]
    pub fn hunt_flow(&self) -> i32 {
        let whole = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
        (whole(Self::hunt_grows(self.hunt_thousandths()))
            - whole(self.makes_thousandths(Job::Hunter)))
            / 1000
    }

    /// The game wins back a day's worth, after `killed` thousandths of meat have been taken.
    /// True if that was the last of it.
    fn thin_out(&mut self, killed: u32) -> bool {
        let Some((_, v)) = self.village.iter_mut().next() else {
            return false;
        };
        if v.hunt == 0 {
            return false;
        }
        v.hunt = Self::hunt_after(v.hunt, killed);
        if v.hunt == 0 {
            v.resources = v.resources.without(Resource::Hunt);
        }
        v.hunt == 0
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
        let taken_down = match *c {
            Command::Demolish { plot } => self.building_on(plot).map(|(_, b)| b),
            _ => None,
        };
        self.carry_out(*c)?;
        self.note_players_hand(*c, taken_down);
        if matches!(
            c,
            Command::Build { .. } | Command::SetYard { kind: Some(_), .. }
        ) {
            self.players_placed();
        }
        Ok(())
    }

    /// The last tick on which the player had something put up here, or a village founded from here.
    #[must_use]
    pub fn last_placed(&self) -> Option<u64> {
        self.village.iter().next()?.1.placed
    }

    fn players_placed(&mut self) {
        let now = self.tick;
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.placed = Some(now);
        }
    }

    /// The same, whoever gave the order: the player or the keeper of the hall.
    fn carry_out(&mut self, c: Command) -> Result<(), CommandError> {
        match c {
            Command::Build { plot, kind } => {
                let at = self.can_build(plot, kind)?;
                self.start(at, kind);
            }
            Command::Demolish { plot } => {
                let (b, old) = self.can_demolish(plot)?;
                let behind = self.job_behind(b, &old);
                self.despawn(b);
                let own = old.kind.places().map(|(job, _)| job);
                for job in own.into_iter().chain(behind) {
                    self.close_posts(job);
                }
            }
            Command::SetYard { plot, kind } => self.set_yard(plot, kind)?,
            Command::SetPosts { job, count } => self.fund(job, count)?,
            Command::SetSalary { job, pay } => {
                if let Some((_, v)) = self.village.iter_mut().next() {
                    v.salaries[job as usize] = pay.min(MOST_PAY);
                    v.auto_pay[job as usize] = false;
                    v.subsidised[job as usize] = false;
                }
            }
            Command::SetTax { class, rate } => {
                if let Some((_, v)) = self.village.iter_mut().next() {
                    v.taxes[class as usize] = rate;
                }
            }
            Command::SetAutoSalary { job } => {
                if let Some((_, v)) = self.village.iter_mut().next() {
                    v.auto_pay[job as usize] = true;
                }
                self.set_fair_salary(job);
            }
            Command::SetSubsidy { job, on } => {
                if let Some((_, v)) = self.village.iter_mut().next() {
                    v.subsidised[job as usize] = on;
                    v.auto_pay[job as usize] |= on;
                }
                self.set_fair_salary(job);
            }
            Command::SetBuildsFarms { on } => {
                if let Some((_, v)) = self.village.iter_mut().next() {
                    v.builds_farms = on;
                }
            }
            Command::Appoint { name } => self.appoint(name)?,
            Command::Dismiss => self.dismiss()?,
            Command::HandOver { duty, on } => self.hand_over(duty, on)?,
            Command::Strike { duty } => self.strike(duty)?,
            Command::Guide { aim } => self.guide(aim)?,
            Command::SendSettlers { go } => self.send_settlers(go)?,
            Command::Fish { water } => self.send_to_fish(water)?,
            Command::SetShare { kind, good, a_day } => self.set_share(kind, good, a_day)?,
        }
        Ok(())
    }

    fn fund(&mut self, job: Job, count: u32) -> Result<(), CommandError> {
        if let Some(most) = self.most(job).filter(|most| count > *most) {
            if !job.builds_own() || !self.builds_farms() {
                return Err(CommandError::NoPlaces { job, places: most });
            }
            self.start_workplaces(job, count - most)?;
        }
        self.set_posts(job, count);
        let now = self.workers(job);
        self.lay_off(job, now.saturating_sub(count));
        // However many are wanted, no more than those without a job can take it.
        for _ in now..count.min(now.saturating_add(self.idle())) {
            self.fill(job, 1);
        }
        Ok(())
    }

    /// Up to `n` of the idle who would take a job do, the most use first.
    fn fill(&mut self, job: Job, n: u32) {
        let (seems, living) = (self.seems_to_pay(job), self.living());
        let would = |k: &Kind| job.is_open_to(k) && seems >= expects(k, living);
        if job.is_choosy() {
            self.free_for(|k| would(k) && job.suits(k), n);
            self.free_for(would, n);
        }
        // The best educated do the most.
        let order = |k: &Kind| std::cmp::Reverse((job.suits(k), k.education));
        self.move_some(None, Some(job), n, would, order);
    }

    /// How many who may do a job are idle, or do something that anybody could take over.
    #[must_use]
    pub fn to_be_had(&self, job: Job) -> u32 {
        self.people(|k| job.is_open_to(k) && k.job.is_none_or(|j| !j.is_choosy()))
    }

    /// Sees to it that `n` of the idle are `fit`, if so many are at all: idle people who are not
    /// take over the jobs of those who are.
    fn free_for(&mut self, fit: impl Fn(&Kind) -> bool, n: u32) {
        let idle = |w: &Self, is| w.people(|k| k.job.is_none() && fit(k) == is);
        for other in Job::ALL.into_iter().filter(|j| !j.is_choosy()) {
            let suited = self.people(|k| k.job == Some(other) && fit(k));
            let short = n.saturating_sub(idle(self, true));
            let swap = short.min(suited).min(idle(self, false));
            let order = |k: &Kind| (fit(k), k.education);
            self.change_job(Some(other), None, swap, |k| std::cmp::Reverse(order(k)));
            self.change_job(None, Some(other), swap, order);
        }
    }

    /// Starts as many workplaces as it takes for `workers` more, on the best placed free fields.
    /// All of them or none.
    fn start_workplaces(&mut self, job: Job, workers: u32) -> Result<(), CommandError> {
        let Some(kind) = job.workplace() else {
            return Ok(());
        };
        if let Some(r) = kind.needs().filter(|r| !self.has(*r)) {
            return Err(CommandError::NoResource(r));
        }
        let farms = workers.div_ceil(kind.places().map_or(1, |(_, n)| n));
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

    /// Pays for a building and pegs it out, in place of what may stand there.
    fn start(&mut self, plot: Entity, kind: BuildingKind) {
        self.take_stock(Good::Wood, kind.wood());
        self.take_stock(Good::Stone, kind.stone());
        let old = self.buildings.iter().find(|(_, b)| b.plot == plot);
        let old = old.map(|(e, _)| e);
        let b = old.unwrap_or_else(|| self.spawn());
        let work = 0;
        self.buildings.insert(b, Building { kind, plot, work });
    }

    /// Whether `kind` could be started on `plot` now, and the plot's entity if so.
    ///
    /// # Errors
    /// Returns why it could not.
    pub fn can_build(&self, plot: PlotId, kind: BuildingKind) -> Result<Entity, CommandError> {
        let (at, p) = self.plot(plot).ok_or(CommandError::UnknownPlot(plot))?;
        if kind == BuildingKind::Townhouse {
            let on = self.building_on(plot).map(|(_, b)| b);
            if !on.is_some_and(|b| b.kind == BuildingKind::House && b.is_finished()) {
                return Err(CommandError::NoHouse(plot));
            }
            if self.rising() == 0 {
                return Err(CommandError::NobodyRises);
            }
        } else if self.is_taken(at) {
            return Err(CommandError::PlotTaken(plot));
        } else if self.stage() < kind.stage() {
            return Err(CommandError::NotYet(kind.stage()));
        } else if kind.is_only_one() && self.buildings.iter().any(|(_, b)| b.kind == kind) {
            return Err(CommandError::OnlyOne(kind));
        }
        if p.ground != kind.ground() {
            return Err(CommandError::WrongGround(kind.ground()));
        }
        if !self.is_open(&p) {
            return Err(CommandError::NotUrban(plot));
        }
        if kind == BuildingKind::Urban && self.small_plots(plot).next().is_none() {
            return Err(CommandError::NoSmallPlots(plot));
        }
        if let Some(r) = kind.needs().filter(|r| !self.has(*r)) {
            return Err(CommandError::NoResource(r));
        }
        let needs = kind.wood();
        if self.stock().get(Good::Wood) < needs {
            return Err(CommandError::NotEnoughWood { needs });
        }
        let needs = kind.stone();
        if self.stock().get(Good::Stone) < needs {
            return Err(CommandError::NotEnoughStone { needs });
        }
        Ok(at)
    }

    /// What would be taken down on `plot`, if it can be now.
    ///
    /// # Errors
    /// Returns why it could not.
    pub fn can_demolish(&self, plot: PlotId) -> Result<(Entity, Building), CommandError> {
        let (e, b) = self
            .building_on(plot)
            .ok_or(CommandError::NothingThere(plot))?;
        let mut small = self.small_plots(plot);
        if b.kind == BuildingKind::Urban && small.any(|p| self.is_taken(p)) {
            return Err(CommandError::SmallPlotsTaken(plot));
        }
        Ok((e, b))
    }

    /// How far the player has come, which decides what can be built.
    #[must_use]
    pub fn stage(&self) -> Stage {
        let mut all = self.village.iter();
        all.next().map_or(Stage::Peasants, |(_, v)| v.stage)
    }

    /// Notes that the player has come this far, here or elsewhere.
    fn reach(&mut self, stage: Stage) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.stage = v.stage.max(stage);
        }
    }

    /// Whether people like these would become townsfolk if they had a place in a townhouse.
    fn would_rise(g: &Group) -> bool {
        g.kind.class == Class::Peasant && g.kind.is_educated() && g.mood() == Mood::Happy
    }

    /// Peasants who can read, are happy and only want a townhouse to become townsfolk.
    #[must_use]
    pub fn rising(&self) -> u32 {
        let of = self.groups.iter().filter(|(_, g)| Self::would_rise(g));
        of.map(|(_, g)| g.amount).sum()
    }

    fn is_taken(&self, plot: Entity) -> bool {
        self.buildings.iter().any(|(_, b)| b.plot == plot)
    }

    fn plot(&self, id: PlotId) -> Option<(Entity, Plot)> {
        let mut all = self.plots.iter();
        all.find(|(_, p)| p.id == id).map(|(e, p)| (e, *p))
    }

    /// The small plots of a field, for when it is urbanised.
    fn small_plots(&self, field: PlotId) -> impl Iterator<Item = Entity> + '_ {
        let all = self.plots.iter();
        all.filter(move |(_, p)| p.within == Some(field))
            .map(|(e, _)| e)
    }

    /// Whether a plot is there to be built on: the small ones in a field only are once that is
    /// urbanised.
    #[must_use]
    pub fn is_open(&self, plot: &Plot) -> bool {
        plot.within.is_none_or(|field| {
            let on = self.building_on(field).map(|(_, b)| b);
            on.is_some_and(|b| b.kind == BuildingKind::Urban && b.is_finished())
        })
    }

    /// Whether the plot of this number [is open](Town::is_open).
    #[must_use]
    pub fn has_plot(&self, id: PlotId) -> bool {
        self.plot(id).is_some_and(|(_, p)| self.is_open(&p))
    }

    /// What stands or is going up on a plot.
    #[must_use]
    pub fn building_on(&self, id: PlotId) -> Option<(Entity, Building)> {
        let (at, _) = self.plot(id)?;
        let mut all = self.buildings.iter();
        all.find(|(_, b)| b.plot == at).map(|(e, b)| (e, *b))
    }

    /// Whether a building has gone to ruin, finished or not: its parcel no longer has the resource
    /// it needs. It is of no use to anybody, and in the way until it is taken down.
    #[must_use]
    pub fn is_ruin(&self, b: &Building) -> bool {
        b.kind.needs().is_some_and(|r| !self.has(r))
    }

    /// Whether there is work left to do on a building.
    #[must_use]
    pub fn is_going_up(&self, b: &Building) -> bool {
        !b.is_finished() && !self.is_ruin(b)
    }

    /// Finished buildings of a kind that are not in ruins, oldest first.
    pub fn finished(&self, kind: BuildingKind) -> impl Iterator<Item = (Entity, &Building)> {
        self.buildings
            .iter()
            .filter(move |(_, b)| b.kind == kind && b.is_finished() && !self.is_ruin(b))
    }

    #[must_use]
    pub fn population(&self) -> u32 {
        self.people(|_| true)
    }

    /// Beds in finished houses, taken or not. Anybody can have any of them. A house that is being
    /// made into a townhouse keeps those it had.
    #[must_use]
    pub fn beds(&self) -> u32 {
        self.buildings.iter().map(|(_, b)| b.beds()).sum()
    }

    /// How many live here of a class.
    #[must_use]
    pub fn of_class(&self, class: Class) -> u32 {
        self.people(|k| k.class == class)
    }

    #[must_use]
    pub fn workers(&self, job: Job) -> u32 {
        self.people(|k| k.job == Some(job))
    }

    /// People without a job.
    #[must_use]
    pub fn idle(&self) -> u32 {
        self.people(|k| k.job.is_none())
    }

    /// Whether people of a kind gather their own grain and wood: those without a job do. It is just
    /// enough for themselves.
    #[must_use]
    pub fn gathers(&self, kind: &Kind) -> bool {
        kind.job.is_none()
    }

    /// How many people live off the village's stock, and do not gather for themselves.
    #[must_use]
    pub fn draws(&self) -> u32 {
        self.people(|k| !self.gathers(k))
    }

    /// How many of a class live off the village's stock.
    fn draws_of(&self, class: Class) -> u32 {
        self.people(|k| k.class == class && !self.gathers(k))
    }

    /// The homes of a class that burn the village's wood: one for as many as share one
    /// ([`Class::share_a_home`]) of those who do not gather their own.
    fn hearths_of(&self, class: Class) -> u32 {
        self.draws_of(class).div_ceil(class.share_a_home())
    }

    /// The homes that burn the village's wood. Each burns one a day, but for the season
    /// ([`season::Season::fires`]).
    #[must_use]
    pub fn hearths(&self) -> u32 {
        Class::ALL.into_iter().map(|c| self.hearths_of(c)).sum()
    }

    /// How many people the alehouses have room for, with the bartenders there are.
    #[must_use]
    pub fn alehouse_seats(&self) -> u32 {
        let (_, each) = BuildingKind::Alehouse
            .places()
            .unwrap_or((Job::Bartender, 1));
        let places = self.places(Job::Bartender).unwrap_or(0);
        let bartenders = self.workers(Job::Bartender).min(places);
        bartenders.saturating_mul(ALEHOUSE_SEATS / each)
    }

    /// How many people the alehouses will serve in a day as things are.
    #[must_use]
    pub fn alehouse_guests(&self) -> u32 {
        self.guests(&self.shop(&self.day().stock))
    }

    /// How many people the alehouses serve in a day: those who have something to drink can have
    /// it there, as far as there are seats. It takes no more drinks than having it at home.
    fn guests(&self, shopping: &Shopping) -> u32 {
        self.alehouse_seats().min(shopping.drinkers)
    }

    /// People with a basic education.
    #[must_use]
    pub fn educated(&self) -> u32 {
        self.people(Kind::is_educated)
    }

    /// How many people are of the kinds that `which` picks.
    fn people(&self, which: impl Fn(&Kind) -> bool) -> u32 {
        let of = self.groups.iter().filter(|(_, g)| which(&g.kind));
        of.map(|(_, g)| g.amount).sum()
    }

    /// Whether the village starts farms by itself when more people are asked for who work on one.
    #[must_use]
    pub fn builds_farms(&self) -> bool {
        self.village
            .iter()
            .next()
            .is_some_and(|(_, v)| v.builds_farms)
    }

    /// How many can do a job now, in finished buildings and in workshops behind houses, or `None`
    /// if there is no limit.
    #[must_use]
    pub fn places(&self, job: Job) -> Option<u32> {
        let kind = job.workplace()?;
        let each = kind.places().map_or(0, |(_, n)| n);
        let behind = self.workshops(kind) * yard::WORKSHOP_PLACES;
        Some(count(self.finished(kind)).saturating_mul(each) + behind)
    }

    /// How many can be given a job. Where farms are started by themselves those
    /// who work on them build theirs first, so there it counts those going up.
    #[must_use]
    pub fn most(&self, job: Job) -> Option<u32> {
        if !job.builds_own() || !self.builds_farms() {
            return self.places(job);
        }
        let kind = job.workplace()?;
        let farms = self.buildings.iter().filter(|(_, b)| b.kind == kind);
        Some(count(farms).saturating_mul(kind.places().map_or(0, |(_, n)| n)))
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
            BuildingKind::Dock => self.fishes().map_or(Permille::ZERO, fishing::Water::catch),
            _ => Permille::ONE,
        }
    }

    /// What everybody doing a job makes in a day, to the unit below, given all it takes. They go
    /// to the best places first.
    #[must_use]
    pub fn makes(&self, job: Job) -> u32 {
        self.makes_thousandths(job) / 1000
    }

    /// What comes of a job besides what it [makes](Town::makes), in thousandths
    /// ([`BuildingKind::makes_too`]).
    fn makes_too_thousandths(&self, job: Job) -> Option<(Good, u32)> {
        let kind = job.workplace()?;
        let (good, n) = kind.makes_too()?;
        let made = u64::from(self.makes_in_any_season(job)) * u64::from(n);
        let made = made.checked_div(u64::from(kind.output()))?;
        Some((good, u32::try_from(made).unwrap_or(u32::MAX)))
    }

    /// The tools that places where a job is done wear out in a day, one for each that is worked
    /// in, and how many they would if there were enough. Farms get theirs before quarries.
    #[must_use]
    pub fn wears_out(&self, job: Job) -> (u32, u32) {
        let mut left = self.stock().get(Good::Tools);
        for (j, kind) in Job::ALL.map(|j| (j, j.workplace())) {
            let Some(kind) = kind.filter(|k| k.takes_tools()) else {
                continue;
            };
            let each = kind.places().map_or(1, |(_, n)| n);
            let at_it = self.workers(j).min(self.places(j).unwrap_or(0));
            let wanted = at_it.div_ceil(each);
            let used = wanted.min(left);
            left -= used;
            if j == job {
                return (used, wanted);
            }
        }
        (0, 0)
    }

    fn makes_thousandths(&self, job: Job) -> u32 {
        let made = self.makes_in_any_season(job);
        match job {
            Job::Farmer | Job::TreeKeeper => self.in_season(made),
            _ => made,
        }
    }

    fn makes_in_any_season(&self, job: Job) -> u32 {
        let Some(kind) = job.workplace() else {
            return 0;
        };
        let Some((_, places)) = kind.places().filter(|_| kind.makes().is_some()) else {
            return 0;
        };
        let mut at: Vec<Permille> = self
            .finished(kind)
            .filter_map(|(_, b)| Some(self.suits_at(b.plot, self.plots.get(b.plot)?, kind)))
            .collect();
        at.sort_unstable_by(|a, b| b.cmp(a));
        let workers = self.workers(job);
        let mut hands = workers;
        let mut share = 0u64;
        for suits in at {
            let here = hands.min(places);
            hands -= here;
            share += u64::from(here) * u64::from(suits.get());
        }
        let behind = hands.min(self.workshops(kind) * yard::WORKSHOP_PLACES);
        share += u64::from(behind) * u64::from(Permille::ONE.get());
        if workers == 0 {
            return 0;
        }
        let full = share * u64::from(kind.output()) * u64::from(self.hands(job));
        let made = full / (u64::from(places) * u64::from(workers) * 1000);
        // Twice as much where there are tools.
        let (tools, wanted) = self.wears_out(job);
        let made = made + made * u64::from(tools) / u64::from(wanted.max(1));
        let made = made * u64::from(self.called_to(job)) / 100;
        let made = u32::try_from(made).unwrap_or(u32::MAX);
        match job {
            Job::Hunter => made.min(self.hunt_thousandths()),
            Job::Farmer => self.soil().of(made),
            _ => made,
        }
    }

    /// How many people the churches serve: each priest who can read has a share of the seats.
    #[must_use]
    pub fn seats(&self) -> u32 {
        let able = self.people(|k| k.job == Some(Job::Priest) && k.is_educated());
        let each = SEATS / BuildingKind::Church.places().map_or(1, |(_, n)| n);
        let priests = able.min(self.places(Job::Priest).unwrap_or(0));
        let church = priests.saturating_mul(each);
        let is_great = self.village.iter().any(|(_, v)| v.cathedral);
        if is_great && church > 0 {
            church + works::CATHEDRAL_SEATS
        } else {
            church
        }
    }

    /// The teachers who can teach: those with a high education and a place in a schoolhouse.
    #[must_use]
    pub fn teachers(&self) -> u32 {
        let able = self.people(|k| k.job == Some(Job::Teacher) && Job::Teacher.suits(k));
        able.min(self.places(Job::Teacher).unwrap_or(0))
    }

    /// How many people the schoolhouses serve: each able teacher has a share of the pupils.
    #[must_use]
    pub fn pupils(&self) -> u32 {
        let each = PUPILS / BuildingKind::Schoolhouse.places().map_or(1, |(_, n)| n);
        self.teachers().saturating_mul(each)
    }

    /// How many people can have a basic education: [`SCHOOLED_AT_SCHOOL`] of those the
    /// schoolhouses serve, and [`SCHOOLED`] of those among the rest whom the churches do. Schools
    /// beyond those needed to serve everybody teach the other half.
    #[must_use]
    pub fn most_educated(&self) -> u32 {
        let at_school = self.pupils().min(self.population());
        let at_church = self.seats().min(self.population() - at_school);
        let (_, in_each) = BuildingKind::Schoolhouse
            .places()
            .unwrap_or((Job::Teacher, 1));
        let needed = self.population().div_ceil(PUPILS) * in_each;
        let again = self.teachers().saturating_sub(needed) * (PUPILS / in_each);
        let again = SCHOOLED_AT_SCHOOL.of(again.min(self.population()));
        SCHOOLED_AT_SCHOOL.of(at_school) + again + SCHOOLED.of(at_church)
    }

    /// How well a need is met, averaged over everybody who has it. Zero if nobody does.
    #[must_use]
    pub fn need(&self, n: Need) -> Permille {
        self.average(|g| g.asks(n), |g| g.need(n))
    }

    /// The same for one class.
    #[must_use]
    pub fn need_of(&self, class: Class, n: Need) -> Permille {
        self.average(|g| g.kind.class == class, |g| g.need(n))
    }

    /// The average happiness.
    #[must_use]
    pub fn happiness(&self) -> Permille {
        self.average(|_| true, Group::happiness)
    }

    /// How many days there are between newcomers while there is a bed to spare, or `None` if nobody
    /// would live here ([`NEWCOMER_EVERY`]).
    #[must_use]
    pub fn newcomer_every(&self) -> Option<u32> {
        let happy = self.happiness();
        let mut all = NEWCOMER_EVERY.into_iter();
        all.find(|(least, _)| happy >= *least).map(|(_, days)| days)
    }

    /// The average happiness of a class.
    #[must_use]
    pub fn happiness_of(&self, class: Class) -> Permille {
        self.average(|g| g.kind.class == class, Group::happiness)
    }

    /// What those doing a job get done together, in thousandths of a day's work.
    fn hands(&self, job: Job) -> u32 {
        let doing = self.groups.iter().filter(|(_, g)| g.kind.job == Some(job));
        let all = doing.map(|(_, g)| g.amount.saturating_mul(g.speed())).sum();
        all - self.away().of(all)
    }

    fn average(&self, whose: impl Fn(&Group) -> bool, of: impl Fn(&Group) -> Permille) -> Permille {
        let all = self.groups.iter().filter(|(_, g)| whose(g));
        let (sum, n) = all.fold((0u64, 0u64), |(sum, n), (_, g)| {
            let amount = u64::from(g.amount);
            (sum + u64::from(of(g).get()) * amount, n + amount)
        });
        let mean = sum.checked_div(n).unwrap_or(0);
        Permille::new(u16::try_from(mean).unwrap_or(1000))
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

    /// What there is of a good in `stock` for animals and workshops: what is left over when
    /// [`KEPT_DAYS`] of grain and firewood for everybody are put by. Fruit is kept only if there
    /// would be too little food without it.
    fn spare(&self, stock: &Stock, g: Good) -> u32 {
        let food = self.population() * KEPT_DAYS;
        let kept = match g {
            Good::Grain => food,
            // Only as far as there is not enough else to eat.
            Good::Fruit => {
                let others = Good::FOOD.into_iter().filter(|f| *f != g);
                food.saturating_sub(others.map(|f| stock.get(f)).sum())
            }
            Good::Wood => self.wood_ahead(self.hearths(), KEPT_DAYS),
            _ => 0,
        };
        stock.get(g).saturating_sub(kept)
    }

    /// What workshops and farms would use of a good in a day if there were enough.
    fn works_up(&self, g: Good) -> u32 {
        let worn: u32 = match g {
            Good::Tools => Job::ALL.iter().map(|j| self.wears_out(*j).1).sum(),
            _ => 0,
        };
        let takes = |job: &Job| {
            let kind = job.workplace()?;
            let (_, n) = kind.uses().iter().find(|u| u.0 == g)?;
            Some(self.makes_thousandths(*job).div_ceil(kind.lot() * 1000) * n)
        };
        worn + Job::ALL.iter().filter_map(takes).sum::<u32>()
    }

    /// How many lots a kind of building could make of what `stock` has to spare.
    fn lots(&self, stock: &Stock, kind: BuildingKind) -> u32 {
        let uses = kind.uses().iter();
        let most = uses.map(|(g, n)| self.may_take(stock, kind, *g) / n).min();
        most.unwrap_or(u32::MAX)
    }

    /// What a job makes in a day as things are: less than it could ([`Town::makes`]) if there is
    /// too little of what it takes.
    #[must_use]
    pub fn turns_out(&self, job: Job) -> u32 {
        self.day().made[job as usize]
    }

    /// The meat herders get out of their animals in a day.
    #[must_use]
    pub fn raised(&self) -> u32 {
        self.turns_out(Job::Herder)
    }

    /// What a day's work brings and takes, as things are.
    fn day(&self) -> Day {
        let mut day = Day {
            made: [0; Job::ALL.len()],
            stock: self.stock(),
            gained: Stock::default(),
            used: Stock::default(),
        };
        let makers = Job::ALL.map(|j| (j, j.workplace().and_then(|k| Some((k, k.makes()?)))));
        // What takes nothing comes first: the others may take it. Then what the player has set.
        for turn in [Turn::Raw, Turn::Set, Turn::Rest] {
            for kind in yard::YardKind::FOOD {
                let its = match kind {
                    yard::YardKind::Pen => Turn::Rest,
                    _ => Turn::Raw,
                };
                if its != turn {
                    continue;
                }
                let mut made = self.yards_make(kind) / 1000;
                if kind == yard::YardKind::Pen {
                    made = made.min(self.spare(&day.stock, Good::Grain) / GRAIN_PER_MEAT);
                    day.stock.take(Good::Grain, made * GRAIN_PER_MEAT);
                    day.used.add(Good::Grain, made * GRAIN_PER_MEAT);
                }
                day.stock.add(kind.makes(), made);
                day.gained.add(kind.makes(), made);
            }
            for (job, (kind, good)) in makers.iter().filter_map(|(j, m)| Some((*j, (*m)?))) {
                let its = match kind.uses() {
                    [] => Turn::Raw,
                    _ if self.is_set(job) => Turn::Set,
                    _ => Turn::Rest,
                };
                if its != turn {
                    continue;
                }
                let most = self.lots(&day.stock, kind).saturating_mul(kind.lot());
                let made = self.makes(job).min(most);
                for (g, n) in kind.uses() {
                    let used = (made * n).div_ceil(kind.lot());
                    day.stock.take(*g, used);
                    day.used.add(*g, used);
                }
                let too = self.makes_too_thousandths(job).map(|(g, n)| (g, n / 1000));
                for (g, n) in too.into_iter().chain([(good, made)]) {
                    day.stock.add(g, n);
                    day.gained.add(g, n);
                }
                day.used.add(Good::Tools, self.wears_out(job).0);
                day.made[job as usize] = made;
            }
        }
        day
    }

    /// What a good gains and loses in a day, as things are.
    #[must_use]
    pub fn flow(&self, g: Good) -> (u32, u32) {
        let (made, bought, used) = self.flow_parts(g);
        (made, bought + used)
    }

    /// What a good gains in a day, what people buy of it, and what else it loses.
    fn flow_parts(&self, g: Good) -> (u32, u32, u32) {
        let day = self.day();
        let gone = self.spoils(g) / 1000;
        let consumed = self.buys(&day.stock, g);
        (day.gained.get(g), consumed, day.used.get(g) + gone)
    }

    /// What people would have of a good in a day, out of what `stock` holds.
    fn buys(&self, stock: &Stock, g: Good) -> u32 {
        let shopping = self.shop(stock);
        match g {
            Good::Wood => shopping.wood_wanted,
            Good::Crafts => shopping.crafts,
            _ => match (
                Good::FOOD.iter().position(|f| *f == g),
                Good::DRINKS.iter().position(|d| *d == g),
            ) {
                (Some(k), _) => shopping.eaten[k],
                (_, Some(k)) => shopping.drunk[k],
                _ => 0,
            },
        }
    }

    /// How much of a good goes bad in a day, in thousandths ([`Good::spoils`]).
    #[must_use]
    pub fn spoils(&self, g: Good) -> u32 {
        self.stock().get(g).saturating_mul(g.spoils())
    }

    fn add_stock(&mut self, g: Good, n: u32) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.stock.add(g, n);
        }
    }

    /// Adds `thousandths` of a good; what does not make a whole one is kept for tomorrow.
    fn add_thousandths(&mut self, g: Good, thousandths: u32) {
        let whole = self.village.iter_mut().next().map_or(0, |(_, v)| {
            let all = v.spare_goods[g as usize].saturating_add(thousandths);
            v.spare_goods[g as usize] = all % 1000;
            all / 1000
        });
        self.add_stock(g, whole);
    }

    fn take_stock(&mut self, g: Good, n: u32) -> bool {
        let mut all = self.village.iter_mut();
        all.next().is_some_and(|(_, v)| v.stock.take(g, n))
    }

    /// Has everybody who does a job that takes other goods make what they can out of what there is.
    /// What does not make a whole lot is kept for tomorrow, but no work that there was nothing for.
    fn turn(&mut self, job: Job) {
        let Some((kind, good)) = job.workplace().and_then(|k| Some((k, k.makes()?))) else {
            return;
        };
        let made = self.makes_thousandths(job);
        let lot = kind.lot() * 1000;
        let ready = self.village.iter_mut().next().map_or(0, |(_, v)| {
            let all = v.spare_goods[good as usize].saturating_add(made);
            v.spare_goods[good as usize] = all % lot;
            all / lot
        });
        let lots = ready.min(self.lots(&self.stock(), kind));
        for (g, n) in kind.uses() {
            self.take_stock(*g, lots * n);
            self.has_used(*g, lots * n);
        }
        self.add_stock(good, lots * kind.lot());
    }

    /// Notes whether there was enough of a good today. True if there no longer is.
    fn set_enough(&mut self, g: Good, enough: bool) -> bool {
        self.village.iter_mut().next().is_some_and(|(_, v)| {
            let was = std::mem::replace(&mut v.enough[g as usize], enough);
            was && !enough
        })
    }

    /// Adds `days` to what whoever is learning there has learnt. True if they are done.
    fn has_learnt(&mut self, at: Lessons, days: u32) -> bool {
        let which = at as usize;
        self.village.iter_mut().next().is_some_and(|(_, v)| {
            v.learning[which] += days;
            let done = v.learning[which] >= LEARNING_DAYS;
            if done {
                v.learning[which] -= LEARNING_DAYS;
            }
            done
        })
    }

    /// Whole days of work, or animals' worth of meat, out of `thousandths`; the rest is kept for
    /// tomorrow. `which` is
    /// [`Village::spare_work`]'s.
    fn whole(&mut self, which: usize, thousandths: u32) -> u32 {
        self.village.iter_mut().next().map_or(0, |(_, v)| {
            let all = v.spare_work[which].saturating_add(thousandths);
            v.spare_work[which] = all % 1000;
            all / 1000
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

    /// `n` peasants who can do nothing yet move in.
    pub(crate) fn add_people(&mut self, n: u32) {
        self.join(Group::new(Kind::default(), n, Permille::new(700)));
    }

    /// Adds people to the group of their kind, or makes it if there is none.
    fn join(&mut self, new: Group) {
        if new.amount == 0 {
            return;
        }
        let mut all = self.groups.iter_mut();
        if let Some((_, g)) = all.find(|(_, g)| g.kind == new.kind) {
            g.mix(&new);
            return;
        }
        drop(all);
        let e = self.spawn();
        self.groups.insert(e, new);
    }

    /// `n` of the idle go away, the least educated first.
    fn idle_leave(&mut self, n: u32) {
        self.move_idle(&mut Self::empty(), n);
    }

    /// Moves `n` of the idle to another village, the least educated first.
    fn move_idle(&mut self, to: &mut Self, n: u32) {
        let idle = self.groups.iter().filter(|(_, g)| g.kind.job.is_none());
        let mut idle: Vec<(Kind, Entity)> = idle.map(|(e, g)| (g.kind, e)).collect();
        idle.sort_unstable();
        let mut left = n;
        for (_, e) in idle {
            let Some(g) = self.take_out(e, left).filter(|_| left > 0) else {
                break;
            };
            left -= g.amount;
            to.join(g);
        }
    }

    /// Takes up to `n` people out of a group, as they are. An empty group is gone.
    fn take_out(&mut self, from: Entity, n: u32) -> Option<Group> {
        let g = self.groups.get_mut(from)?;
        let mut out = *g;
        out.amount = n.min(g.amount);
        // Everybody in a group has as much money as the others.
        let theirs = u64::from(g.purse) * u64::from(out.amount) / u64::from(g.amount.max(1));
        out.purse = u32::try_from(theirs).unwrap_or(g.purse);
        g.purse -= out.purse;
        g.amount -= out.amount;
        if g.amount == 0 {
            self.despawn(from);
        }
        Some(out)
    }

    /// Gives `n` of those doing `from` the job `to`, the kinds that `order` puts first first.
    fn change_job<O: Ord>(
        &mut self,
        from: Option<Job>,
        to: Option<Job>,
        n: u32,
        order: impl Fn(&Kind) -> O,
    ) {
        self.move_some(from, to, n, |_| true, order);
    }

    /// The same, of those kinds only that `who` picks.
    fn move_some<O: Ord>(
        &mut self,
        from: Option<Job>,
        to: Option<Job>,
        n: u32,
        who: impl Fn(&Kind) -> bool,
        order: impl Fn(&Kind) -> O,
    ) {
        let doing = self.groups.iter();
        let doing = doing.filter(|(_, g)| g.kind.job == from && who(&g.kind));
        let mut doing: Vec<(O, Entity)> = doing.map(|(e, g)| (order(&g.kind), e)).collect();
        doing.sort_unstable();
        let mut left = n;
        for (_, e) in doing {
            let Some(mut g) = self.take_out(e, left).filter(|_| left > 0) else {
                break;
            };
            left -= g.amount;
            g.kind.job = to;
            self.join(g);
        }
    }

    /// Makes `n` of those doing `job` idle, the least educated first.
    fn lay_off(&mut self, job: Job, n: u32) {
        self.change_job(Some(job), None, n, |k| k.education);
    }
}

/// When in a day something is made ([`Town::day`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Turn {
    /// It takes nothing.
    Raw,
    /// The player has said how much it gets.
    Set,
    Rest,
}

/// What a day's work brings and takes ([`Town::day`]).
struct Day {
    /// By job.
    made: [u32; Job::ALL.len()],
    /// What there is after it, before anybody eats.
    stock: Stock,
    gained: Stock,
    used: Stock,
}

/// How far a class has a need met, when the shares of its people who have each of the things
/// that meet it are `have`. The things make up for each other, up to as many as it asks for.
fn met<const N: usize>(class: Class, n: Need, have: [Permille; N]) -> Permille {
    let sum: u32 = have.iter().map(|p| u32::from(p.get())).sum();
    let met = sum.checked_div(class.asks(n)).unwrap_or(0);
    Permille::new(u16::try_from(met).unwrap_or(1000))
}

/// Shares `n` out with no more than `most` of each: evenly, but for more of the cheaper, so that
/// as much is spent on each.
fn share_by_price<const N: usize>(n: u32, most: [u32; N], prices: [u32; N]) -> [u32; N] {
    let (most, prices) = (most.map(u64::from), prices.map(|p| u64::from(p.max(1))));
    let mut order: Vec<usize> = (0..N).collect();
    order.sort_by_key(|k| most[*k] * prices[*k]);
    let part = |k: usize| 1_000_000 / prices[k];
    let mut parts: u64 = (0..N).map(part).sum();
    let (mut left, mut shares) = (u64::from(n), [0; N]);
    // From the scarcest up: what it falls short is made up by the others.
    for k in order {
        let share = most[k].min((left * part(k)).div_ceil(parts.max(1)));
        shares[k] = u32::try_from(share).unwrap_or(n);
        parts -= part(k);
        left -= share;
    }
    shares
}

fn count<T>(all: impl Iterator<Item = T>) -> u32 {
    u32::try_from(all.count()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod pace_tests;
#[cfg(test)]
mod tests;
