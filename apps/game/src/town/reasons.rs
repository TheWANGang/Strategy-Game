//! Why something cannot be built now, and what would help. The rules are the sim's
//! (`Town::can_build`, `County::can_found`); this only puts into words what they refuse.

use super::*;

/// One thing in the way of a building.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Reason {
    /// For its button, so no longer than about 28 letters.
    pub short: String,
    pub full: String,
    /// What would help, if anything is known to.
    pub fix: String,
}

impl Reason {
    fn new(short: impl Into<String>, full: impl Into<String>, fix: impl Into<String>) -> Self {
        Self { short: short.into(), full: full.into(), fix: fix.into() }
    }
}

impl TownPlay {
    /// All that keeps the tool in hand from being used anywhere here.
    pub(super) fn in_the_way(&self, tool: Tool) -> Vec<Reason> {
        match tool {
            Tool::Build(kind) => self.why_not_build(kind),
            Tool::Found => self.why_not_found(),
            Tool::Demolish | Tool::Fish => Vec::new(),
        }
    }

    /// All that keeps a kind of building from being started on any plot of this village, what
    /// takes longest to put right first. Empty if there is a plot it can go on.
    pub(super) fn why_not_build(&self, kind: BuildingKind) -> Vec<Reason> {
        let t = self.town();
        if let Some(r) = kind.needs().filter(|r| !t.has(*r)) {
            let short = format!("No {} in this parcel", if r == Resource::Hunt { "game" } else { resource_name(r) });
            return vec![Reason::new(short, refusal(CommandError::NoResource(r), t), "Another parcel may have it: found a village there")];
        }
        if kind.is_only_one() && t.buildings.iter().any(|(_, b)| b.kind == kind) {
            let name = building_name(kind).to_lowercase();
            return vec![Reason::new("There is one already", refusal(CommandError::OnlyOne(kind), t), format!("The {name} that stands is all it takes"))];
        }
        let mut out = Vec::new();
        if kind == BuildingKind::Townhouse {
            out.extend(self.why_no_house());
            out.extend(self.why_nobody_rises());
        } else if t.stage() < kind.stage() {
            let begun = t.buildings.iter().any(|(_, b)| b.kind == BuildingKind::Townhouse);
            let fix = if begun {
                "They come when a happy peasant who can read has a bed in the finished townhouse"
            } else {
                "Turn a house into a townhouse first"
            };
            out.push(Reason::new("Needs townsfolk", "It takes townsfolk, and you have none yet", fix));
        } else {
            out.extend(self.why_no_plot(kind));
        }
        for (good, needs) in [(Good::Wood, kind.wood()), (Good::Stone, kind.stone())] {
            out.extend(self.why_too_little(good, needs));
        }
        out
    }

    /// All that keeps a village from being founded from this one.
    fn why_not_found(&self) -> Vec<Reason> {
        if self.is_shared() {
            let full = "Nobody can found villages yet while you play together";
            return vec![Reason::new("Not while playing together", full, "Stop playing together first, under Settings")];
        }
        let t = self.town();
        let mut out = Vec::new();
        let idle = t.idle();
        if idle < FIRST_PEOPLE {
            let short = format!("Needs {} more idle people", FIRST_PEOPLE - idle);
            let full = format!("{FIRST_PEOPLE} idle people go there, and there {} {idle}", is(idle));
            out.push(Reason::new(short, full, "Ask for fewer posts under Goods & Work, or wait for people to move in"));
        } else if t.population() == FIRST_PEOPLE {
            out.push(Reason::new("Nobody would be left here", "Everybody would go, and somebody has to stay", "Wait for one more person to move in"));
        }
        for (good, needs) in FOUNDING_GOODS {
            out.extend(self.why_too_little(good, needs));
        }
        out
    }

    fn why_too_little(&self, good: Good, needs: u32) -> Option<Reason> {
        let has = self.town().stock().get(good);
        let short = needs.checked_sub(has).filter(|n| *n > 0)?;
        let name = good_name(good).to_lowercase();
        let full = format!("It takes {needs} {name} and there is {has}: {short} more needed");
        Some(Reason::new(format!("Needs {short} more {name}"), full, self.where_from(good, short)))
    }

