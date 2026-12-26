//! The guild hall in the ledger: who comes forward to keep it, what they look after, and what they
//! mean to do next. The rules are in `sim::town::hall`; here are the names and the words.

use eframe::egui::{Button, Rect, Ui, vec2};
use sim::town::hall::{Aim, Duty, LET_BE_DAYS, NAMES as PEOPLE, Order, Person, ROOM_DAYS, Title, Trait, Why};

use super::decrees::decree_name;
use super::ledger::{many, plaque};
use super::*;
use crate::style::{Icon, Part};

/// The names there are in the village, by the number that the rules know them by.
const CALLED: [&str; PEOPLE as usize] = [
    "Aldith", "Bram", "Cecily", "Dunstan", "Edith", "Fulke", "Gunnora", "Hob", "Isolde", "Jankin", "Kester", "Linnet", "Mabel", "Noll", "Osric", "Petronel", "Quentin", "Rowena", "Sabin", "Tibb", "Ursel", "Wat", "Ysolt", "Avice", "Benet",
    "Clemence", "Diggory", "Emmot", "Godwin", "Hawise", "Ivo", "Joan",
];

pub(super) fn called(p: &Person) -> &'static str {
    CALLED[p.name as usize % CALLED.len()]
}

pub(super) fn title_name(t: Title) -> &'static str {
    match t {
        Title::Keeper => "Keeper",
        Title::Steward => "Steward",
        Title::Mayor => "Mayor",
        Title::Governor => "Governor",
    }
}

pub(super) fn trait_name(t: Trait) -> &'static str {
    match t {
        Trait::Thrifty => "Thrifty",
        Trait::Mason => "Stone-minded",
        Trait::Devout => "Devout",
        Trait::Trader => "Fond of trade",
        Trait::Woods => "At home in the woods",
        Trait::Restless => "Restless",
        Trait::OpenHanded => "Open-handed",
    }
}

/// What they do because of it.
fn trait_hint(t: Trait) -> &'static str {
    match t {
        Trait::Thrifty => "puts more by, asks for more tax, and leaves luxuries for later",
        Trait::Mason => "opens a quarry early, and makes townhouses as soon as may be",
        Trait::Devout => "wants church and school before trade",
        Trait::Trader => "wants a trading post and workshops first, and puts little by",
        Trait::Woods => "fells and hunts lightly, and spares the fields",
        Trait::Restless => "builds more houses, and more at once",
        Trait::OpenHanded => "asks for hardly any tax, and wants an alehouse early",
    }
}

/// What an aim is called, and in a few words what it comes to.
pub(super) fn aim_looks(a: Aim) -> (Icon, &'static str, &'static str) {
    match a {
        Aim::People => (Icon::Shelter, "More people", "houses before all else"),
        Aim::Goods => (Icon::Crafts, "More goods", "more hands, tools and crafts"),
        Aim::Money => (Icon::Coin, "More money", "a high tax, and newcomers"),
        Aim::Happiness => (Icon::Beer, "Happier people", "what they want, and little tax"),
    }
}

fn aim_hint(a: Aim) -> &'static str {
    match a {
        Aim::People => "They keep more beds free for newcomers, and build more at once",
        Aim::Goods => "They ask more people in to work, and want a quarry, a schoolhouse, and whatever makes drinks, crafts and tools",
        Aim::Money => "They tax savings at 30% more, build houses, as everybody who moves in brings a purse, and keep few builders. People will have less to spend",
        Aim::Happiness => "They see to company, varied food, drinks and crafts first, and tax savings at 1%. The village grows no faster for it, and there is less in the treasury",
    }
}

/// Why they do something that only somebody like them would.
fn habit(t: Trait) -> &'static str {
    match t {
        Trait::Thrifty => "They like to have some put by",
        Trait::Mason => "They would rather build in stone",
        Trait::Devout => "They put church and school first",
        Trait::Trader => "They see a living in trade",
        Trait::Woods => "They want to spare the woods",
        Trait::Restless => "They cannot wait for the place to grow",
        Trait::OpenHanded => "They like people to have a good time",
    }
}

const fn page_of(d: Duty) -> Page {
    match d {
        Duty::People => Page::People,
        Duty::Work => Page::Work,
        Duty::Building => Page::Building,
        Duty::Merchants => Page::Merchants,
    }
}

pub(super) fn duty_name(d: Duty) -> &'static str {
    match d {
        Duty::People => "taxes and teaching",
        Duty::Work => "work",
        Duty::Building => "building",
        Duty::Merchants => "what is sent and asked for",
    }
}

