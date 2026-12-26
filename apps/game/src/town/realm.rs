//! The realm: a screen across the whole window when the player's towns become a confederation or a
//! kingdom, or could, and all there is to choose for them (`sim::town::charter`). The game waits
//! while it is open.

use eframe::egui::{Align2, Button, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sim::town::charter::{Dues, HEAVY_DUES, LIGHT_DUES, Stores};
use sim::town::crown::{KINGDOM, LONGEST_NAME};
use sim::town::region::REGIONS;
use sim::town::works::Project;

use super::ledger::many;
use super::towns::small_plaque;
use super::*;
use crate::style::{GOLD_LINE, Icon, THREAD};

/// How wide the page under the ribbon is, and how high the ribbon.
const WIDE: f32 = 460.0;
const RIBBON: f32 = 196.0;
/// The colour of the ribbon when a region is lost.
const MOURNING: Color32 = Color32::from_rgb(58, 20, 26);
/// For how long the ribbon unrolls (s).
const UNROLLS_S: f64 = 0.5;

/// What the screen is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Moment {
    /// The player's towns have just become this together.
    Became(Rank),
    /// There are towns enough for a crown.
    Crown,
    /// The player looks at what they can choose.
    Choices,
    /// The kingdom is large enough for regions.
    NewRegions,
    /// The player looks at them.
    Regions,
    /// One has broken away.
    Rose,
    /// The player looks at the great works.
    Works,
    /// One is finished.
    Built(Project),
    /// The player looks at the laws.
    Laws,
}

impl Moment {
    /// The player opened it, and it is nothing new.
    const fn is_asked_for(self) -> bool {
        matches!(self, Self::Choices | Self::Regions | Self::Works | Self::Laws)
    }
}

/// The build this is, for telling whether a copy in a browser is an old one.
pub(super) const VERSION: &str = env!("VIEWER_VERSION");

pub(super) const fn grade_name(g: Grade) -> &'static str {
    match g {
        Grade::Royal => "royal hall",
        Grade::Palace => "palace",
    }
}

const COUNCIL: [(bool, &str, &str); 2] = [
    (false, "Ask me", "Every matter comes before you"),
    (true, "They decide", "The council settles small matters, and spends up to a tenth of the treasury on one. The border and towns that would leave still come before you"),
];

fn dues_look(d: Dues) -> (&'static str, String) {
    match d {
        Dues::Light => ("Light", format!("Towns pay {}% less of their tax, and like you for it", 100 - LIGHT_DUES)),
        Dues::Usual => ("Usual", "Towns pay their tax in full".into()),
        Dues::Heavy => ("Heavy", format!("Towns pay {}% more, and like you less for it", HEAVY_DUES - 100)),
    }
}

fn stores_look(s: Stores) -> (&'static str, &'static str) {
    match s {
        Stores::Apart => ("Each its own", "A town short of food has to see to itself"),
        Stores::Shared => ("Shared", "Carts take food from a town with plenty to one that is short. Towns with plenty like you less for it, the others more"),
    }
}

/// A question with a few answers beside each other, and what the one chosen means. Returns another
/// that was picked.
pub(super) fn choose<T: Copy + PartialEq>(ui: &mut Ui, pen: Pen, about: &str, now: T, all: &[(T, Icon, &str, String)]) -> Option<T> {
    let mut picked = None;
    let mut row = pen.bare_row(ui, 28.0);
    row.left(0.0, about, Face::Bold, 18.0, pen.p.ink);
    let mut row = pen.bare_row(ui, 42.0);
    let each = (row.width() - 8.0 * (all.len() - 1) as f32) / all.len() as f32;
    for (n, (is, icon, name, hint)) in all.iter().enumerate() {
        let button = |ui: &mut Ui| small_plaque(ui, pen, *icon, name, *is == now);
        if row.put(n as f32 * (each + 8.0), vec2(each, 38.0), button).on_hover_text(hint).clicked() && *is != now {
            picked = Some(*is);
        }
    }
    if let Some((.., hint)) = all.iter().find(|a| a.0 == now) {
        pen.words(ui, format!("{hint}."), Face::Italic, 16.0, pen.p.dim);
    }
    pen.space(ui, 4.0);
    picked
}

