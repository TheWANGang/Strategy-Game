//! The card of the building that was clicked on: how it is doing.
//!
//! The rules count people by job and goods by village, not by building. What is known only of all
//! buildings of a kind together is said to be so, and not shared out between them.

use super::desk::{capital, is_phone, under_clock};
use super::ledger::{beside, building_icon, card, good_icon, heading, many};
use super::*;
use crate::style::{Icon, NARROW};
use eframe::egui::{Button, Rect, vec2};
use sim::town::works::CATHEDRAL_SEATS;

const WIDE: f32 = 360.0;

enum Sign {
    Icon(Icon),
    Shield(Job),
}

struct Fact {
    sign: Sign,
    name: String,
    value: String,
    tone: Tone,
}

impl Fact {
    fn new(icon: Icon, name: impl Into<String>, value: impl Into<String>) -> Self {
        Self { sign: Sign::Icon(icon), name: name.into(), value: value.into(), tone: Tone::Plain }
    }

    fn poor_if(self, poor: bool) -> Self {
        Self { tone: if poor { Tone::Poor } else { self.tone }, ..self }
    }
}

#[derive(Default)]
struct Account {
    /// Of this building alone.
    here: Vec<Fact>,
    /// Of all of its kind.
    shared: Vec<Fact>,
    /// How many of its kind there are, finished.
    of_kind: u32,
    /// What holds it back.
    amiss: Vec<String>,
}

impl TownPlay {
    /// The building whose card is open, if it still stands.
    fn picked_building(&self) -> Option<Building> {
        self.picked.filter(|_| self.tool.is_none()).and_then(|at| Some(self.town().building_on(at)?.1))
    }

    /// Opens the card of what is under the pointer, or closes it over open ground.
    pub(super) fn pick(&mut self) {
        let under = self.hover.map(|k| self.plots()[k].id());
        self.picked = under.filter(|at| self.town().building_on(*at).is_some());
    }

    pub(super) fn building_card(&mut self, ctx: &egui::Context, pen: Pen) {
        let (Some(b), Some(at)) = (self.picked_building(), self.picked) else { return };
        // On a phone it is larger than the rest of the ledger, to be read with ease.
        let room = ctx.content_rect().size();
        let mut pen = pen;
        if room.x < NARROW {
            pen.k = pen.k.max(((room.x - 20.0) / WIDE).min(room.y / 620.0).min(0.8));
        }
        let p = pen.p;
        let about = self.account(&b, at);
        let what = building_hint(b.kind);
        let what = what.split('\n').next().unwrap_or_default();
        let over = format!("In {}", self.villages[self.here].name.trim_end_matches(NEIGHBOUR));
        let mut close = false;
        let mut order = None;
        let mut fish = false;
        let (corner, gap) = beside(ctx, 26.0);
        card(ctx, pen, "building", corner, gap, WIDE, |ui| {
            let corner = ui.max_rect().right_top();
            heading(ui, pen, &over, self.standing_name(b.kind), p.ink);
            // Below the bar along the top, and to be scrolled where that is too little.
            let most = if is_phone(ctx) { room.y - 60.0 - 130.0 * pen.k } else { room.y - (under_clock(ctx, pen.k) + 345.0) * pen.k };
            egui::ScrollArea::vertical().id_salt(at.0).max_height(most).min_scrolled_height(most).auto_shrink([false, true]).show(ui, |ui| {
                pen.space(ui, 6.0);
                pen.words(ui, format!("{what}."), Face::Text, 18.0, p.ink);
                pen.space(ui, 6.0);
                facts(ui, pen, &about.here);
                if about.of_kind > 1 && !about.shared.is_empty() {
                    pen.space(ui, 6.0);
                    pen.words(ui, format!("All {} of this kind together", about.of_kind), Face::Italic, 17.0, p.dim);
                }
                facts(ui, pen, &about.shared);
                if b.kind == BuildingKind::Dock && b.is_finished() {
                    (order, fish) = self.where_to_fish(ui, pen);
                }
                if b.beds() > 0 {
                    order = self.behind_the_house(ui, pen, at);
                }
                if !about.amiss.is_empty() {
                    pen.space(ui, 8.0);
                }
                for text in &about.amiss {
                    pen.words(ui, text, Face::Text, 18.0, p.tone(Tone::Poor));
                }
                pen.space(ui, 14.0);
            });
            // Last, as it takes the pen away from the page.
            let side = (34.0 * pen.k).max(26.0);
            let place = Rect::from_min_size(corner + vec2(-side - 5.0 * pen.k, 5.0 * pen.k), vec2(side, side));
            close = ui.put(place, Button::new(pen.rich("×", Face::Text, 24.0))).on_hover_text("Close (Esc)").clicked();
        });
        if close {
            self.picked = None;
        }
        if fish {
            self.choose_water();
        }
        if let Some(c) = order {
            self.order(c);
        }
    }

