//! The village demo (ADR 0032): `sim::town` played on the first settlement of the world.
//!
//! The rules live in the sim, which knows plots only by number. Here is the rest: how long a
//! day lasts, which plot of the settlement each number is, how a building looks as it goes up
//! (`ParcelState`), and the panels and clicks that turn into `Command`s.

use eframe::egui;
use glam::DVec2;
use sim::ecs::Permille;
use sim::town::{
    BEDS, Building, BuildingKind, Command, CommandError, Event, FEEDS, Good, Ground, Group, Job, LEAVES_AFTER, Mood, Need,
    PlotId, SCARCE, SEATS, Town,
};

use crate::cdlod::settlement::{ParcelState, Purpose, Site};
use crate::world::Terrain;

/// How long a day lasts at normal speed.
const DAY_S: f32 = 2.0;
const SPEEDS: [f32; 3] = [1.0, 3.0, 10.0];
/// No more days than this in one frame, however long it took.
const MOST_DAYS: u32 = 5;
const LOG_LINES: usize = 6;

const GOOD: egui::Color32 = egui::Color32::from_rgb(120, 200, 110);
/// Plots that can be built on: light, to show on grass.
const FREE: egui::Color32 = egui::Color32::from_rgb(225, 250, 170);
const FAIR: egui::Color32 = egui::Color32::from_rgb(225, 180, 80);
const POOR: egui::Color32 = egui::Color32::from_rgb(225, 95, 75);

/// What a click on a plot does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Build(BuildingKind),
    Demolish,
}

/// A plot, and how it was last shown to the renderer.
struct Plot {
    site: Site,
    shown: ParcelState,
}

impl Plot {
    fn id(&self) -> PlotId {
        PlotId(self.site.parcel as u32)
    }
}

pub struct TownPlay {
    town: Town,
    plots: Vec<Plot>,
    paused: bool,
    speed: usize,
    /// Days that have passed on the clock but not yet in the sim.
    owed: f32,
    tool: Option<Tool>,
    /// The plot under the pointer.
    hover: Option<usize>,
    /// Why the last order was refused.
    refusal: Option<String>,
    /// What has happened, the latest last.
    log: Vec<(u64, String, egui::Color32)>,
}

impl TownPlay {
    /// Founds a village on what `CdlodRenderer::clear_for_game` says can be built on. It
    /// starts paused, so there is time to look round. `trees` says how much of the land round
    /// a place is wooded, from 0 to 1 (`trees_round`).
    pub fn new(seed: u64, sites: Vec<Site>, trees: impl Fn(DVec2) -> f64) -> Self {
        // The sim has no fractions of a metre, and only distances matter to it.
        let from = sites.first().map_or(DVec2::ZERO, |s| s.middle);
        let plot = |s: &Site| {
            let at = (s.middle - from).round();
            sim::town::Plot {
                id: PlotId(s.parcel as u32),
                ground: if s.is_field { Ground::Field } else { Ground::Village },
                at: (at.x as i32, at.y as i32),
                trees: Permille::new((trees(s.middle).clamp(0.0, 1.0) * 1000.0).round() as u16),
            }
        };
        let town = Town::found(seed, sites.iter().map(plot));
        let bare = |site: Site| {
            let purpose = if site.is_field { Purpose::Farmland } else { Purpose::Residential };
            Plot { shown: ParcelState::sound(purpose, 0), site }
        };
        Self {
            town,
            plots: sites.into_iter().map(bare).collect(),
            paused: true,
            speed: 0,
            owed: 0.0,
            tool: None,
            hover: None,
            refusal: None,
            log: Vec::new(),
        }
    }

    /// Lets `dt` seconds pass.
    pub fn advance(&mut self, dt: f32) {
        if self.paused {
            return;
        }
        self.owed += dt * SPEEDS[self.speed] / DAY_S;
        for _ in 0..MOST_DAYS {
            if self.owed < 1.0 {
                break;
            }
            self.owed -= 1.0;
            for e in self.town.step(&[]) {
                self.note(e);
            }
        }
        // What could not be caught up with is let go.
        self.owed = self.owed.min(1.0);
    }