/// The colours there are, one of them chosen. Returns another that was picked.
pub(super) fn swatches(ui: &mut Ui, pen: Pen, now: Option<usize>) -> Option<usize> {
    let mut picked = None;
    let mut row = pen.bare_row(ui, 42.0);
    row.left(0.0, "Colours", Face::Text, 18.0, pen.p.ink);
    let step = (row.width() - 84.0) / crown::COLOURS.len() as f32;
    for (n, (called, colour)) in crown::COLOURS.into_iter().enumerate() {
        let swatch = |ui: &mut Ui| {
            let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
            let edge = if now == Some(n) { Stroke::new(3.0 * pen.k, GOLD_LINE) } else { Stroke::new(1.0, pen.p.line) };
            ui.painter().rect(rect, 0.0, colour, edge, StrokeKind::Inside);
            response
        };
        if row.put(84.0 + n as f32 * step, vec2(step - 5.0, 30.0), swatch).on_hover_text(called).clicked() {
            picked = Some(n);
        }
    }
    picked
}

pub(super) fn name_field(ui: &mut Ui, pen: Pen, name: &mut String) -> bool {
    let mut row = pen.bare_row(ui, 42.0);
    let wide = row.width() - 84.0;
    row.left(0.0, "Name", Face::Text, 18.0, pen.p.ink);
    let field = egui::TextEdit::singleline(name).char_limit(LONGEST_NAME).font(pen.font(Face::Bold, 18.0)).hint_text("What are they called?");
    row.put(84.0, vec2(wide, 32.0), field).changed()
}

/// A line with an icon before it, as long as it takes.
pub(super) fn point(ui: &mut Ui, pen: Pen, icon: Icon, text: &str) {
    let galley = ui.painter().layout(text.into(), pen.font(Face::Text, 18.0), pen.p.ink, (WIDE - 104.0) * pen.k);
    let mut row = pen.bare_row(ui, (galley.size().y / pen.k + 8.0).max(40.0));
    row.icon(0.0, icon);
    let at = row.at(44.0) - vec2(0.0, galley.size().y / 2.0);
    row.ui.painter().galley(at, galley, pen.p.ink);
}

/// The two buttons at the foot: the first is what one would usually do.
fn foot(ui: &mut Ui, pen: Pen, does: &str, can: bool, or: Option<&str>) -> (bool, bool) {
    let mut row = pen.bare_row(ui, 50.0);
    let wide = row.width();
    let first = if or.is_some() { (wide - 10.0) * 0.6 } else { wide };
    let main = Button::new(pen.rich(does, Face::Bold, 19.0).color(if can { pen.p.chosen.text } else { pen.p.dim }));
    let main = if can { main.fill(pen.p.chosen.fill) } else { main };
    let yes = row.put_if(can, 0.0, vec2(first, 44.0), main).clicked();
    let no = or.is_some_and(|or| row.put(first + 10.0, vec2(wide - first - 10.0, 44.0), Button::new(pen.rich(or, Face::Text, 18.0))).clicked());
    (yes, no)
}

impl TownPlay {
    /// Whether that screen is open.
    pub(super) fn has_moment(&self) -> bool {
        self.court.moment.is_some()
    }

    pub(super) fn show_moment(&mut self, m: Moment) {
        self.court.moment = Some(m);
        self.court.since = None;
        self.court.name = None;
        self.settings = false;
    }

    /// Puts the screen away, whatever it is for. A crown can be raised later on.
    pub(super) fn end_moment(&mut self) {
        self.court.moment = None;
    }

    /// Shows the player, once, that they have towns enough for a crown.
    pub(super) fn note_crown(&mut self) {
        let can = self.offers_crown();
        if can && !self.court.crown_told {
            self.show_moment(Moment::Crown);
        }
        self.court.crown_told = can;
    }

    /// What it takes to go on from here to the next rank.
    pub(super) fn next_rank_says(&self) -> Option<String> {
        let lived = self.county.lived_in();
        match self.county.rank() {
            Rank::Town => Some("With a second town you are a confederation. Villages that are not yours do not count".into()),
            Rank::Confederation if lived < KINGDOM => {
                Some(format!("A kingdom takes people living in {KINGDOM} towns of yours, and you have {lived}. Villages that are not yours do not count"))
            }
            Rank::Confederation if self.capitals().is_empty() => Some("You have towns enough for a kingdom. One of them needs a finished guild hall, to be the capital".into()),
            Rank::Confederation => Some("You have towns enough for a kingdom".into()),
            Rank::Kingdom if self.county.has_regions() => None,
            Rank::Kingdom => Some(format!("From {REGIONS} towns of yours the kingdom has regions, and you have {lived}")),
        }
    }

