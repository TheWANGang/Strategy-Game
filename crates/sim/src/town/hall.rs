//! The guild hall and whoever keeps it. A village can have one hall. When it stands, three of the
//! people who live there come forward, and the player may choose one of them to keep it. The
//! player then hands over the pages of the ledger one at a time ([`Duty`]) and can take any back.
//!
//! A keeper says what they mean to do some days before they do it ([`Plan`]), so that the player
//! can strike it out. What the player strikes out or sets by hand is left alone for a while
//! ([`LET_BE_DAYS`]). What a keeper wants is in [`super::keeper`]; their [`Trait`]s bend it.
//!
//! The hall grows with use: a room for each page that has been kept there for long enough. With
//! all four it is a town hall, and whoever keeps every page in it is mayor ([`Title`]).
//!
//! People are still counted in groups. A keeper is one of them who also has a name: they keep
//! their job, their purse and their place in their group.

use serde::{Deserialize, Serialize};

pub use super::balance::hall::*;
use super::decrees::Decree;
use super::palace::Works;
use super::saved::By;
use super::{Building, BuildingKind, Class, Command, CommandError, Event, Good, Job, PlotId, Town};
use crate::ecs::{Entity, Fnv, Permille, StateHash};

/// How many names there are. The presentation has the names themselves.
pub const NAMES: u32 = 32;

/// A page of the ledger that can be handed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Duty {
    /// Taxes, and who teaches.
    People,
    /// How many posts there are for each job.
    Work,
    /// What goes up next, and where.
    Building,
    /// What is sent to the player's other villages, and what is asked for.
    Merchants,
}

impl Duty {
    pub const ALL: [Self; 4] = [Self::People, Self::Work, Self::Building, Self::Merchants];
}

/// What somebody is like, and so what they do when nobody tells them otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Trait {
    /// Puts more by, taxes more, and leaves luxuries for later.
    Thrifty,
    /// Opens a quarry early and turns houses into townhouses as soon as may be.
    Mason,
    /// Church and school before trade.
    Devout,
    /// A trading post and workshops first, and little put by.
    Trader,
    /// Fells and hunts lightly, and lays no lanes through fields.
    Woods,
    /// More houses, and more going up at once.
    Restless,
    /// Hardly any tax, and an alehouse early.
    OpenHanded,
}

impl Trait {
    pub const ALL: [Self; 7] = [
        Self::Thrifty,
        Self::Mason,
        Self::Devout,
        Self::Trader,
        Self::Woods,
        Self::Restless,
        Self::OpenHanded,
    ];

    /// What people who do a job tend to be like.
    const fn of(job: Option<Job>) -> Self {
        match job {
            Some(Job::Farmer | Job::Herder) => Self::Thrifty,
            Some(Job::Builder | Job::Digger | Job::Miner | Job::Smith) => Self::Mason,
            Some(Job::Priest | Job::Teacher) => Self::Devout,
            Some(Job::Fisher | Job::Crafter) => Self::Trader,
            Some(Job::Hunter | Job::Woodcutter | Job::TreeKeeper) => Self::Woods,
            Some(Job::Baker | Job::Brewer | Job::Bartender | Job::CiderMaker) => Self::OpenHanded,
            None => Self::Restless,
        }
    }
}

/// What the player would have a keeper work towards. It tips the scale as a trait does, and for
/// more: whoever keeps the hall, people still have to be fed and warm first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Aim {
    /// Houses before anything else, and more going up at once.
    People,
    /// The same, and tools, schooling and what is made out of other goods.
    Goods,
    /// A high tax, and houses for people who bring a purse. No builder is kept with nothing to build.
    Money,
    /// What people want before what they need less, and hardly any tax.
    Happiness,
}

impl Aim {
    pub const ALL: [Self; 4] = [Self::People, Self::Goods, Self::Money, Self::Happiness];
}

/// Somebody with a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// Below [`NAMES`]. No two who stand at once share one.
    pub name: u32,
    pub class: Class,
    /// What they did when they came forward.
    pub job: Option<Job>,
    pub traits: [Trait; 2],
}