    /// The parcels that should look different from last time, for `CdlodRenderer::set_parcel`.
    pub fn changes(&mut self) -> Vec<(usize, ParcelState)> {
        let mut out = Vec::new();
        for p in &mut self.plots {
            let now = match self.town.building_on(PlotId(p.site.parcel as u32)) {
                Some((_, b)) => look(&b),
                None => ParcelState { level: 0, ..p.shown },
            };
            if now != p.shown {
                p.shown = now;
                out.push((p.site.parcel, now));
            }
        }
        out
    }

    fn note(&mut self, e: Event) {
        let (text, colour) = match e {
            Event::Finished { kind, .. } => (format!("{} finished", building_name(kind)), GOOD),
            Event::RanOut { good } => (format!("The village ran out of {}", good_name(good).to_lowercase()), POOR),
            Event::Learnt => ("Somebody learnt to read and write".to_string(), GOOD),
            Event::Arrived => ("Somebody moved in".to_string(), GOOD),
            Event::Left => ("Somebody left: life here was too hard".to_string(), POOR),
            Event::Refused { why, .. } => (refusal(why), FAIR),
        };
        self.log.push((self.town.tick, text, colour));
        if self.log.len() > LOG_LINES {
            self.log.remove(0);
        }
    }

    fn order(&mut self, c: Command) {
        self.refusal = self.town.apply(&c).err().map(refusal);
    }

    /// The pointer is over this place on the ground, or not over the world at all.
    pub fn point_at(&mut self, at: Option<DVec2>) {
        let Some(p) = at else {
            self.hover = None;
            return;
        };
        // Farmland reaches in a little under the plots beside it: where two lie over each
        // other it is the one the tool can be used on, or else the one something stands on.
        let under = (0..self.plots.len()).filter(|k| holds(&self.plots[*k].site.outline, p));
        self.hover = under.max_by_key(|k| {
            let plot = &self.plots[*k];
            let built = self.town.building_on(plot.id()).is_some();
            (self.is_usable(plot), built, !plot.site.is_field, std::cmp::Reverse(*k))
        });
    }

    /// Whether the tool in hand can be used on a plot.
    fn is_usable(&self, p: &Plot) -> bool {
        match self.tool {
            Some(Tool::Build(kind)) => self.town.can_build(p.id(), kind).is_ok(),
            Some(Tool::Demolish) => self.town.building_on(p.id()).is_some(),
            None => false,
        }
    }

    /// A click on the world: whatever the tool in hand does to the plot under the pointer.
    pub fn click(&mut self) {
        let (Some(tool), Some(at)) = (self.tool, self.hover) else { return };
        let plot = self.plots[at].id();
        self.order(match tool {
            Tool::Build(kind) => Command::Build { plot, kind },
            Tool::Demolish => Command::Demolish { plot },
        });
    }

    pub fn put_tool_away(&mut self) {
        self.tool = None;
        self.refusal = None;
    }

    pub fn keys(&mut self, i: &egui::InputState) {
        if i.key_pressed(egui::Key::Space) {
            self.paused = !self.paused;
        }
        for (n, key) in [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3].into_iter().enumerate() {
            if i.key_pressed(key) {
                (self.speed, self.paused) = (n, false);
            }
        }
        if i.key_pressed(egui::Key::Escape) {
            self.put_tool_away();
        }
    }