    pub(super) fn realm_button(&mut self, ui: &mut Ui, pen: Pen) {
        if self.county.rank() == Rank::Town {
            return;
        }
        let mut row = pen.bare_row(ui, 46.0);
        let wide = row.width();
        let text = format!("Choices for your {}", rank_name(self.county.rank()));
        let hint = "Its name and colours, dues, common stores and more";
        if row.put(0.0, vec2(wide, 38.0), |ui: &mut Ui| small_plaque(ui, pen, Icon::Hall, &text, false)).on_hover_text(hint).clicked() {
            self.show_moment(Moment::Choices);
        }
    }

    /// The screen, over everything else.
    pub(super) fn realm_screen(&mut self, ctx: &egui::Context, pen: Pen) {
        let Some(m) = self.court.moment.filter(|_| !self.ambitions_wait()) else { return };
        // The rank can be lost again before the screen has been seen.
        let stands = match m {
            Moment::Became(r) => self.county.rank() == r,
            Moment::Crown => self.offers_crown(),
            Moment::Choices => self.county.rank() > Rank::Town,
            Moment::NewRegions | Moment::Regions => self.county.has_regions(),
            Moment::Rose => self.court.risen.is_some(),
            Moment::Works | Moment::Laws => self.county.crown().is_some(),
            Moment::Built(p) => self.county.is_players(p.town),
        };
        if !stands {
            return self.end_moment();
        }
        let room = ctx.content_rect().size();
        let mut pen = pen;
        pen.k = pen.k.max(((room.x - 20.0) / WIDE).min(room.y / 760.0).min(0.9)).min((room.x - 16.0) / WIDE);
        let k = pen.k;
        let now = ctx.input(|i| i.time);
        let since = *self.court.since.get_or_insert(now);
        // Only something new is worth the show.
        let share = if m.is_asked_for() { 1.0 } else { ((now - since) / UNROLLS_S).clamp(0.0, 1.0) as f32 };
        if share < 1.0 {
            ctx.request_repaint();
        }
        let high = RIBBON.min(room.y / k * 0.36) * k;
        egui::Modal::new(egui::Id::unique("realm")).frame(egui::Frame::NONE).backdrop_color(Color32::from_black_alpha(175)).show(ctx, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.set_width(room.x);
            let (rect, _) = ui.allocate_exact_size(vec2(room.x, high), Sense::hover());
            self.unroll(ui, pen, rect, m, 1.0 - (1.0 - share).powi(3));
            ui.horizontal(|ui| {
                ui.add_space((room.x - WIDE * k) / 2.0);
                egui::Frame::NONE.fill(pen.p.page).stroke(Stroke::new(pen.p.width, pen.p.line)).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(WIDE * k);
                        let most = (room.y - high - 86.0 * k).max(60.0);
                        egui::ScrollArea::vertical().id_salt(("realm", matches!(m, Moment::Crown), matches!(m, Moment::NewRegions | Moment::Regions), matches!(m, Moment::Works), matches!(m, Moment::Laws))).max_height(most).min_scrolled_height(most).show(ui, |ui| {
                            ui.set_width(WIDE * k);
                            pen.space(ui, 10.0);
                            self.moment_page(ui, pen, m);
                        });
                        pen.space(ui, 8.0);
                        self.moment_foot(ui, pen, m);
                        pen.space(ui, 12.0);
                    });
                });
            });
        });
    }

    /// The cloth across the window, `share` of it unrolled from the middle.
    fn unroll(&self, ui: &Ui, pen: Pen, whole: Rect, m: Moment, share: f32) {
        let (k, p) = (pen.k, pen.p);
        let rect = Rect::from_center_size(whole.center(), vec2(whole.width() * share, whole.height()));
        let painter = ui.painter().with_clip_rect(rect);
        let cloth = if m == Moment::Rose { MOURNING } else { self.realm_colour().unwrap_or(p.banner.fill) };
        painter.rect_filled(whole, 0.0, cloth);
        for (y, by) in [(whole.top(), 1.0), (whole.bottom(), -1.0)] {
            for (at, wide) in [(3.0, 6.0), (11.0, 1.5)] {
                painter.hline(whole.x_range(), y + at * by * k, Stroke::new(wide * k, GOLD_LINE));
            }
        }
        let rank = match m {
            Moment::Became(r) => r,
            _ => self.county.rank(),
        };
        let n = many(self.county.lived_in() as u32, "town", "towns");
        let (over, title) = match m {
            Moment::Became(Rank::Kingdom) => ("A crown is raised".into(), format!("The kingdom of {}", self.realm_name())),
            Moment::Became(_) => (format!("{n} stand together"), "You lead a confederation".into()),
            Moment::Crown => (format!("{n} follow you"), "Will you wear a crown?".into()),
            Moment::Choices => (format!("Your {} of {n}", rank_name(rank)), self.realm_name()),
            Moment::NewRegions => (format!("{n} are too many for one hall"), "Your kingdom has regions".into()),
            Moment::Regions => (self.realm_name(), "The regions".into()),
            Moment::Laws => (self.realm_name(), "The laws".into()),
            Moment::Works => match self.county.site() {
                Some(s) => ("Under way".into(), self.project_name(s.project)),
                None => (self.realm_name(), "A great work".into()),
            },
            Moment::Built(p) => ("It is finished".into(), self.project_name(p)),
            Moment::Rose => ("A region has risen".into(), format!("{} breaks away", self.court.risen.as_ref().map_or("", |r| &r.0))),
        };
        let unit = whole.height() / RIBBON;
        let at = |y: f32| pos2(whole.center().x, whole.top() + y * unit);
        let seal = 27.0 * unit.max(0.6 * k);
        painter.circle(at(48.0), seal, p.page, Stroke::new(3.0 * k, GOLD_LINE));
        let icon = if m == Moment::Rose {
            Icon::Bell
        } else if let Moment::Built(p) = m {
            super::works::work_icon(p.work)
        } else if m == Moment::Works {
            Icon::Hammer
        } else if matches!(m, Moment::NewRegions | Moment::Regions) {
            Icon::Sign
        } else if rank == Rank::Kingdom || m == Moment::Crown { Icon::Hall } else { Icon::Loyalty };
        pen.icon(&painter, Rect::from_center_size(at(48.0), egui::Vec2::splat(seal * 1.25)), icon);
        let line = |text: String, y: f32, face: Face, size: f32| {
            let lay = |size: f32| painter.layout_no_wrap(text.clone(), pen.font(face, size * unit / k), THREAD);
            let whole_line = lay(size);
            let most = whole.width() - 24.0 * k;
            let galley = if whole_line.size().x > most { lay(size * most / whole_line.size().x) } else { whole_line };
            painter.galley(at(y) - galley.size() / 2.0, galley, THREAD);
        };
        line(over, 89.0, Face::Text, 18.0);
        line(title, 119.0, Face::Title, 40.0);
        if m != Moment::Rose {
            steps(&painter, pen, at(161.0), unit, rank);
        }
    }

    fn moment_page(&mut self, ui: &mut Ui, pen: Pen, m: Moment) {
        let points: &[(Icon, &str)] = match m {
            Moment::Became(Rank::Kingdom) => &[
                (Icon::Connection, "One border goes round all your towns. You can open it, toll it or close it"),
                (Icon::Hall, "Mayors and governors bring matters before a council in your capital"),
                (Icon::Loyalty, "No town leaves before the council has heard it"),
                (Icon::Hammer, "Your towns can build something great together: a road, a granary or a cathedral"),
            ],
            Moment::Became(_) => &[
                (Icon::Coin, "Your towns share one treasury, and you choose what they pay into it"),
                (Icon::Sign, "Each has its own border. The map has a view of them"),
                (Icon::Loyalty, "Each is loyal to you or not, and can leave if it has had enough"),
            ],
            Moment::Crown => return self.crown_page(ui, pen),
            Moment::Choices => &[],
            Moment::NewRegions | Moment::Regions => return self.regions_page(ui, pen, m == Moment::NewRegions),
            Moment::Rose => return self.rising_page(ui, pen),
            Moment::Works => return self.works_page(ui, pen),
            Moment::Laws => return self.laws_page(ui, pen),
            Moment::Built(p) => return self.built_page(ui, pen, p),
        };
        for (icon, text) in points {
            point(ui, pen, *icon, text);
        }
        self.choices(ui, pen);
        if let Some(next) = self.next_rank_says() {
            pen.words(ui, format!("{next}."), Face::Bold, 17.0, pen.p.ink);
        }
    }

    /// All there is to choose for the player's towns together.
    fn choices(&mut self, ui: &mut Ui, pen: Pen) {
        let charter = self.county.charter().clone();
        let mut name = self.court.name.clone().unwrap_or(charter.name);
        if name_field(ui, pen, &mut name) {
            _ = self.bid(Order::NameRealm(name.clone()));
            self.court.name = Some(name);
        }
        if let Some(n) = swatches(ui, pen, charter.colours.map(usize::from)) {
            _ = self.bid(Order::SetColours(n as u8));
        }
        pen.space(ui, 4.0);
        let icons = [Icon::Community, Icon::Coin, Icon::Hall];
        let dues: Vec<_> = Dues::ALL.into_iter().zip(icons).map(|(d, icon)| (d, icon, dues_look(d).0, dues_look(d).1)).collect();
        if let Some(to) = choose(ui, pen, "Dues", charter.dues, &dues) {
            _ = self.bid(Order::SetDues(to));
        }
        let stores: Vec<_> = Stores::ALL.into_iter().zip([Icon::Shelter, Icon::Food]).map(|(s, icon)| (s, icon, stores_look(s).0, stores_look(s).1.to_string())).collect();
        if let Some(to) = choose(ui, pen, "Food in store", charter.stores, &stores) {
            _ = self.bid(Order::SetStores(to));
        }
        let Some(border) = self.county.crown().map(|c| c.border) else { return };
        if let Some(to) = choose(ui, pen, "The border", border, &crown::border_choices()) {
            _ = self.bid(Order::SetBorder(to));
        }
        let council = COUNCIL.map(|(on, name, hint)| (on, if on { Icon::Hall } else { Icon::Loyalty }, name, hint.to_string()));
        if let Some(on) = choose(ui, pen, "Small matters", charter.council_settles, &council) {
            _ = self.bid(Order::LetCouncilSettle(on));
        }
        pen.space(ui, 4.0);
        self.works_button(ui, pen);
        self.laws_button(ui, pen);
        self.capitals_hall(ui, pen);
        if self.county.has_regions() {
            let mut row = pen.bare_row(ui, 46.0);
            let wide = row.width();
            let button = |ui: &mut Ui| small_plaque(ui, pen, Icon::Sign, "See to your regions", false);
            if row.put(0.0, vec2(wide, 38.0), button).clicked() {
                self.show_moment(Moment::Regions);
            }
        }
    }

    fn moment_foot(&mut self, ui: &mut Ui, pen: Pen, m: Moment) {
        if m == Moment::Crown {
            let named = !self.crown_name().trim().is_empty();
            match foot(ui, pen, "Raise the crown", named, Some("Not now")) {
                (true, _) => self.wear_crown(),
                (_, true) => self.end_moment(),
                _ => {}
            }
            return;
        }
        let could = self.offers_crown().then_some("Raise a crown");
        let (done, crown) = foot(ui, pen, if m.is_asked_for() { "Done" } else { "Carry on" }, true, could);
        if crown {
            self.show_moment(Moment::Crown);
        } else if done {
            self.end_moment();
        }
    }
}

/// The three ranks beside each other, those reached in gold.
fn steps(painter: &egui::Painter, pen: Pen, middle: Pos2, unit: f32, now: Rank) {
    let all = [Rank::Town, Rank::Confederation, Rank::Kingdom];
    let step = 118.0 * unit.min(pen.k);
    for (n, r) in all.into_iter().enumerate() {
        let at = middle + vec2((n as f32 - 1.0) * step, 0.0);
        let reached = r <= now;
        let colour = if reached { GOLD_LINE } else { THREAD.gamma_multiply(0.5) };
        if n > 0 {
            painter.line_segment([at - vec2(step - 9.0 * unit, 0.0), at - vec2(9.0 * unit, 0.0)], Stroke::new(2.0 * unit, colour));
        }
        if reached {
            painter.circle_filled(at, 6.0 * unit, colour);
        } else {
            painter.circle_stroke(at, 5.0 * unit, Stroke::new(1.5 * unit, colour));
        }
        let name = super::towns::upper_first(rank_name(r));
        let face = if r == now { Face::Bold } else { Face::Text };
        pen.text(painter, at + vec2(0.0, 17.0 * unit), Align2::CENTER_CENTER, name, face, 15.0 * unit / pen.k, if reached { THREAD } else { colour });
    }
}