/// The reason, as a sentence without its full stop.
fn because(why: Why) -> String {
    let good = |g| good_name(g).to_lowercase();
    let job = |j| job_name(j).to_lowercase();
    match why {
        Why::Lack(n) => format!("People go short of {}", need_name(n).to_lowercase()),
        Why::Short(g) => format!("There may soon be too little {}", good(g)),
        Why::Plenty(g) => format!("There is far more {} than anybody needs", good(g)),
        Why::Habit(t) => habit(t).into(),
        Why::Asked(a) => format!("You asked for {}", aim_looks(a).1.to_lowercase()),
        Why::Decreed(d) => format!("You decreed it: {}", lower_first(&decree_name(d))),
        Why::Room => "Newcomers would have nowhere to live".into(),
        Why::Rising => "There are peasants ready to become townsfolk".into(),
        Why::Places(j) => format!("There is room for more {}", job(j)),
        Why::NoTakers(j) => format!("Nobody takes the posts for {}", job(j)),
        Why::Sites => "There is too much to build for those who build".into(),
        Why::NoPlots => "There are no plots left".into(),
        Why::NoSchool => "Few can learn to read without one".into(),
        Why::Money => "The treasury is running low".into(),
        Why::Overhunted => "The game would be hunted out".into(),
        Why::Usual => "It is what is usual".into(),
        Why::ShortThere(g) => format!("They have too little {} there", good(g)),
        Why::NotMadeHere(g) => format!("Nobody here makes {}", good(g)),
    }
}

/// What the player did on the page.
enum Did {
    Order(Command),
    Open(Page),
}