    /// Where the boats of all docks here fish. Gives an order, or whether to choose another place
    /// on the map.
    fn where_to_fish(&self, ui: &mut egui::Ui, pen: Pen) -> (Option<Command>, bool) {
        let t = self.town();
        let p = pen.p;
        pen.space(ui, 6.0);
        pen.words(ui, "Where the boats fish", Face::Bold, 19.0, p.ink);
        if t.fishing_waters().is_empty() {
            pen.words(ui, "There is no sea near enough to fish from here.", Face::Italic, 17.0, p.dim);
            return (None, false);
        }
        let now = t.fishes();
        let says = now.map_or("Nowhere: they lie idle until you send them out.".into(), |w| format!("{:.1} km off, which brings in {}% of a full catch.", f64::from(w.metres) / 1000.0, w.catch().get() / 10));
        pen.words(ui, says, Face::Text, 18.0, if now.is_some() { p.ink } else { p.tone(Tone::Poor) });
        if !self.is_ours() {
            return (None, false);
        }
        let (mut back, mut choose) = (false, false);
        let mut row = pen.row(ui, 40.0);
        let mut button = |x: f32, wide: f32, says: &str| row.put(x, vec2(wide, 30.0), Button::new(pen.rich(says, Face::Text, 17.0)).wrap_mode(egui::TextWrapMode::Extend)).clicked();
        if now.is_some() {
            choose = button(0.0, 118.0, "Fish elsewhere");
            back = button(126.0, 118.0, "Call them back");
        } else {
            choose = button(0.0, 170.0, "Choose where to fish");
        }
        (back.then_some(Command::Fish { water: None }), choose)
    }