    /// Plots the tool in hand can be used on, names of what stands there, and what is under
    /// the pointer. `to_screen` says where a place on the ground is drawn.
    pub fn overlay(&self, painter: &egui::Painter, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        let outline = |p: &Plot| p.site.outline.iter().map(|c| to_screen(*c)).collect::<Vec<_>>();
        for (k, p) in self.plots.iter().enumerate() {
            let on = self.town.building_on(p.id()).map(|(_, b)| b);
            let usable = self.is_usable(p);
            let hovered = self.hover == Some(k);
            if usable || (hovered && (on.is_some() || self.tool.is_some())) {
                let colour = match (usable, self.tool) {
                    (true, Some(Tool::Demolish)) => POOR,
                    (true, _) => FREE,
                    (false, Some(_)) => POOR,
                    (false, None) => egui::Color32::WHITE,
                };
                let (width, fill) = if hovered { (3.0, 0.3) } else { (1.5, 0.12) };
                let stroke = egui::Stroke::new(width, colour);
                painter.add(egui::Shape::convex_polygon(outline(p), colour.gamma_multiply(fill), stroke));
            }
            // How good a place it would be, where that differs.
            if let (true, true, Some(Tool::Build(kind))) = (usable, hovered, self.tool)
                && let Some(good) = kind.makes().filter(|_| kind != BuildingKind::Farm)
            {
                let suits = self.town.suits(p.id(), kind);
                let makes = suits.of(FEEDS * good.ration());
                label(painter, to_screen(p.site.middle), format!("{makes} {} a day here", good_name(good).to_lowercase()), FREE);
            }
            if let Some(b) = on {
                let text = if b.is_finished() {
                    building_name(b.kind).to_string()
                } else {
                    format!("{} {}%", building_name(b.kind), b.progress().get() / 10)
                };
                let colour = if b.is_finished() { egui::Color32::WHITE } else { FAIR };
                label(painter, to_screen(p.site.middle), text, colour);
            }
        }
    }