impl Person {
    #[must_use]
    pub fn is(&self, t: Trait) -> bool {
        self.traits.contains(&t)
    }
}

/// What a keeper is called, which follows from what they keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Title {
    /// Has the hall, and no page yet.
    Keeper,
    Steward,
    /// Keeps every page, in a town hall.
    Mayor,
    /// A mayor who was given other towns as well ([`super::governor`]).
    Governor,
}

const fn usual_days() -> u32 {
    super::routes::USUAL_DAYS
}

/// What a keeper can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    Build {
        plot: PlotId,
        kind: BuildingKind,
    },
    Posts {
        job: Job,
        count: u32,
    },
    Tax {
        class: Class,
        rate: Permille,
    },
    Subsidise {
        job: Job,
    },
    Fish {
        water: super::fishing::WaterId,
    },
    /// A [standing route](super::routes) to the village of this number.
    /// Loads were once sent one by one.
    #[serde(alias = "Send")]
    Keep {
        to: usize,
        good: Good,
        #[serde(default = "usual_days")]
        days: u32,
    },
    /// From whoever has some to spare ([`super::requests`]).
    Ask {
        good: Good,
        amount: u32,
    },
}

impl Order {
    /// The command it is, unless it takes more than one village.
    #[must_use]
    pub const fn command(self) -> Option<Command> {
        Some(match self {
            Self::Build { plot, kind } => Command::Build { plot, kind },
            Self::Posts { job, count } => Command::SetPosts { job, count },
            Self::Tax { class, rate } => Command::SetTax { class, rate },
            Self::Subsidise { job } => Command::SetSubsidy { job, on: true },
            Self::Fish { water } => Command::Fish { water: Some(water) },
            Self::Keep { .. } | Self::Ask { .. } => return None,
        })
    }

    pub(super) const fn about(self) -> Matter {
        match self {
            Self::Build { kind, .. } => Matter::Kind(kind),
            Self::Posts { job, .. } => Matter::Posts(job),
            Self::Tax { class, .. } => Matter::Tax(class),
            Self::Subsidise { job } => Matter::Pay(job),
            Self::Fish { .. } => Matter::Fishing,
            Self::Keep { good, .. } => Matter::Sending(good),
            Self::Ask { good, .. } => Matter::Asking(good),
        }
    }
}

/// Why a keeper means to do something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// People lack it.
    Lack(super::Need),
    /// There will soon be too little.
    Short(Good),
    /// There is far more than anybody needs.
    Plenty(Good),
    /// It is how they are.
    Habit(Trait),
    /// The player asked for it.
    Asked(Aim),
    /// The player wants it of all towns.
    Decreed(Decree),
    /// Newcomers would have nowhere to live.
    Room,
    /// There are peasants ready to become townsfolk.
    Rising,
    /// There are places at work that nobody is paid to fill.
    Places(Job),
    /// Nobody takes the posts there are.
    NoTakers(Job),
    /// Something is going up, with too few to build it.
    Sites,
    NoPlots,
    /// Few can learn to read without one.
    NoSchool,
    /// The treasury cannot pay everybody, or soon will not.
    Money,
    /// The game would be hunted out.
    Overhunted,
    /// It is what is usual.
    Usual,
    /// The other village has too little.
    ShortThere(Good),
    /// There is none, or little, and nobody here could make it.
    NotMadeHere(Good),
}

/// Something a keeper means to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub order: Order,
    pub why: Why,
    /// The tick it is done on.
    pub due: u64,
}

/// What an order is about, for leaving that alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Matter {
    Kind(BuildingKind),
    Posts(Job),
    Pay(Job),
    Tax(Class),
    Sending(Good),
    Asking(Good),
    Fishing,
}

impl Matter {
    const fn duty(self) -> Duty {
        match self {
            Self::Kind(_) => Duty::Building,
            Self::Posts(Job::Priest | Job::Teacher) | Self::Pay(_) | Self::Tax(_) => Duty::People,
            Self::Posts(_) | Self::Fishing => Duty::Work,
            Self::Sending(_) | Self::Asking(_) => Duty::Merchants,
        }
    }
}