    /// What the household does with the land it has to spare, and what it could do instead.
    fn behind_the_house(&self, ui: &mut egui::Ui, pen: Pen, plot: PlotId) -> Option<Command> {
        let p = pen.p;
        let t = self.town();
        let land = t.spare_land(plot);
        pen.space(ui, 6.0);
        pen.words(ui, "Behind the house", Face::Bold, 19.0, p.ink);
        if land < LEAST_LAND {
            pen.words(ui, format!("{land} m² to spare. A yard takes {LEAST_LAND} m², so choose a larger plot for one."), Face::Italic, 17.0, p.dim);
            return None;
        }
        let yard = t.yard_on(plot);
        let state = match yard {
            None => "The household will soon find a use for it.".into(),
            Some(Yard { kind: None, .. }) => "It is left alone.".into(),
            Some(y) if y.is_grown() => "It goes into the village's store.".into(),
            Some(Yard { kind: Some(k), days }) if k.job().is_some() => format!("The workshop is ready in {}.", many(YARD_DAYS - days, "day", "days")),
            Some(y) => format!("It gives something in {}.", many(YARD_DAYS - y.days, "day", "days")),
        };
        pen.words(ui, format!("{land} m² to spare. {state}"), Face::Italic, 17.0, p.dim);
        let mut order = None;
        // One there is too little to build with is shown, and says so when it is chosen.
        let fits = |k: &YardKind| matches!(t.can_have_yard(plot, *k), Ok(_) | Err(CommandError::NotEnoughWood { .. } | CommandError::NotEnoughStone { .. }));
        let could = YardKind::ALL.into_iter().filter(fits).map(Some);
        for kind in could.chain([None]) {
            let chosen = yard.is_some_and(|y| y.kind == kind);
            if !chosen && !self.is_ours() {
                continue;
            }
            let mut row = pen.row(ui, 38.0);
            let end = row.width();
            row.icon(0.0, kind.map_or(Icon::Shelter, |k| good_icon(k.makes())));
            let name = row.left(41.0, kind.map_or("Nothing", yard_name), if chosen { Face::Bold } else { Face::Text }, 19.0, p.ink);
            if let Some(k) = kind {
                let a_day = |n: u32| if n % 1000 == 0 { (n / 1000).to_string() } else { format!("{}.{}", n / 1000, n % 1000 / 100) };
                let grown = |n: u32| if k == YardKind::Garden { n * t.soil().grows() / 1000 } else { n };
                let made = k.job().map_or_else(|| grown(k.output(land)), |_| works_make(k));
                row.right(end - 84.0, format!("{} a day", a_day(made)), Face::Text, 18.0, p.ink);
                let good = good_name(k.makes()).to_lowercase();
                let eats = if k == YardKind::Pen { format!(", for {} grain", a_day(made * GRAIN_PER_MEAT)) } else { String::new() };
                let hint = match k.works_as().zip(k.job()) {
                    Some((of, job)) => {
                        let takes: Vec<String> = of.uses().iter().map(|(g, _)| good_name(*g).to_lowercase()).collect();
                        format!("{} {good} a day out of {}, with one of your {} at work there. It takes {WORKSHOP_COST} wood and {WORKSHOP_COST} stone to build", a_day(made), takes.join(" and "), job_name(job).to_lowercase())
                    }
                    None => format!("{} {good} a day{eats}, once it is grown and with everybody housed here", a_day(made)),
                };
                name.on_hover_text(hint);
            }
            if chosen {
                row.right(end, "Now", Face::Bold, 18.0, p.tone(Tone::Good));
            } else if row.put(end - 72.0, vec2(72.0, 30.0), Button::new(pen.rich("Choose", Face::Text, 17.0)).wrap_mode(egui::TextWrapMode::Extend)).clicked() {
                order = Some(Command::SetYard { plot, kind });
            }
        }
        if self.is_ours() && fits(&YardKind::Brewhouse) {
            pen.words(ui, format!("Workshops: {WORKSHOP_COST} wood, {WORKSHOP_COST} stone, one worker"), Face::Italic, 17.0, p.dim);
        }
        let works = yard.filter(|y| y.is_grown()).and_then(|y| y.kind);
        if let Some((job, of)) = works.and_then(|k| k.job().zip(k.works_as())) {
            let mut a = Account::default();
            self.staff(&mut a, job);
            self.output(&mut a, of, job);
            pen.space(ui, 6.0);
            pen.words(ui, format!("All {} in the village", job_name(job).to_lowercase()), Face::Italic, 17.0, p.dim);
            // Who is there, and what they make. The rest is in the ledger.
            facts(ui, pen, &a.shared.into_iter().filter(|f| matches!(f.sign, Sign::Shield(_)) || f.name.ends_with(" made")).collect::<Vec<_>>());
            for text in &a.amiss {
                pen.words(ui, text, Face::Text, 18.0, p.tone(Tone::Poor));
            }
        }
        order
    }