    /// How the village could come by `short` more of a good.
    fn where_from(&self, good: Good, short: u32) -> String {
        let t = self.town();
        let name = good_name(good).to_lowercase();
        let coming: u32 = self.county.shipments().iter().filter(|s| s.to == self.here && s.good == good).map(|s| s.amount).sum();
        let waits: u32 = self.county.waiting().iter().filter(|l| l.to == self.here && l.good == good).map(|l| l.amount).sum();
        let coming = coming + waits;
        if coming >= short {
            return format!("{coming} {name} {} on the way here", is(coming));
        }
        let rich = |k: &usize| *k != self.here && self.county.is_players(*k) && self.county.towns[*k].stock().get(good) >= short;
        let sender = (0..self.villages.len()).filter(rich).max_by_key(|k| self.county.trades(*k));
        let sent = sender.map(|k| {
            let from = &self.villages[k].name;
            if self.county.trades(k) { format!("{from} has enough to send, under Merchants there") } else { format!("{from} has enough, and could send it with a trading post") }
        });
        let Some((kind, job)) = BuildingKind::ALL.into_iter().find(|k| k.makes() == Some(good)).and_then(|k| k.places().map(|(job, _)| (k, job))) else {
            return sent.unwrap_or_default();
        };
        let (place, who) = (building_name(kind).to_lowercase(), job_name(job).to_lowercase());
        if let Some(r) = kind.needs().filter(|r| !t.has(*r)) {
            let other = format!("This parcel has no {}. Merchants may bring some, or a village in a parcel that has it could send it", resource_name(r));
            return sent.unwrap_or(other);
        }
        let places = t.places(job).unwrap_or(0);
        let here = if places == 0 {
            let begun = t.buildings.iter().any(|(_, b)| b.kind == kind);
            if begun { format!("The {place} going up will make some, once it has {who}") } else { format!("Build a {place} to make some") }
        } else if t.posts(job) < places {
            format!("Ask for more {who} under Goods & Work: {} of {places} places {} used", t.posts(job), is(t.posts(job)))
        } else if t.workers(job) < places {
            format!("Too few people work as {who}: pay them more under Goods & Work")
        } else {
            format!("The {who} make {} a day. Wait, or build another {place}", t.makes(job))
        };
        sent.map_or(here.clone(), |sent| format!("{here}. {sent}"))
    }

    fn why_no_plot(&self, kind: BuildingKind) -> Option<Reason> {
        let t = self.town();
        // What is paid is looked at last, so a plot refused for that is one it could go on.
        let fits = |p: &Plot| matches!(t.can_build(p.id(), kind), Ok(_) | Err(CommandError::NotEnoughWood { .. } | CommandError::NotEnoughStone { .. }));
        if self.plots().iter().any(fits) {
            return None;
        }
        let taken = |p: &&Plot| t.building_on(p.id()).is_some();
        let clear = "Take a building down to free one";
        if kind.ground() == Ground::Shore {
            return Some(if self.plots().iter().any(|p| p.site.kind == SiteKind::Shore) {
                Reason::new("No free shore", "There is a dock everywhere that one can be", clear)
            } else {
                Reason::new("No water for boats", "It needs the sea, a lake or a river 20 m wide near the village, and there is none", "A village founded nearer to water may have a place for one")
            });
        }
        let mut fields = self.plots().iter().filter(|p| p.site.is_field());
        if kind.ground() == Ground::Field {
            let elsewhere = "Take down what stands on a field, or found a new village";
            return Some(if fields.clone().next().is_none() {
                Reason::new("No fields here", "It needs a field, and this village has none", "Found a new village")
            } else if fields.all(|p| taken(&p)) {
                Reason::new("No free field", "Something stands on every field", elsewhere)
            } else {
                Reason::new("No free field is big enough", "No free field has room for a lane with plots", elsewhere)
            });
        }
        let has_lane = |f: &Plot| self.plots().iter().any(|p| p.site.within == Some(f.site.parcel));
        let going_up = |p: &Plot| t.building_on(p.id()).is_some_and(|(_, b)| b.kind == BuildingKind::Urban && !b.is_finished());
        let fix = if fields.clone().any(going_up) {
            "The field being urbanised will have more once it is finished"
        } else if t.stage() >= BuildingKind::Urban.stage() && fields.any(|p| !taken(&p) && has_lane(p)) {
            "Urbanise a field for more plots, or take a building down"
        } else {
            clear
        };
        Some(Reason::new("No free plot", "Something stands on every plot by a street", fix))
    }