/// How soon a keeper turns to the next thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pace {
    Slow,
    Usual,
    Quick,
}

/// The hall of a village, on the entity of its building: it is gone when that is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hall {
    keeper: Option<Person>,
    candidates: Vec<Person>,
    /// The tick the candidates came forward on.
    since: u64,
    #[serde(with = "By::<Duty>")]
    kept: [bool; Duty::ALL.len()],
    /// Days each page has been kept, up to [`ROOM_DAYS`].
    #[serde(with = "By::<Duty>")]
    rooms: [u32; Duty::ALL.len()],
    #[serde(with = "By::<Duty>")]
    plans: [Option<Plan>; Duty::ALL.len()],
    /// The tick from which a keeper looks at a page again.
    #[serde(with = "By::<Duty>")]
    rests: [u64; Duty::ALL.len()],
    /// What is left alone, and until which tick.
    let_be: Vec<(Matter, u64)>,
    /// Whether the keeper was mayor yesterday.
    was_mayor: bool,
    /// The player's, so it stays when the keeper goes.
    aim: Option<Aim>,
    /// Days the keeper has looked after some page, up to [`TAUGHT_DAYS`].
    taught: u64,
    /// The one of the candidates whom the last keeper taught.
    pupil: Option<u32>,
    /// How many have kept the hall in a row, each taught by the one before.
    line: u32,
    /// Days that other towns have been looked after from here, up to [`super::governor::WING_DAYS`].
    pub(super) governed: u32,
    pub(super) was_governor: bool,
    pub(super) works: Works,
}

impl Hall {
    /// What the keeper meant to do goes by plots, and those have changed.
    pub(super) fn forget_plans(&mut self) {
        self.plans = [None; Duty::ALL.len()];
    }

    fn new(candidates: Vec<Person>, since: u64) -> Self {
        Self {
            keeper: None,
            candidates,
            since,
            kept: [false; Duty::ALL.len()],
            rooms: [0; Duty::ALL.len()],
            plans: [None; Duty::ALL.len()],
            rests: [0; Duty::ALL.len()],
            let_be: Vec::new(),
            was_mayor: false,
            aim: None,
            taught: 0,
            pupil: None,
            line: 0,
            governed: 0,
            was_governor: false,
            works: Works::default(),
        }
    }

    /// What the player would have whoever keeps the hall work towards.
    #[must_use]
    pub const fn aim(&self) -> Option<Aim> {
        self.aim
    }

    #[must_use]
    pub const fn keeper(&self) -> Option<&Person> {
        self.keeper.as_ref()
    }

    /// Those who have come forward, while nobody has been chosen.
    #[must_use]
    pub fn candidates(&self) -> &[Person] {
        &self.candidates
    }

    /// The name of the candidate whom the last keeper taught.
    #[must_use]
    pub const fn pupil(&self) -> Option<u32> {
        self.pupil
    }

    /// Whether the keeper has been there for long enough to have a pupil.
    #[must_use]
    pub const fn has_taught(&self) -> bool {
        self.taught >= TAUGHT_DAYS
    }

    /// How many have kept the hall in a row, each taught by the one before. Zero if nobody does.
    #[must_use]
    pub const fn line(&self) -> u32 {
        if self.keeper.is_some() { self.line } else { 0 }
    }

    /// Whether the keeper has a page, and not the player.
    #[must_use]
    pub const fn keeps(&self, duty: Duty) -> bool {
        self.kept[duty as usize]
    }

    /// What the keeper means to do next on a page.
    #[must_use]
    pub const fn plan(&self, duty: Duty) -> Option<&Plan> {
        self.plans[duty as usize].as_ref()
    }

    /// How far the room for a page has come.
    #[must_use]
    pub fn room(&self, duty: Duty) -> Permille {
        Permille::ratio(self.rooms[duty as usize], ROOM_DAYS)
    }