impl TownPlay {
    /// A hall that has grown up is called a town hall.
    pub(super) fn standing_name(&self, k: BuildingKind) -> &'static str {
        let grown = k == BuildingKind::GuildHall && self.town().hall().is_some_and(Hall::is_town_hall);
        if grown { "Town hall" } else { building_name(k) }
    }

    pub(super) fn keepers_name(&self, village: usize) -> &'static str {
        let t = &self.county.towns[village];
        t.keeper().or(t.leader()).map_or("Nobody", called)
    }

    /// What an order is, as one gives it.
    pub(super) fn told(&self, order: Order) -> String {
        match order {
            Order::Build { kind, .. } => match kind {
                BuildingKind::Urban => "Urbanise a field".into(),
                BuildingKind::Townhouse => "Turn a house into a townhouse".into(),
                BuildingKind::IronMine | BuildingKind::Orchard | BuildingKind::AnimalFarm | BuildingKind::Alehouse => format!("Build an {}", building_name(kind).to_lowercase()),
                _ => format!("Build a {}", building_name(kind).to_lowercase()),
            },
            Order::Posts { job, count: 0 } => format!("Have no {}", job_name(job).to_lowercase()),
            Order::Posts { job, count } => format!("{} for {}", many(count, "post", "posts"), job_name(job).to_lowercase()),
            Order::Tax { class, rate } => format!("Tax the savings of {} at {}%", class_name(class).to_lowercase(), rate.get() / 10),
            Order::Subsidise { job } => format!("Subsidise {}", job_name(job).to_lowercase()),
            Order::Fish { .. } => "Send the boats out to fish the nearest water".into(),
            Order::Keep { to, good, .. } => format!("Keep {} stocked with {}", self.villages[to].name, good_name(good).to_lowercase()),
            Order::Ask { good, amount } => format!("Ask for {amount} {}", good_name(good).to_lowercase()),
        }
    }

    pub(super) fn what_was_done(&self, village: usize, order: Order, why: Why) -> String {
        format!("{}: {}. {}", self.keepers_name(village), self.told(order), because(why))
    }

    /// Over a page that can be handed over: who looks after it, and what they mean to do.
    pub(super) fn keepers_strip(&mut self, ui: &mut Ui, pen: Pen, page: Page) {
        let Some(duty) = Duty::ALL.into_iter().find(|d| page_of(*d) == page).filter(|_| self.is_ours()) else { return };
        let Some((h, who)) = self.town().hall().and_then(|h| Some((h, h.keeper()?))) else { return };
        let p = pen.p;
        let on = h.keeps(duty);
        let name = called(who);
        let mut order = None;
        let mut row = pen.bare_row(ui, 42.0);
        let end = row.width();
        row.icon(0.0, Icon::Hall);
        let text = if on { format!("{name} looks after {}", part_of(duty)) } else { format!("You look after {}", part_of(duty)) };
        row.left(41.0, text, Face::Text, 18.0, p.ink)
            .on_hover_text(format!("What you change yourself is left alone for {LET_BE_DAYS} days"));
        let button = if on { "Take it back".to_string() } else { format!("Hand to {name}") };
        if row.put(end - 130.0, vec2(130.0, 30.0), Button::new(pen.rich(button, Face::Text, 17.0))).clicked() {
            order = Some(Command::HandOver { duty, on: !on });
        }
        if on && self.next_up(ui, pen, duty) {
            order = Some(Command::Strike { duty });
        }
        pen.space(ui, 6.0);
        if let Some(c) = order {
            self.order(c);
        }
    }

    /// What the keeper means to do next on a page. True if the player struck it out.
    fn next_up(&self, ui: &mut Ui, pen: Pen, duty: Duty) -> bool {
        let p = pen.p;
        let t = self.town();
        let Some(plan) = t.hall().and_then(|h| h.plan(duty)) else {
            pen.words(ui, "Nothing in mind just now.", Face::Italic, 17.0, p.dim);
            return false;
        };
        let days = u32::try_from(plan.due.saturating_sub(t.tick)).unwrap_or(0);
        let when = if days == 0 { "Today".into() } else { format!("In {}", many(days, "day", "days")) };
        let mut row = pen.bare_row(ui, 46.0);
        let end = row.width();
        let painter = row.ui.painter().clone();
        let (left, high) = (row.at(0.0).x, row.rect.top());
        let line = |y: f32, text: String, face, size, colour| pen.text(&painter, egui::pos2(left, high + y * pen.k), egui::Align2::LEFT_CENTER, text, face, size, colour);
        line(14.0, format!("{when}: {}", lower_first(&self.told(plan.order))), Face::Bold, 18.0, p.ink);
        line(34.0, format!("{}.", because(plan.why)), Face::Italic, 16.0, p.dim);
        let hint = format!("Strikes it out. They leave it alone for {LET_BE_DAYS} days");
        row.put(end - 84.0, vec2(84.0, 30.0), Button::new(pen.rich("Not this", Face::Text, 17.0))).on_hover_text(hint).clicked()
    }

    pub(super) fn hall_page(&mut self, ui: &mut Ui, pen: Pen) {
        let Some(h) = self.town().hall() else { return };
        let did = match h.keeper() {
            None => self.candidates(ui, pen, h),
            Some(who) => self.kept_hall(ui, pen, h, who),
        };
        match did {
            Some(Did::Order(c)) => self.order(c),
            Some(Did::Open(page)) => self.open_page(page),
            None => {}
        }
    }

    fn candidates(&self, ui: &mut Ui, pen: Pen, h: &Hall) -> Option<Did> {
        let p = pen.p;
        let mut did = None;
        pen.band(ui, "Who shall keep the hall?", Part::Hall);
        pen.words(ui, "They look after the pages you hand them, each in their own way. You can take any back whenever you like.", Face::Text, 18.0, p.ink);
        pen.space(ui, 6.0);
        for who in h.candidates() {
            if person(ui, pen, who, called(who), "Choose") {
                did = Some(Did::Order(Command::Appoint { name: who.name }));
            }
            if h.pupil() == Some(who.name) {
                pen.words(ui, "The last keeper taught them.", Face::Italic, 17.0, p.dim);
                pen.space(ui, 6.0);
            }
        }
        if h.candidates().is_empty() {
            pen.words(ui, "Nobody lives here to keep it.", Face::Text, 18.0, p.ink);
        } else {
            pen.words(ui, "If you choose nobody, others come forward in time.", Face::Italic, 17.0, p.dim);
        }
        did
    }

    fn kept_hall(&self, ui: &mut Ui, pen: Pen, h: &Hall, who: &Person) -> Option<Did> {
        let p = pen.p;
        if self.town().party().is_some() {
            pen.band(ui, "Settlers", Part::Building);
        }
        let mut did = self.settlers_on_page(ui, pen, self.here).map(Did::Order);
        let title = self.title_of(self.here).map_or("", title_name);
        pen.band(ui, "Who keeps the hall", Part::Hall);
        if person(ui, pen, who, &format!("{title} {}", called(who)), "Let them go") {
            did = Some(Did::Order(Command::Dismiss));
        }
        let taught = if h.has_taught() { "They have a pupil, who stands for the hall when they go." } else { "They take a pupil once they have looked after a page for three years." };
        let line = if h.line() > 1 { format!("The {} in a row, each taught by the one before. {taught}", nth(h.line())) } else { taught.into() };
        pen.words(ui, line, Face::Italic, 17.0, p.dim);
        self.of_governors(ui, pen, self.here);
        pen.band(ui, "What they should work towards", Part::Hall)
            .on_hover_text("It counts on every page they look after, along with what they are like. People are kept warm and fed first");
        pen.space(ui, 4.0);
        for pair in Aim::ALL.chunks(2) {
            let mut row = pen.bare_row(ui, 56.0);
            let half = (row.width() - 10.0) / 2.0;
            for (n, aim) in pair.iter().enumerate() {
                let (icon, name, under) = aim_looks(*aim);
                let on = h.aim() == Some(*aim);
                let button = |ui: &mut Ui| plaque(ui, pen, icon, name, under, None, on);
                if row.put(n as f32 * (half + 10.0), vec2(half, 50.0), button).on_hover_text(aim_hint(*aim)).clicked() {
                    did = Some(Did::Order(Command::Guide { aim: (!on).then_some(*aim) }));
                }
            }
        }
        let text = if h.aim().is_some() { "Click it again to leave it to them." } else { "They go by what people lack, and by what they are like." };
        pen.words(ui, text, Face::Italic, 17.0, p.dim);
        pen.space(ui, 6.0);
        pen.band(ui, "What they look after", Part::Hall)
            .on_hover_text(format!("What you change yourself on a page they look after is left alone for {LET_BE_DAYS} days"));
        for duty in Duty::ALL {
            let on = h.keeps(duty);
            let (name, icon, _) = page_of(duty).looks();
            let mut row = pen.bare_row(ui, 44.0);
            let end = row.width();
            row.icon(0.0, icon);
            if row.left(41.0, name, if on { Face::Bold } else { Face::Text }, 19.0, p.ink).on_hover_text(format!("They would see to {}", duty_name(duty))).interact(egui::Sense::click()).clicked() {
                did = Some(Did::Open(page_of(duty)));
            }
            let room = h.room(duty);
            let bar = Rect::from_min_max(row.at(186.0) - vec2(0.0, 7.0 * pen.k), row.at(end - 126.0) + vec2(0.0, 7.0 * pen.k));
            pen.bar(row.ui.painter(), bar, f32::from(room.get()) / 1000.0, Tone::Good);
            let hint = if room == Permille::ONE { "The hall has a room for it, and they get more done".to_string() } else { format!("The hall gets a room for it once they have looked after it for {ROOM_DAYS} days") };
            row.hint_at(bar).on_hover_text(hint);
            let button = Button::new(pen.rich(if on { "Take back" } else { "Hand over" }, Face::Text, 17.0));
            if row.put(end - 112.0, vec2(112.0, 30.0), button).clicked() {
                did = Some(Did::Order(Command::HandOver { duty, on: !on }));
            }
            if on && self.next_up(ui, pen, duty) {
                did = Some(Did::Order(Command::Strike { duty }));
            }
            if duty == Duty::Merchants && on && self.ours().count() < 2 {
                pen.words(ui, "They will send goods too, once you have another village.", Face::Italic, 17.0, p.dim);
            }
            pen.space(ui, 6.0);
        }
        let text = match (h.is_town_hall(), h.title()) {
            (true, Some(Title::Mayor)) => "The hall is a town hall, and they are mayor.".to_string(),
            (true, _) => "The hall is a town hall. Whoever looks after every page is its mayor.".into(),
            (false, _) => format!("The hall grows a room for each page they look after for {ROOM_DAYS} days. With all four it is a town hall, and they are mayor."),
        };
        pen.words(ui, text, Face::Italic, 17.0, p.dim);
        did
    }
}