    /// The village's panel. True when the player wants to end the demo.
    pub fn panel(&mut self, ui: &mut egui::Ui) -> bool {
        let mut end = false;
        ui.horizontal(|ui| {
            ui.heading(format!("Day {}", self.town.tick + 1));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                end = ui.small_button("End demo").clicked();
            });
        });
        ui.horizontal(|ui| {
            if ui.selectable_label(self.paused, "Pause").on_hover_text("Space").clicked() {
                self.paused = !self.paused;
            }
            for (k, speed) in SPEEDS.into_iter().enumerate() {
                let on = !self.paused && self.speed == k;
                if ui.selectable_label(on, format!("{speed:.0}×")).on_hover_text(format!("{}", k + 1)).clicked() {
                    (self.speed, self.paused) = (k, false);
                }
            }
        });
        ui.separator();
        if self.town.population() == 0 {
            ui.colored_label(POOR, "Everybody has left. End the demo to start again.");
        }
        self.people(ui);
        ui.separator();
        self.stock(ui);
        ui.separator();
        self.jobs(ui);
        ui.separator();
        self.buildings(ui);
        self.warnings(ui);
        if let Some(why) = &self.refusal {
            ui.colored_label(FAIR, why);
        }
        if !self.log.is_empty() {
            ui.separator();
            for (day, text, colour) in self.log.iter().rev() {
                ui.label(egui::RichText::new(format!("Day {day}: {text}")).small().color(*colour));
            }
        }
        end
    }

    fn people(&self, ui: &mut egui::Ui) {
        let t = &self.town;
        ui.label(egui::RichText::new(format!("{} peasants · {} beds", t.population(), t.beds())).strong());
        ui.label(format!("{} with a basic education", t.educated()))
            .on_hover_text("Priests need one, and teach themselves if they must. A church teaches one in ten of the happy");
        let bar = |ui: &mut egui::Ui, name: &str, v: Permille, hint: String| {
            let v = f32::from(v.get()) / 1000.0;
            let colour = if v >= 0.6 { GOOD } else if v >= 0.3 { FAIR } else { POOR };
            ui.label(name);
            ui.add(egui::ProgressBar::new(v).desired_width(150.0).desired_height(12.0).fill(colour)).on_hover_text(hint);
            ui.end_row();
        };
        egui::Grid::new("needs").num_columns(2).show(ui, |ui| {
            let mood = mood_name(Mood::at(t.happiness())).0;
            let hint = "Needs make 35% of it, wants the rest. From 50% on newcomers come if there is a free bed";
            bar(ui, "Happiness", t.happiness(), format!("{mood}. {hint}"));
            // Needs first, then wants.
            let (needs, wants): (Vec<Need>, Vec<Need>) = Need::ALL.iter().partition(|n| n.is_basic());
            for n in needs.into_iter().chain(wants) {
                let hint = match n {
                    Need::Grain => "Need. Grown by farmers; people without work gather their own",
                    Need::Wood => "Need. Cut by woodcutters; people without work gather their own",
                    Need::Meat => "Want. Brought in by hunters",
                    Need::Home => "Need. A bed in a finished house",
                    Need::Church => "Want. A seat in a church. Each priest who can read serves 25",
                    Need::Marketplace => "Want. A finished marketplace does for everybody",
                };
                let kind = if n.is_basic() { "" } else { " (want)" };
                bar(ui, &format!("{}{kind}", need_name(n)), t.need(n), hint.to_string());
            }
        });
        egui::CollapsingHeader::new(format!("Groups · {}", t.groups.len())).id_salt("groups").show(ui, |ui| {
            egui::Grid::new("groups").num_columns(3).show(ui, |ui| {
                let mut groups: Vec<&Group> = t.groups.iter().map(|(_, g)| g).collect();
                groups.sort_by_key(|g| g.kind);
                for g in groups {
                    let does = g.kind.job.map_or("Idle", job_name);
                    let reads = if g.kind.is_educated() { ", can read" } else { "" };
                    ui.label(g.amount.to_string());
                    ui.label(format!("{does}{reads}"));
                    let (name, colour) = mood_name(g.mood());
                    let slower = 100 - g.mood().speed().get() / 10;
                    ui.colored_label(colour, format!("{name} {}%", g.happiness().get() / 10))
                        .on_hover_text(if slower > 0 { format!("Works {slower}% slower") } else { "Works at full speed".into() });
                    ui.end_row();
                }
            });
        });
    }

    /// Who goes short of what they need. The bars are averages, in which the well fed hide the
    /// hungry. Shown at the bottom, so that no button moves when it comes.
    fn warnings(&self, ui: &mut egui::Ui) {
        let t = &self.town;
        for (_, g) in t.groups.iter() {
            let short = Permille::new(500);
            if !g.lacks(short) {
                continue;
            }
            let who = g.kind.job.map_or("People without work", job_name);
            let lacking = Need::ALL.iter().filter(|n| n.is_basic() && g.need(**n) < short);
            let what: Vec<String> = lacking.map(|n| need_name(*n).to_lowercase()).collect();
            let mut text = format!("{who} go short of {}", what.join(" and "));
            if g.lacks(SCARCE) {
                text += &format!(" and leave in {} days", LEAVES_AFTER.saturating_sub(g.misery));
            }
            ui.colored_label(POOR, text).on_hover_text("People without work gather their own grain and wood");
        }
    }

    fn stock(&self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Stock").strong());
        egui::Grid::new("stock").num_columns(3).show(ui, |ui| {
            for g in Good::ALL {
                let (made, used) = self.town.flow(g);
                let net = i64::from(made) - i64::from(used);
                ui.label(good_name(g));
                ui.label(self.town.stock().get(g).to_string());
                ui.colored_label(if net < 0 { POOR } else { GOOD }, format!("{net:+} a day"))
                    .on_hover_text(format!("{made} made, {used} wanted"));
                ui.end_row();
            }
        });
    }

    fn jobs(&mut self, ui: &mut egui::Ui) {
        let idle = self.town.idle();
        ui.label(egui::RichText::new(format!("Jobs · {idle} idle")).strong())
            .on_hover_text("The idle gather grain and wood, just enough for themselves. So do builders with nothing to build");
        let mut order = None;
        egui::Grid::new("jobs").num_columns(4).show(ui, |ui| {
            for job in Job::ALL {
                let (now, places) = (self.town.workers(job), self.town.places(job));
                let set = |count| Some(Command::SetWorkers { job, count });
                ui.label(job_name(job)).on_hover_text(job_hint(job));
                if ui.add_enabled(now > 0, egui::Button::new("−").min_size([22.0, 0.0].into())).clicked() {
                    order = set(now - 1);
                }
                ui.label(places.map_or(now.to_string(), |p| format!("{now} / {p}")));
                let starts_farm = job == Job::Farmer && self.town.builds_farms();
                let more = idle > 0 && (starts_farm || places.is_none_or(|p| now < p));
                let why = if idle == 0 { "Nobody is idle" } else { "No free places: build another workplace" };
                let add = ui.add_enabled(more, egui::Button::new("+").min_size([22.0, 0.0].into()));
                if add.on_disabled_hover_text(why).clicked() {
                    order = set(now + 1);
                }
                ui.end_row();
            }
        });
        let mut farms = self.town.builds_farms();
        let hint = "A farm is started by itself when you ask for more farmers than there are places";
        if ui.checkbox(&mut farms, "Start farms for new farmers").on_hover_text(hint).changed() {
            order = Some(Command::SetBuildsFarms { on: farms });
        }
        let waiting = self.town.workers(Job::Farmer).saturating_sub(self.town.places(Job::Farmer).unwrap_or(0));
        if waiting > 0 {
            ui.colored_label(FAIR, format!("Farmers still building their farm: {waiting}"));
        }
        if self.town.workers(Job::Priest) > 0 && self.town.seats() == 0 {
            ui.colored_label(FAIR, "The priest is still learning to read");
        }
        if let Some(c) = order {
            self.order(c);
        }
    }

    fn buildings(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Build").strong());
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for kind in BuildingKind::ALL {
                let tool = Tool::Build(kind);
                let b = ui.selectable_label(self.tool == Some(tool), building_name(kind));
                if b.on_hover_text(building_hint(kind)).clicked() {
                    pick = Some(tool);
                }
            }
            let b = ui.selectable_label(self.tool == Some(Tool::Demolish), "Demolish");
            if b.clicked() {
                pick = Some(Tool::Demolish);
            }
        });
        if let Some(tool) = pick {
            self.refusal = None;
            self.tool = (self.tool != Some(tool)).then_some(tool);
        }
        let small = |ui: &mut egui::Ui, text: &str| ui.label(egui::RichText::new(text).weak().small());
        match self.tool {
            Some(Tool::Build(kind)) if kind.ground() == Ground::Field => small(ui, "Click a marked field. Esc: stop"),
            Some(Tool::Build(_)) => small(ui, "Click a marked plot by a street. Esc: stop"),
            Some(Tool::Demolish) => small(ui, "Click a building to take it down. Esc: stop"),
            None => small(ui, "Pick a building, then a plot"),
        };
        small(ui, "Building graphics are placeholders");
        let sites = self.town.buildings.iter().filter(|(_, b)| !b.is_finished()).count();
        if sites > 0 && self.town.workers(Job::Builder) == 0 {
            ui.colored_label(FAIR, "Nobody is building: assign a builder");
        }
    }
}