    fn account(&self, b: &Building, at: PlotId) -> Account {
        let t = self.town();
        let mut a = Account::default();
        if t.is_ruin(b) {
            a.amiss.push("A ruin: what it lived off is gone from this parcel. It can only be taken down".into());
            return a;
        }
        if b.beds() > 0 {
            a.here.push(Fact::new(Icon::Shelter, "Beds in the village", t.beds().to_string()));
            a.here.push(Fact::new(Icon::Community, "People to house", t.population().to_string()).poor_if(t.population() > t.beds()));
        }
        if !b.is_finished() {
            let left = b.kind.labour() - b.work;
            a.here.push(Fact::new(Icon::Hammer, "Built so far", format!("{}%", b.progress().get() / 10)));
            a.here.push(Fact::new(Icon::Hammer, "Work left for one", many(left, "day", "days")));
            a.here.push(Fact { sign: Sign::Shield(Job::Builder), ..Fact::new(Icon::Hammer, "Builders in the village", t.workers(Job::Builder).to_string()) });
            return a;
        }
        let Some((job, _)) = b.kind.places() else { return a };
        a.of_kind = t.finished(b.kind).count() as u32 + t.workshops(b.kind);
        if matches!(b.kind, BuildingKind::WoodcuttersHut | BuildingKind::HuntsmansCabin) {
            let good = t.suits(at, b.kind).get() / 10;
            a.here.push(Fact::new(building_icon(b.kind), "How good the place is", format!("{good}%")));
        }
        if b.kind == BuildingKind::Farm {
            let soil = t.soil();
            let about = Fact::new(Icon::Grain, capital(soil_name(soil)), soil_gives(soil));
            a.here.push(about.poor_if(soil == Soil::Poor));
        }
        self.staff(&mut a, job);
        self.output(&mut a, b.kind, job);
        let served = |able: u32, each_serves: u32| format!("{able} of {}", a.of_kind * each_serves);
        let service = match b.kind {
            BuildingKind::Church => Some(("Can serve", format!("{} of {}", t.seats(), a.of_kind * SEATS + if t.has_cathedral() { CATHEDRAL_SEATS } else { 0 }))),
            BuildingKind::Schoolhouse => Some(("Can serve", served(t.pupils(), PUPILS))),
            BuildingKind::Alehouse => Some(("Guests a day", format!("{} of {}", t.alehouse_guests(), t.alehouse_seats()))),
            _ => None,
        };
        if let Some((name, value)) = service {
            a.shared.push(Fact::new(building_icon(b.kind), name, value));
        }
        let workers = t.workers(job);
        if job == Job::Priest && workers > 0 && t.seats() == 0 {
            a.amiss.push("The priest is still learning to read".into());
        }
        if job == Job::Teacher && workers > 0 && t.teachers() == 0 {
            a.amiss.push("The teacher is still getting a high education".into());
        }
        if job == Job::Bartender && t.alehouse_seats() > 0 && t.alehouse_guests() == 0 {
            a.amiss.push("There is nothing to pour: it needs beer or cider in store".into());
        }
        a
    }

    /// Who works there, and for how much. A neighbour's pay is its own affair.
    fn staff(&self, a: &mut Account, job: Job) {
        let t = self.town();
        let (workers, posts, places) = (t.workers(job), t.posts(job), t.places(job).unwrap_or(0));
        let at_work = Fact::new(Icon::Community, job_name(job), format!("{workers} of {places}"));
        a.shared.push(Fact { sign: Sign::Shield(job), ..at_work }.poor_if(workers == 0));
        if self.is_ours() {
            a.shared.push(Fact::new(Icon::Coin, "Pay for each", format!("{} a day", coins(t.salary(job)))));
            if posts < places {
                a.amiss.push(format!("You pay for {} and there is room for {places}", many(posts, "post", "posts")));
            }
            if workers < posts {
                a.amiss.push(format!("Nobody has taken {} of the {}", posts - workers, many(posts, "post", "posts")));
            }
        }
        let doing = || t.groups.iter().map(|(_, g)| g).filter(|g| g.kind.job == Some(job));
        let speed: u32 = doing().map(|g| g.amount * g.speed()).sum();
        if let Some(speed) = speed.checked_div(workers) {
            a.shared.push(Fact::new(Icon::Hammer, "Speed of work", format!("{}%", speed / 10)).poor_if(speed < 1000));
            if speed < 1000 {
                a.amiss.push("Unhappy, so they work slower".into());
            }
        }
    }