    /// How far it is from a hall to a town hall.
    #[must_use]
    pub fn grown(&self) -> Permille {
        let all = ROOM_DAYS * u32::try_from(self.rooms.len()).unwrap_or(1);
        Permille::ratio(self.rooms.iter().sum(), all)
    }

    #[must_use]
    pub fn is_town_hall(&self) -> bool {
        self.rooms.iter().all(|days| *days >= ROOM_DAYS)
    }

    /// The keeper's, if there is one.
    #[must_use]
    pub fn title(&self) -> Option<Title> {
        self.keeper.map(|_| {
            if self.is_town_hall() && self.kept.iter().all(|k| *k) {
                Title::Mayor
            } else if self.kept.contains(&true) {
                Title::Steward
            } else {
                Title::Keeper
            }
        })
    }

    pub(super) fn means_to_build(&self, what: BuildingKind) -> bool {
        let plan = self.plan(Duty::Building).map(|p| p.order);
        matches!(plan, Some(Order::Build { kind, .. }) if kind == what)
    }

    pub(super) fn may(&self, about: Matter) -> bool {
        self.let_be.iter().all(|(m, _)| *m != about)
    }

    fn leave_alone(&mut self, about: Matter, until: u64) {
        self.let_be.retain(|(m, _)| *m != about);
        self.let_be.push((about, until));
        let plan = &mut self.plans[about.duty() as usize];
        if plan.is_some_and(|p| p.order.about() == about) {
            *plan = None;
        }
    }

    pub(super) fn mean_to(&mut self, duty: Duty, order: Order, why: Why, now: u64) {
        let due = now + NOTICE_DAYS;
        self.plans[duty as usize] = Some(Plan { order, why, due });
    }

    /// The plan for a page is done with, whether it came to anything or not.
    pub(super) fn is_done(&mut self, duty: Duty, now: u64, pace: Pace) {
        let rests = match pace {
            Pace::Slow => DRAGS_DAYS,
            Pace::Usual if self.room(duty) < Permille::ONE => RESTS_DAYS,
            Pace::Usual | Pace::Quick => RESTS_DAYS_IN_ROOM,
        };
        self.plans[duty as usize] = None;
        self.rests[duty as usize] = now + rests;
    }

    /// Whether the keeper should think of something to do on a page.
    pub(super) const fn is_ready(&self, duty: Duty, now: u64) -> bool {
        let k = duty as usize;
        self.keeper.is_some() && self.kept[k] && self.plans[k].is_none() && self.rests[k] <= now
    }

    /// Somebody has it who looks after every page from the start.
    fn take(&mut self, who: Person, aim: Option<Aim>) {
        self.keeper = Some(who);
        self.candidates.clear();
        (self.line, self.pupil) = (1, None);
        self.kept = [true; Duty::ALL.len()];
        self.aim = aim;
    }

    fn vacate(&mut self) {
        self.keeper = None;
        (self.taught, self.pupil) = (0, None);
        self.was_mayor = false;
        self.kept = [false; Duty::ALL.len()];
        self.plans = [None; Duty::ALL.len()];
        self.let_be.clear();
    }
}

impl Town {
    /// The village's hall, once it is finished.
    #[must_use]
    pub fn hall(&self) -> Option<&Hall> {
        self.halls.iter().next().map(|(_, h)| h)
    }

    pub(super) fn hall_mut(&mut self) -> Option<&mut Hall> {
        self.halls.iter_mut().next().map(|(_, h)| h)
    }

    /// Whoever keeps the village's hall.
    #[must_use]
    pub fn keeper(&self) -> Option<&Person> {
        self.hall().and_then(Hall::keeper)
    }

    pub(super) fn appoint(&mut self, name: u32) -> Result<(), CommandError> {
        let h = self.hall_mut().ok_or(CommandError::NoHall)?;
        let all = &h.candidates;
        let chosen = all.iter().find(|p| p.name == name).copied();
        h.keeper = Some(chosen.ok_or(CommandError::NotStanding)?);
        h.candidates.clear();
        let is_pupil = h.pupil.take() == Some(name);
        h.line = if is_pupil { h.line + 1 } else { 1 };
        Ok(())
    }