/// How much of the land round a place is wooded: the share of the renderer's tree sites that
/// hold a tree (`tree_at` in forest_map.wgsl), averaged over the 200 m round it.
pub fn trees_round(t: &Terrain, cell_m: f64, at: DVec2) -> f64 {
    const N: i32 = 4;
    let (mut sum, mut n) = (0.0, 0.0);
    for (x, y) in (-N..=N).flat_map(|y| (-N..=N).map(move |x| (x, y))) {
        let off = DVec2::new(f64::from(x), f64::from(y)) / f64::from(N);
        if off.length_squared() > 1.0 {
            continue;
        }
        let cell = ((at + off * 200.0) / cell_m).floor();
        let canopy = t.index(cell.x as i64, cell.y as i64).map_or(0.0, |i| f64::from(t.canopy[i]) / 255.0);
        let s = ((canopy - 0.03) / (0.72 - 0.03)).clamp(0.0, 1.0);
        sum += s * s * (3.0 - 2.0 * s);
        n += 1.0;
    }
    sum / n
}

/// A few words on the ground, dark behind so that they can be read on anything.
fn label(painter: &egui::Painter, at: egui::Pos2, text: String, colour: egui::Color32) {
    let galley = painter.layout_no_wrap(text, egui::FontId::proportional(12.0), colour);
    let at = egui::Align2::CENTER_CENTER.anchor_size(at, galley.size());
    painter.rect_filled(at.expand(3.0), 3.0, egui::Color32::from_black_alpha(150));
    painter.galley(at.min, galley, colour);
}