    /// What it makes and takes in a day as things are, and what there is of that.
    fn output(&self, a: &mut Account, kind: BuildingKind, job: Job) {
        let t = self.town();
        let Some(good) = kind.makes() else { return };
        let lower = |g: Good| good_name(g).to_lowercase();
        let (made, most) = (t.turns_out(job), t.makes(job));
        let a_day = if made < most { format!("{made} of {most} a day") } else { format!("{made} a day") };
        a.shared.push(Fact::new(good_icon(good), format!("{} made", good_name(good)), a_day).poor_if(made < most));
        if let Some((too, n)) = kind.makes_too() {
            a.shared.push(Fact::new(good_icon(too), format!("{} made", good_name(too)), format!("{} a day", made * n / kind.output())));
        }
        for (g, n) in kind.uses() {
            a.shared.push(Fact::new(good_icon(*g), format!("{} used", good_name(*g)), format!("{} a day", (made * n).div_ceil(kind.lot()))));
        }
        if kind.takes_tools() {
            let (worn, wanted) = t.wears_out(job);
            if worn > 0 {
                a.shared.push(Fact::new(Icon::Tools, "Tools worn out", format!("{worn} of {wanted} a day")));
            }
        }
        if made < most {
            let takes: Vec<String> = kind.uses().iter().map(|(g, _)| lower(*g)).collect();
            a.amiss.push(format!("Too little {} to spare: {KEPT_DAYS} days' worth is put by for people", takes.join(" or ")));
        }
        for g in [good].into_iter().chain(kind.uses().iter().map(|u| u.0)) {
            a.shared.push(Fact::new(good_icon(g), format!("{} in the village", good_name(g)), t.stock().get(g).to_string()));
        }
        if job == Job::Hunter {
            a.shared.push(Fact::new(Icon::Hunt, "Game in the woods", t.hunt().to_string()));
            if let Some(days) = t.hunt_lasts() {
                a.amiss.push(format!("Overhunting: the game is gone in {}", many(days, "day", "days")));
            }
        }
    }
}

/// What one person makes in a day in a workshop behind a house, in thousandths.
fn works_make(k: YardKind) -> u32 {
    k.works_as().map_or(0, |of| of.output() * 1000 * WORKSHOP_PLACES / of.places().map_or(1, |(_, n)| n))
}

pub(super) fn yard_name(k: YardKind) -> &'static str {
    match k {
        YardKind::Garden => "Vegetables",
        YardKind::Pen => "Animals",
        YardKind::FruitTrees => "Fruit trees",
        YardKind::Brewhouse => "Brewhouse",
        YardKind::Smithy => "Smithy",
        YardKind::CraftShop => "Craft shop",
    }
}

fn facts(ui: &mut egui::Ui, pen: Pen, all: &[Fact]) {
    let p = pen.p;
    for f in all {
        let mut row = pen.row(ui, 38.0);
        let end = row.width();
        match f.sign {
            Sign::Icon(icon) => row.icon(0.0, icon),
            Sign::Shield(job) => {
                let mut small = pen;
                small.k *= 0.8;
                small.shield(row.ui.painter(), egui::pos2(row.rect.left(), row.rect.center().y - 16.5 * pen.k), job);
            }
        }
        row.left(41.0, &f.name, Face::Text, 19.0, p.ink);
        let face = if f.tone == Tone::Plain { Face::Text } else { Face::Bold };
        row.right(end, &f.value, face, 19.0, p.tone(f.tone));
    }
}