    /// Puts the keeper out of the hall. Every page is the player's again, and others come forward,
    /// one of them their pupil if they were there for long enough.
    pub(super) fn dismiss(&mut self) -> Result<(), CommandError> {
        let was = *self.keeper().ok_or(CommandError::NoKeeper)?;
        let mut all = self.come_forward(&[was.name]);
        let tick = self.tick;
        if let Some(h) = self.hall_mut() {
            let pupil = all.last_mut().filter(|_| h.has_taught());
            h.vacate();
            if let Some(p) = pupil {
                if !p.is(was.traits[0]) {
                    p.traits[1] = was.traits[0];
                }
                h.pupil = Some(p.name);
            }
            (h.candidates, h.since) = (all, tick);
        }
        Ok(())
    }

    pub(super) fn hand_over(&mut self, duty: Duty, on: bool) -> Result<(), CommandError> {
        let tick = self.tick;
        let h = self.hall_mut().ok_or(CommandError::NoHall)?;
        if h.keeper.is_none() {
            return Err(CommandError::NoKeeper);
        }
        let k = duty as usize;
        if h.kept[k] != on {
            h.kept[k] = on;
            h.plans[k] = None;
            h.rests[k] = tick;
            h.let_be.retain(|(m, _)| m.duty() != duty);
        }
        Ok(())
    }

    /// Strikes out what the keeper means to do on a page.
    pub(super) fn strike(&mut self, duty: Duty) -> Result<(), CommandError> {
        let until = self.tick + LET_BE_DAYS;
        let h = self.hall_mut().ok_or(CommandError::NoHall)?;
        let plan = h.plan(duty).ok_or(CommandError::NothingPlanned)?;
        h.leave_alone(plan.order.about(), until);
        Ok(())
    }

    /// The player ended a route of the keeper's: they let that good be for a while.
    pub(super) fn lets_be_sent(&mut self, good: Good) {
        let until = self.tick + LET_BE_DAYS;
        if let Some(h) = self.hall_mut() {
            h.leave_alone(Matter::Sending(good), until);
        }
    }

    /// The keeper thinks again about every page they have.
    pub(super) fn guide(&mut self, aim: Option<Aim>) -> Result<(), CommandError> {
        let tick = self.tick;
        let h = self.hall_mut().ok_or(CommandError::NoHall)?;
        if h.keeper.is_none() {
            return Err(CommandError::NoKeeper);
        }
        if h.aim != aim {
            h.aim = aim;
            h.plans = [None; Duty::ALL.len()];
            h.rests = [tick; Duty::ALL.len()];
        }
        Ok(())
    }

    /// After the player has given an order: a keeper does not undo it.
    pub(super) fn note_players_hand(&mut self, c: Command, taken_down: Option<Building>) {
        let about = match c {
            Command::SetPosts { job, .. } => Matter::Posts(job),
            Command::SetSalary { job, .. }
            | Command::SetAutoSalary { job }
            | Command::SetSubsidy { job, .. } => Matter::Pay(job),
            Command::SetTax { class, .. } => Matter::Tax(class),
            Command::Fish { .. } => Matter::Fishing,
            Command::Demolish { .. } => match taken_down {
                Some(b) => Matter::Kind(b.kind),
                None => return,
            },
            _ => return,
        };
        self.keeper_lets_be(about);
    }

    /// The keeper leaves something alone for a while, if it is theirs to see to.
    pub(super) fn keeper_lets_be(&mut self, about: Matter) {
        let until = self.tick + LET_BE_DAYS;
        if let Some(h) = self.hall_mut().filter(|h| h.keeps(about.duty())) {
            h.leave_alone(about, until);
        }
    }