/// How a building looks: what stands on its parcel, and how far it is built up.
/// PLACEHOLDER: all of these are what the renderer happens to have; the art comes later.
fn look(b: &Building) -> ParcelState {
    let (purpose, full) = match b.kind {
        // Further on a cottage makes way for a tall tiled house, which is no peasant's.
        BuildingKind::House => (Purpose::Residential, 45),
        BuildingKind::Farm => (Purpose::Farmland, 100),
        BuildingKind::WoodcuttersHut => (Purpose::Woodcutter, 100),
        BuildingKind::HuntsmansCabin => (Purpose::Huntsman, 100),
        BuildingKind::Church => (Purpose::Church, 100),
        BuildingKind::Marketplace => (Purpose::Market, 100),
    };
    // A plot is pegged out as soon as it is taken.
    let level = 1 + b.progress().of(full - 1);
    ParcelState::sound(purpose, level as u8)
}

/// Whether a place lies within a shape, whichever way round its corners go.
fn holds(shape: &[DVec2], p: DVec2) -> bool {
    let next = shape.iter().cycle().skip(1);
    let crossed = shape.iter().zip(next).filter(|(a, b)| {
        (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x)
    });
    crossed.count() % 2 == 1
}

fn building_name(k: BuildingKind) -> &'static str {
    match k {
        BuildingKind::House => "House",
        BuildingKind::Farm => "Farm",
        BuildingKind::WoodcuttersHut => "Woodcutter's hut",
        BuildingKind::HuntsmansCabin => "Huntsman's cabin",
        BuildingKind::Church => "Church",
        BuildingKind::Marketplace => "Marketplace",
    }
}

fn building_hint(k: BuildingKind) -> String {
    let what = match k {
        BuildingKind::House => format!("Beds for {BEDS}"),
        BuildingKind::Church => format!("Serves {SEATS} with 2 priests, and teaches one in ten to read"),
        BuildingKind::Marketplace => "One serves the whole village; needs no staff".to_string(),
        _ => {
            let (job, n) = k.places().map_or(("", 0), |(job, n)| (job_name(job), n));
            let most = match k {
                BuildingKind::WoodcuttersHut => ", less where there are fewer trees",
                BuildingKind::HuntsmansCabin => ", a tenth less for each building near it",
                _ => "",
            };
            format!("Provides for {FEEDS} with {n} {}{most}", job.to_lowercase())
        }
    };
    format!("{what}\nCosts {} wood and {} days' work for one builder", k.wood(), k.labour())
}

fn job_name(j: Job) -> &'static str {
    match j {
        Job::Farmer => "Farmers",
        Job::Woodcutter => "Woodcutters",
        Job::Hunter => "Hunters",
        Job::Priest => "Priests",
        Job::Builder => "Builders",
    }
}

fn job_hint(j: Job) -> String {
    match j.workplace() {
        None => "Put up buildings, what is quickest first".to_string(),
        Some(k) => format!("{}\n{}", building_name(k), building_hint(k)),
    }
}

fn good_name(g: Good) -> &'static str {
    match g {
        Good::Grain => "Grain",
        Good::Wood => "Wood",
        Good::Meat => "Meat",
    }
}

fn mood_name(m: Mood) -> (&'static str, egui::Color32) {
    match m {
        Mood::Happy => ("Happy", GOOD),
        Mood::Content => ("Content", GOOD),
        Mood::Unhappy => ("Unhappy", FAIR),
        Mood::Rebellious => ("Rebellious", POOR),
    }
}

fn need_name(n: Need) -> &'static str {
    match n {
        Need::Grain => "Grain",
        Need::Wood => "Wood",
        Need::Meat => "Meat",
        Need::Home => "Home",
        Need::Church => "Church",
        Need::Marketplace => "Marketplace",
    }
}