/// Somebody with a name: what they do, what they are like, and a button. True if it was clicked.
fn person(ui: &mut Ui, pen: Pen, who: &Person, name: &str, button: &str) -> bool {
    let p = pen.p;
    let mut row = pen.bare_row(ui, 36.0);
    let end = row.width();
    let at = row.left(0.0, name, Face::Bold, 21.0, p.ink).rect;
    let does = match (who.job, who.class) {
        (Some(job), _) => job_name(job).trim_end_matches('s').to_lowercase(),
        (None, Class::Peasant) => "peasant".into(),
        (None, Class::Townsfolk) => "one of the townsfolk".into(),
    };
    row.left((at.right() - row.rect.left()) / pen.k + 8.0, does, Face::Italic, 17.0, p.dim);
    let clicked = row.put(end - 112.0, vec2(112.0, 30.0), Button::new(pen.rich(button, Face::Text, 17.0))).clicked();
    for t in who.traits {
        pen.words(ui, format!("{}: {}.", trait_name(t), trait_hint(t)), Face::Text, 17.0, p.ink);
    }
    pen.space(ui, 12.0);
    clicked
}

fn nth(n: u32) -> String {
    match n {
        2 => "second".into(),
        3 => "third".into(),
        n => format!("number {n}"),
    }
}

/// What of a page it is that can be handed over.
fn part_of(d: Duty) -> &'static str {
    match d {
        Duty::People => "taxes and teaching",
        Duty::Work => "the posts",
        Duty::Building => "what is built",
        Duty::Merchants => "what is sent and asked for",
    }
}

pub(super) fn lower_first(text: &str) -> String {
    let mut all = text.chars();
    all.next().map_or(String::new(), |c| c.to_lowercase().chain(all).collect())
}