    /// Some of the people who live here, each with a name and a character, but none of
    /// the names in `but`.
    pub(super) fn come_forward(&mut self, but: &[u32]) -> Vec<Person> {
        let mut left: Vec<_> = self
            .groups
            .iter()
            .map(|(_, g)| (g.kind, g.amount))
            .collect();
        let mut out: Vec<Person> = Vec::new();
        for _ in 0..CANDIDATES {
            let all = left.iter().map(|(_, n)| n).sum();
            if all == 0 {
                break;
            }
            let mut nth = self.rng.below(all);
            let from = left.iter_mut().find(|(_, n)| {
                let here = nth < *n;
                nth = nth.saturating_sub(*n);
                here
            });
            let Some((kind, n)) = from else { break };
            *n -= 1;
            let kind = *kind;
            // Each stands for something else, so that there is a choice.
            let own = Trait::of(kind.job);
            let is_new = |t: Trait| out.iter().all(|p| p.traits[0] != t);
            let new: Vec<Trait> = Trait::ALL.into_iter().filter(|t| is_new(*t)).collect();
            let first = if is_new(own) && self.rng.chance(TAKES_AFTER_JOB) {
                own
            } else {
                self.one_of(&new)
            };
            let others: Vec<Trait> = Trait::ALL.into_iter().filter(|t| *t != first).collect();
            let second = self.one_of(&others);
            let taken = |n: &u32| but.contains(n) || out.iter().any(|p| p.name == *n);
            let names: Vec<u32> = (0..NAMES).filter(|n| !taken(n)).collect();
            out.push(Person {
                name: self.one_of(&names),
                class: kind.class,
                job: kind.job,
                traits: [first, second],
            });
        }
        out
    }

    fn one_of<T: Copy>(&mut self, all: &[T]) -> T {
        let n = u32::try_from(all.len()).unwrap_or(u32::MAX);
        all[self.rng.below(n) as usize]
    }
}

/// People come forward for a hall that has nobody. A keeper does what they said they would, if it
/// can still be done, and says what comes next on each page they keep. The hall grows with it.
pub fn keep(w: &mut Town, events: &mut Vec<Event>) {
    let stands: Option<Entity> = w.finished(BuildingKind::GuildHall).next().map(|(e, _)| e);
    let Some(e) = stands else { return };
    let now = w.tick;
    let waited = |h: &Hall| h.keeper.is_none() && now >= h.since + WAITS_DAYS;
    if w.halls.get(e).is_none_or(waited) {
        let all = w.come_forward(&[]);
        if let Some(h) = w.halls.get_mut(e) {
            (h.candidates, h.since, h.pupil) = (all, now, None);
        } else {
            w.halls.insert(e, Hall::new(all, now));
            if w.leader().is_none() {
                events.push(Event::CameForward);
            }
        }
    }
    let nobody = w.population() == 0;
    if let Some((leader, aim)) = w.leader_takes_over()
        && let Some(h) = w.hall_mut()
    {
        h.take(leader, aim);
        events.push(Event::LeaderKeepsHall);
    }
    let Some(h) = w.hall_mut().filter(|h| h.keeper.is_some()) else {
        return;
    };
    if nobody {
        h.vacate();
        return;
    }
    h.let_be.retain(|(_, until)| *until > now);
    if h.kept.contains(&true) && !h.has_taught() {
        h.taught += 1;
    }
    for duty in Duty::ALL {
        let days = &mut h.rooms[duty as usize];
        if h.kept[duty as usize] && *days < ROOM_DAYS {
            *days += 1;
            if *days == ROOM_DAYS {
                events.push(Event::HallGrew { duty });
            }
        }
    }
    let is_mayor = h.title() == Some(Title::Mayor);
    if is_mayor && !h.was_mayor {
        events.push(Event::BecameMayor);
    }
    h.was_mayor = is_mayor;
    for duty in [Duty::People, Duty::Work, Duty::Building] {
        w.keep_page(duty, events);
    }
}

impl Town {
    fn keep_page(&mut self, duty: Duty, events: &mut Vec<Event>) {
        let now = self.tick;
        let Some(h) = self.hall() else { return };
        if let Some(Plan { order, why, due }) = h.plan(duty).copied() {
            if due > now {
                return;
            }
            let done = order.command().is_some_and(|c| self.carry_out(c).is_ok());
            let pace = self.pace();
            if let Some(h) = self.hall_mut() {
                h.is_done(duty, now, pace);
            }
            if done {
                events.push(Event::Kept { order, why });
            }
        } else if h.is_ready(duty, now)
            && let Some((order, why)) = self.next_for(duty)
            && let Some(h) = self.hall_mut()
        {
            h.mean_to(duty, order, why, now);
        }
    }
}