    fn why_no_house(&self) -> Option<Reason> {
        let t = self.town();
        if t.finished(BuildingKind::House).next().is_some() {
            return None;
        }
        let begun = t.buildings.iter().any(|(_, b)| b.kind == BuildingKind::House);
        let fix = if begun { "Wait for the house that is going up" } else { "Build a house first" };
        Some(Reason::new("Needs a finished house", "It is made out of a finished house, and there is none", fix))
    }

    /// Why there is nobody to live in a townhouse, which takes a happy peasant who can read.
    fn why_nobody_rises(&self) -> Option<Reason> {
        let t = self.town();
        if t.rising() > 0 {
            return None;
        }
        let peasants = || t.groups.iter().map(|(_, g)| g).filter(|g| g.amount > 0 && g.kind.class == Class::Peasant);
        let readers = || peasants().filter(|g| g.kind.is_educated());
        if let Some(best) = readers().max_by_key(|g| g.happiness()) {
            let n: u32 = readers().map(|g| g.amount).sum();
            let who = if n == 1 { "1 peasant here can read, but is".to_string() } else { format!("{n} peasants here can read, but even the happiest are") };
            let full = format!("{who} only {}% happy. It takes {}%", percent(best.happiness()), percent(happy_from()));
            return Some(Reason::new("Its people must be happier", full, lacks(best)));
        }
        let going_up = t.buildings.iter().any(|(_, b)| b.kind == BuildingKind::Church);
        let happiest = peasants().max_by_key(|g| g.happiness());
        let fix = if t.finished(BuildingKind::Church).next().is_none() {
            if going_up { "The church going up can teach them, once it has a priest".into() } else { "Build a church and ask for a priest, who teaches happy people to read".into() }
        } else if t.workers(Job::Priest) == 0 {
            "Ask for a priest under Goods & Work, who teaches happy people to read".into()
        } else if t.seats() == 0 {
            "The priest is still learning to read, and can then teach others".into()
        } else if t.educated() >= t.most_educated() {
            "The church teaches only one in ten, and has. More can learn when more people live here".into()
        } else {
            match happiest {
                Some(g) if g.mood() < Mood::Happy => {
                    format!("The church teaches only the happy, from {}%. The happiest are at {}%. {}", percent(happy_from()), percent(g.happiness()), lacks(g))
                }
                _ => "The church is teaching somebody now".into(),
            }
        };
        Some(Reason::new("No peasant can read", "It takes a happy peasant who can read, and no peasant here can", fix))
    }
}

/// What a group has least of, of all that they ask for.
fn lacks(g: &Group) -> String {
    let mut all: Vec<Need> = Need::ALL.into_iter().filter(|n| g.asks(*n) && g.need(*n) < happy_from()).collect();
    all.sort_by_key(|n| g.need(*n));
    let names: Vec<_> = all.iter().take(3).map(|n| need_name(*n).to_lowercase()).collect();
    match names.split_last() {
        None => String::new(),
        Some((one, [])) => format!("What they lack most is {one}"),
        Some((last, first)) => format!("What they lack most is {} and {last}", first.join(", ")),
    }
}

/// The least happiness that counts as happy.
fn happy_from() -> Permille {
    let mut all = (0..=1000).map(Permille::new);
    all.find(|h| Mood::at(*h) == Mood::Happy).unwrap_or(Permille::ONE)
}

fn percent(p: Permille) -> u16 {
    p.get() / 10
}

fn is(n: u32) -> &'static str {
    if n == 1 { "is" } else { "are" }
}