fn refusal(why: CommandError) -> String {
    match why {
        CommandError::UnknownPlot(_) => "Nothing can be built there".into(),
        CommandError::PlotTaken(_) => "Something already stands there".into(),
        CommandError::WrongGround(Ground::Field) => "That needs a field outside the village".into(),
        CommandError::WrongGround(Ground::Village) => "That needs a plot by a street".into(),
        CommandError::NothingThere(_) => "There is nothing there to take down".into(),
        CommandError::NoPlaces { job, places } => {
            format!("There are only {places} places for {}", job_name(job).to_lowercase())
        }
        CommandError::NobodyFree => "Nobody is idle".into(),
        CommandError::NotEnoughWood { needs } => format!("That takes {needs} wood"),
        CommandError::NoFieldLeft => "There is no field left for another farm".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Six plots in a row, then three fields behind them.
    fn play() -> TownPlay {
        let site = |parcel: usize| {
            let is_field = parcel > 6;
            let c = DVec2::new(parcel as f64 * 20.0, if is_field { 100.0 } else { 0.0 });
            let corners = [(-8.0, -8.0), (8.0, -8.0), (8.0, 8.0), (-8.0, 8.0)];
            Site { parcel, is_field, middle: c, outline: corners.map(|(x, y)| c + DVec2::new(x, y)).to_vec() }
        };
        TownPlay::new(1, (1..10).map(site).collect(), |_| 1.0)
    }

    #[test]
    fn the_clock_runs_at_its_speed_and_stops_when_paused() {
        let mut p = play();
        p.advance(100.0);
        assert_eq!(p.town.tick, 0, "it starts paused");
        p.paused = false;
        (0..100).for_each(|_| p.advance(0.1));
        assert!((4..=5).contains(&p.town.tick), "{} days in 10 s", p.town.tick);
        let was = p.town.tick;
        p.speed = 1;
        (0..100).for_each(|_| p.advance(0.1));
        assert!((14..=15).contains(&(p.town.tick - was)));
        let was = p.town.tick;
        p.advance(1000.0);
        assert!(p.town.tick - was <= u64::from(MOST_DAYS) + 1, "a long stall is not made up for");
    }

    #[test]
    fn a_click_builds_and_the_picture_follows() {
        let mut p = play();
        // The two first houses, whole but not grown into town houses.
        let first = p.changes();
        assert_eq!(first.iter().map(|c| c.0).collect::<Vec<_>>(), [1, 2]);
        assert!(first.iter().all(|c| c.1 == ParcelState::sound(Purpose::Residential, 45)));
        assert!(p.changes().is_empty(), "nothing is told twice");

        p.tool = Some(Tool::Build(BuildingKind::Church));
        p.point_at(Some(DVec2::new(60.0, 3.0)));
        p.click();
        assert_eq!(p.changes(), [(3, ParcelState::sound(Purpose::Church, 1))]);
        p.click();
        assert!(p.refusal.is_some(), "it is taken now");
        p.order(Command::SetWorkers { job: Job::Builder, count: 8 });
        (p.paused, p.speed) = (false, 2);
        (0..200).for_each(|_| p.advance(0.1));
        assert_eq!(p.changes(), [(3, ParcelState::sound(Purpose::Church, 100))]);

        p.tool = Some(Tool::Demolish);
        p.click();
        assert_eq!(p.changes(), [(3, ParcelState::sound(Purpose::Church, 0))]);
        p.point_at(Some(DVec2::new(60.0, 50.0)));
        assert_eq!(p.hover, None);
    }

    #[test]
    fn where_plots_overlap_the_tool_picks_the_one_it_can_use() {
        let mut p = play();
        // The first field reaches in under plot 3.
        let place = p.plots[2].site.middle;
        p.plots[6].site.outline = p.plots[2].site.outline.clone();
        let mut over = |tool| {
            p.tool = tool;
            p.point_at(Some(place));
            p.hover.map(|k| p.plots[k].site.parcel)
        };
        assert_eq!(over(Some(Tool::Build(BuildingKind::Farm))), Some(7));
        assert_eq!(over(Some(Tool::Build(BuildingKind::House))), Some(3));
        assert_eq!(over(None), Some(3));
    }
}