impl StateHash for Person {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u32(self.name);
        h.write_u8(self.class as u8);
        h.write_u8(self.job.map_or(0, |j| j as u8 + 1));
        for t in self.traits {
            h.write_u8(t as u8);
        }
    }
}

impl StateHash for Order {
    fn hash_into(&self, h: &mut Fnv) {
        let (tag, what, a, b) = match *self {
            Self::Build { plot, kind } => (0, kind as u8, plot.0, 0),
            Self::Posts { job, count } => (1, job as u8, count, 0),
            Self::Tax { class, rate } => (2, class as u8, u32::from(rate.get()), 0),
            Self::Subsidise { job } => (3, job as u8, 0, 0),
            Self::Keep { to, good, days } => (4, good as u8, days, to as u64),
            Self::Ask { good, amount } => (5, good as u8, amount, 0),
            Self::Fish { water } => (6, 0, water.0, 0),
        };
        h.write_u8(tag);
        h.write_u8(what);
        h.write_u32(a);
        h.write_u64(b);
    }
}

impl StateHash for Plan {
    fn hash_into(&self, h: &mut Fnv) {
        self.order.hash_into(h);
        h.write_u64(self.due);
        if let Why::Decreed(d) = self.why {
            d.hash_into(h);
        }
        let (tag, what) = match self.why {
            Why::Lack(n) => (0, n as u8),
            Why::Short(g) => (1, g as u8),
            Why::Plenty(g) => (2, g as u8),
            Why::Habit(t) => (3, t as u8),
            Why::Room => (4, 0),
            Why::Rising => (5, 0),
            Why::Places(j) => (6, j as u8),
            Why::NoTakers(j) => (7, j as u8),
            Why::Sites => (8, 0),
            Why::NoPlots => (9, 0),
            Why::Money => (10, 0),
            Why::Overhunted => (11, 0),
            Why::Usual => (12, 0),
            Why::ShortThere(g) => (13, g as u8),
            Why::NoSchool => (14, 0),
            Why::Asked(a) => (15, a as u8),
            Why::Decreed(_) => (16, 0),
            Why::NotMadeHere(g) => (17, g as u8),
        };
        h.write_u8(tag);
        h.write_u8(what);
    }
}

impl StateHash for Hall {
    fn hash_into(&self, h: &mut Fnv) {
        self.keeper.hash_into(h);
        self.candidates.hash_into(h);
        h.write_u64(self.since);
        for k in 0..Duty::ALL.len() {
            self.kept[k].hash_into(h);
            h.write_u32(self.rooms[k]);
            self.plans[k].hash_into(h);
            h.write_u64(self.rests[k]);
        }
        h.write_u64(self.let_be.len() as u64);
        for (m, until) in &self.let_be {
            let (tag, what) = match *m {
                Matter::Kind(k) => (0, k as u8),
                Matter::Posts(j) => (1, j as u8),
                Matter::Pay(j) => (2, j as u8),
                Matter::Tax(c) => (3, c as u8),
                Matter::Sending(g) => (4, g as u8),
                Matter::Asking(g) => (5, g as u8),
                Matter::Fishing => (6, 0),
            };
            h.write_u8(tag);
            h.write_u8(what);
            h.write_u64(*until);
        }
        self.was_mayor.hash_into(h);
        h.write_u8(self.aim.map_or(0, |a| a as u8 + 1));
        h.write_u64(self.taught);
        self.pupil.hash_into(h);
        h.write_u32(self.line);
        h.write_u32(self.governed);
        self.was_governor.hash_into(h);
        for n in self.works.code() {
            h.write_u32(n);
        }
    }
}

#[cfg(test)]
pub(in crate::town) mod tests;
