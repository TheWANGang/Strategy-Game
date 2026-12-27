//! The interface on a computer: the town's panel, the tabs and their windows, the drawer with the
//! buildings, the banners of the towns, the clock and the map. A phone has the ledger instead
//! (`ledger.rs`), whose pages these windows show.
//!
//! What the camera shows decides which town is turned to (`look_at`). With none in view there is
//! a summary of them all, and close to the ground what a new town there would have.

use eframe::egui::{Align2, Button, Color32, Context, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

use super::ledger::{Note, card, good_icon, heading, is_hard, lasts, many};
use super::realm::Moment;
use super::*;
use crate::climate::Climate;
use crate::style::{Dress, EDGING, FRAME, GOLD_LINE, Icon, Look, NARROW, Part, Stuff, THREAD};

/// From half this width of the view (m) up, no town is turned to and each is shown by its name.
pub const FAR_M: f64 = 600.0;
/// How far from the middle of the view a town may lie to be in view, as a share of its half width.
const IN_VIEW: f64 = 0.8;
/// How near its middle, on the ground, a click is on a town seen from far off (as such a share).
const CLICKED: f64 = 0.07;

/// How wide the panel at the top and the drawer at the bottom are.
const PANEL: f32 = 582.0;
const PANEL_HIGH: f32 = 114.0;
/// A heading with its edging.
const HEAD: f32 = 44.0 + EDGING;
/// Those about all towns at once, while the camera is far from any.
const FAR_TABS: [Page; 7] = [Page::Realm, Page::People, Page::Work, Page::Building, Page::Merchants, Page::Hall, Page::Chronicle];
const TABS_TOP: f32 = 128.0;
const TAB: Vec2 = vec2(212.0, 60.0);
/// How far the tab of an open window stands out.
const TAB_OUT: f32 = 28.0;
/// Where the first window opens, and how far the next lies from it.
const WINDOW: Vec2 = vec2(252.0, 132.0);
const NEXT_WINDOW: Vec2 = vec2(36.0, 34.0);
/// The pages were drawn for a ledger with slightly larger lettering.
const PAGE: f32 = 0.92;
/// Cells beside each other on a shelf.
const ACROSS: usize = 4;
pub(super) const MAP: f32 = 164.0;
/// From the right and bottom edge of the window.
pub(super) const EDGE: f32 = 16.0;
/// How much room a banner takes along the row, and how large its cloth is.
const BANNER: f32 = 84.0;
const CLOTH: Vec2 = vec2(38.0, 50.0);

/// What the camera shows.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub middle: DVec2,
    /// Half its width (m).
    pub half_m: f64,
    /// The ground at the corners of the window, in order round it.
    pub corners: [DVec2; 4],
}

/// A parcel that the camera is close over, without a town in view.
pub struct Land {
    pub parcel: u32,
    pub has: Resources,
    pub climate: Climate,
    /// The settlement that lies in it, if there is one.
    pub town: Option<usize>,
    /// The settlements in the parcels that border on it.
    pub beside: Vec<usize>,
}

/// A picture of the whole world.
pub struct Map {
    pub picture: egui::TextureHandle,
    pub size_m: DVec2,
}

/// The state of the interface on a computer.
#[derive(Default)]
pub(super) struct Desktop {
    /// No town is turned to.
    pub(super) away: bool,
    /// The open windows, the first one opened first.
    pub(super) windows: Vec<Page>,
    /// The same, of those about all towns at once.
    pub(super) far: Vec<Page>,
    /// Only the heading of the drawer is to be seen.
    folded: bool,
    /// Something has happened since the chronicle was last open.
    pub(super) news: bool,
    pub(super) view: Option<View>,
    /// Where the camera is to go.
    to_view: Option<DVec2>,
    /// The same, with this much in view (m, half its width).
    to_wide_view: Option<(DVec2, f64)>,
    pub(super) land: Option<Land>,
    map: Option<Map>,
    /// The town under the pointer, seen from far off.
    pointed: Option<usize>,
    /// The banner that the row was last moved to.
    unfurled: Option<usize>,
    /// The size being chosen, while the slider is held.
    pub(super) size: Option<u32>,
}

/// A figure in the panel: its picture, the text, and what it is.
type Figure = (Icon, String, &'static str);

impl TownPlay {
    pub fn set_map(&mut self, map: Map) {
        self.desk.map = Some(map);
    }

    /// Where the camera is to go, once.
    pub fn take_view(&mut self) -> Option<DVec2> {
        self.desk.to_view.take()
    }

    pub(super) fn go_to_place(&mut self, at: DVec2) {
        self.desk.to_view = Some(at);
    }

    /// What the camera is to have all of in view, once: the middle, and half the width (m).
    pub fn take_wide_view(&mut self) -> Option<(DVec2, f64)> {
        self.desk.to_wide_view.take()
    }

    /// Lets the player choose where the boats fish, with all there is to choose from in view.
    pub(super) fn choose_water(&mut self) {
        let v = &self.villages[self.here];
        let from = self.picked.and_then(|p| v.plots.iter().find(|o| o.id() == p)).map_or(v.hearth, |p| p.site.middle);
        let (low, high) = v.grounds.iter().fold((from, from), |(low, high), g| (low.min(g.at), high.max(g.at)));
        let half = (high - low) * 0.5;
        // The view is wider than it is high, and has the interface along its edges.
        self.desk.to_wide_view = Some(((low + high) * 0.5, half.x.max(half.y * 1.3) * 1.5 + 300.0));
        self.tool = Some(Tool::Fish);
    }

    /// The camera shows this now: turns to the town in the middle of it, or to none.
    pub fn look_at(&mut self, view: View) {
        self.desk.view = Some(view);
        // A new town is looked for from this one, and so is water to fish, however far off that takes
        // the camera.
        if matches!(self.tool, Some(Tool::Found | Tool::Fish)) || self.cards_wait() {
            return;
        }
        match self.in_view(&view) {
            Some(k) => {
                self.turn_to(k);
                self.desk.away = false;
            }
            None if !self.desk.away => {
                self.desk.away = true;
                self.hover = None;
                self.put_tool_away();
            }
            None => {}
        }
    }

    fn in_view(&self, view: &View) -> Option<usize> {
        if view.half_m > FAR_M {
            return None;
        }
        let away = |v: &Village| {
            let all = v.plots.iter().map(|p| p.site.middle).chain([v.hearth]);
            all.map(|at| at.distance(view.middle)).fold(f64::INFINITY, f64::min)
        };
        let all = self.villages.iter().enumerate().map(|(k, v)| (k, away(v)));
        let nearest = all.min_by(|a, b| a.1.total_cmp(&b.1))?;
        (nearest.1 <= view.half_m * IN_VIEW).then_some(nearest.0)
    }

    /// Whether the camera is over land that no town is in view of, close enough to tell of it.
    pub fn over_land(&self) -> Option<DVec2> {
        let view = self.desk.view.filter(|v| self.desk.away && v.half_m <= FAR_M)?;
        Some(view.middle)
    }

    /// Whether what is known of the land is about this parcel, and as things are now.
    pub fn knows_land(&self, parcel: u32) -> bool {
        self.desk.land.as_ref().is_some_and(|l| l.parcel == parcel)
    }

    pub fn set_land(&mut self, land: Option<Land>) {
        self.desk.land = land;
    }

    /// The pointer is here, seen from too far off for plots.
    pub(super) fn point_at_towns(&mut self, at: Option<DVec2>) {
        let half = self.desk.view.map_or(0.0, |v| v.half_m);
        let towns = self.villages.iter().enumerate().filter(|(_, v)| self.knows(v.hearth));
        let near = at.filter(|_| self.desk.away && self.tool.is_none()).and_then(|at| {
            let all = towns.map(|(k, v)| (k, v.hearth.distance(at)));
            all.min_by(|a, b| a.1.total_cmp(&b.1)).filter(|t| t.1 <= half * CLICKED)
        });
        self.desk.pointed = near.map(|t| t.0);
    }

    /// Goes to the town under the pointer, if that is what a click means now.
    pub(super) fn click_town(&mut self) -> bool {
        let to = self.desk.pointed.take();
        if let Some(to) = to {
            self.go_to(to);
        }
        to.is_some()
    }

    /// What everything wears: the dress of the town turned to.
    pub fn dress(&self, ctx: &Context) -> Dress {
        if self.desk.away && !is_phone(ctx) { Dress::Plain } else { self.villages[self.here].dress }
    }

    pub(super) fn open_page(&mut self, page: Page) {
        if self.desk.away {
            if !self.desk.far.contains(&page) {
                self.desk.far.push(page);
            }
            return;
        }
        (self.page, self.open) = (page, true);
        if page == Page::Building {
            self.desk.folded = false;
        } else if !self.desk.windows.contains(&page) {
            self.desk.windows.push(page);
        }
    }

    pub(super) fn fold_drawer(&mut self) {
        self.desk.folded = !self.desk.folded;
    }

    pub(super) fn show_desk(&mut self, ctx: &Context, pen: Pen, look: &mut Look) -> ledger::Asks {
        self.all = self.desk.away;
        let notes = self.notes_and_saving();
        let right = self.desk_clock(ctx, pen);
        self.panel(ctx, pen);
        self.banners(ctx, pen, right);
        if !self.desk.away {
            // The drawer first, as its height is what the tabs have to make do with.
            let top = if self.is_ours() { self.drawer(ctx, pen) } else { ctx.content_rect().bottom() };
            self.desk_tabs(ctx, pen, top, &notes);
            self.windows(ctx, pen, top, &notes);
        } else {
            let bottom = ctx.content_rect().bottom();
            self.desk_tabs(ctx, pen, bottom, &notes);
            self.windows(ctx, pen, bottom, &notes);
        }
        self.minimap(ctx, pen);
        self.view_buttons(ctx, pen);
        self.players(ctx, pen);
        let asks = if self.settings {
            self.settings_card(ctx, pen, look)
        } else {
            // The report says the same.
            if !self.shows_report() {
                self.slips(ctx, pen, if self.desk.away { &[] } else { &notes });
            }
            ledger::Asks::default()
        };
        self.order_card(ctx, pen);
        if self.scouts_card(ctx, pen) {
        } else if self.desk.away {
            self.land_card(ctx, pen);
        } else {
            self.building_card(ctx, pen);
        }
        self.court_card(ctx, pen);
        self.loyalty_card(ctx, pen);
        if !self.refugees_card(ctx, pen) {
            self.settlers_card(ctx, pen);
        }
        self.report_card(ctx, pen);
        self.ambitions(ctx, pen);
        self.realm_screen(ctx, pen);
        asks
    }

    /// The town turned to, or all of the player's, in a few figures.
    fn panel(&self, ctx: &Context, pen: Pen) {
        let (k, p) = (pen.k, pen.p);
        let size = vec2(PANEL, PANEL_HIGH) * k;
        fixed(ctx, "town panel", Align2::LEFT_TOP, ctx.content_rect().min, size, |ui, rect| {
            let painter = ui.painter().clone();
            // Its frame goes on past the corner of the window.
            let inside = pen.frame(&painter, Rect::from_min_max(rect.min - Vec2::splat(FRAME * k), rect.max));
            pen.surface(&painter, inside, Stuff::Paper);
            let head = Rect::from_min_size(inside.min, vec2(inside.width(), HEAD * k));
            pen.heading(&painter, head);
            let line = rect.top() + 23.0 * k;
            let (title, about) = if self.desk.away {
                let n = self.ours().count() as u32;
                (self.realm_name(), many(n, "town", "towns"))
            } else {
                let v = &self.villages[self.here];
                (v.name.clone(), v.climate.name().to_string())
            };
            pen.text(&painter, pos2(rect.left() + 20.0 * k, line), Align2::LEFT_CENTER, title, Face::Title, 32.0, p.banner.text);
            let about = pen.text(&painter, pos2(inside.right() - 16.0 * k, line), Align2::RIGHT_CENTER, about, Face::Title, 22.0, p.banner.text);
            if !self.desk.away {
                let mut x = about.left() - 12.0 * k;
                for r in Resource::ALL.into_iter().filter(|r| self.town().has(*r)) {
                    let at = Rect::from_center_size(pos2(x - 14.0 * k, line), Vec2::splat(28.0 * k));
                    pen.icon(&painter, at, resource_icon(r));
                    ui.interact(at, ui.scope_id().with(("has", r as usize)), Sense::hover()).on_hover_text(format!("This parcel has {}", resource_name(r)));
                    x -= 32.0 * k;
                }
            }

            let towns: Vec<&Town> = if self.desk.away { self.ours().collect() } else { vec![self.town()] };
            let sum = |of: fn(&Town) -> u32| towns.iter().map(|t| of(t)).sum::<u32>();
            if self.is_private() {
                let at = pos2(rect.left() + 20.0 * k, inside.top() + HEAD * k + (inside.bottom() - inside.top() - HEAD * k) / 2.0);
                pen.text(&painter, at, Align2::LEFT_CENTER, "Another player's town", Face::Italic, 18.5, p.dim);
                return;
            }
            let figures: [Figure; 3] = [
                (Icon::Community, many(sum(Town::population), "person", "people"), "Who lives here"),
                (Icon::Shelter, many(sum(Town::beds), "bed", "beds"), "In finished houses"),
                (Icon::Read, format!("{} can read", sum(Town::educated)), "They work 10% faster. Priests need it, and teach themselves if they must. A church teaches one in ten of the happy, a schoolhouse half"),
            ];
            let y = inside.top() + HEAD * k + (inside.bottom() - inside.top() - HEAD * k) / 2.0;
            let icon = |x: f32, icon: Icon| pen.icon(&painter, Rect::from_center_size(pos2(rect.left() + x * k, y), Vec2::splat(30.0 * k)), icon);
            for ((n, (sign, text, hint)), x) in figures.into_iter().enumerate().zip([32.0, 181.0, 312.0]) {
                icon(x, sign);
                let said = pen.text(&painter, pos2(rect.left() + (x + 24.0) * k, y), Align2::LEFT_CENTER, text, Face::Bold, 18.5, p.ink);
                ui.interact(said, ui.scope_id().with(("figure", n)), Sense::hover()).on_hover_text(hint);
            }
            let has_coins = self.is_ours() || self.desk.away;
            for x in [152.0, 282.0].into_iter().chain(has_coins.then_some(436.0)) {
                painter.vline(rect.left() + x * k, egui::Rangef::point(y).expand(14.0 * k), Stroke::new(pen.pixel(), p.rule));
            }
            if has_coins {
                icon(465.0, Icon::Coin);
                let said = pen.text(&painter, pos2(rect.left() + 487.0 * k, y), Align2::LEFT_CENTER, self.treasury() / COIN, Face::Bold, 18.5, p.ink);
                let (net, parts) = self.yesterday();
                let coins = (net as f64 / f64::from(COIN)).round() as i64;
                let to = pen.change(&painter, pos2(inside.right() - 8.0 * k, y), coins, &coins.unsigned_abs().to_string(), 17.0);
                ui.interact(said.union(to), ui.scope_id().with("coins"), Sense::hover())
                    .on_hover_text(format!("Your treasury, for all towns, and what it gained yesterday:\n{parts}"));
            }
        });
    }

    fn treasury(&self) -> u32 {
        self.ours().next().map_or(0, Town::treasury)
    }

    /// What each of the player's towns earns and costs in a day, who lives there, how many of
    /// them can read and how happy they are, and all that together.
    pub(super) fn balance_sheet(&mut self, ui: &mut Ui, pen: Pen) {
        let p = pen.p;
        pen.space(ui, 6.0);
        let mut row = pen.row(ui, 47.0);
        let end = row.width();
        row.icon(0.0, Icon::Coin);
        row.left(41.0, "In the treasury", Face::Text, 19.0, p.ink).on_hover_text("One for all your towns");
        row.right(end, format!("{} coins", self.treasury() / COIN), Face::Bold, 24.0, p.ink);

        // Where each column ends, from the right.
        let ends = [630.0, 555.0, 465.0, 380.0, 290.0, 195.0, 95.0, 0.0].map(|x| end - x);
        let mut row = pen.bare_row(ui, 32.0);
        row.left(0.0, "yesterday", Face::Italic, 16.0, p.dim);
        let heads = [
            ("people", "Who lives there"),
            ("can read", "The share of them who can. They work 10% faster"),
            ("happy", "How happy they are on average"),
            ("sales", "What people spent at the market"),
            ("tax", "On their savings"),
            ("merchants", "What they paid, less what they were paid"),
            ("salaries", "What everybody who works was paid"),
            ("income", "All that came in, less what went out"),
        ];
        for ((name, hint), at) in heads.into_iter().zip(ends) {
            row.right(at, name, Face::Italic, 16.0, p.dim).on_hover_text(hint);
        }

        let ours: Vec<usize> = (0..self.villages.len()).filter(|n| self.county.is_players(*n)).collect();
        let mut sum = Account::default();
        let mut go = None;
        let line = |row: &mut crate::style::Row, a: &Account, face: Face| {
            let parts = [a.sales, a.tax, a.trade, -a.paid];
            row.right(ends[0], a.people, face, 18.0, p.ink);
            row.right(ends[1], a.literacy(), face, 18.0, p.ink);
            row.right(ends[2], a.happiness(), face, 18.0, p.ink);
            let money = |n: i64| if n == 0 { "0".to_string() } else { signed(n) };
            for (n, at) in parts.into_iter().zip(&ends[3..]) {
                row.right(*at, money(n), face, 17.0, if n == 0 { p.dim } else { p.ink });
            }
            let income = parts.iter().sum::<i64>();
            let tone = match income {
                0 => Tone::Plain,
                1.. => Tone::Good,
                _ => Tone::Poor,
            };
            row.right(ends[7], money(income), Face::Bold, 18.0, p.tone(tone));
        };
        for n in ours {
            let a = Account::of(&self.county.towns[n]);
            let mut row = pen.row(ui, 38.0);
            let name = row.left(0.0, &self.villages[n].name, Face::Bold, 18.0, p.ink).interact(Sense::click());
            if name.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Go there").clicked() {
                go = Some(n);
            }
            line(&mut row, &a, Face::Text);
            sum = sum.and(a);
        }
        let mut row = pen.bare_row(ui, 42.0);
        row.left(0.0, "All together", Face::Bold, 18.0, p.ink);
        line(&mut row, &sum, Face::Bold);
        if let Some(n) = go {
            self.go_to(n);
        }
    }

    /// What the treasury gained or lost yesterday, and out of what.
    pub(super) fn yesterday(&self) -> (i64, String) {
        let sum = |of: fn(&Books) -> u32| self.ours().map(|t| i64::from(of(&t.books()))).sum::<i64>();
        let parts = [("sales", sum(|b| b.sales)), ("savings tax", sum(|b| b.tax)), ("merchants", sum(|b| b.sold) - sum(|b| b.bought)), ("salaries", -sum(|b| b.paid))];
        let said = parts.iter().filter(|(_, n)| *n != 0).map(|(what, n)| format!("{} {what}", signed(*n)));
        (parts.iter().map(|x| x.1).sum(), said.collect::<Vec<_>>().join("\n"))
    }

    /// A banner for each of the player's towns, from the left, in a row that can be moved along if there are too many for it.
    fn banners(&mut self, ctx: &Context, pen: Pen, right: f32) {
        let k = pen.k;
        let screen = ctx.content_rect();
        // Where there is no room beside the clock, they hang under it.
        let drop = drop(ctx, k);
        let top = screen.top() + drop * k;
        let to = if drop > 0.0 { screen.right() } else { right } - 14.0 * k;
        let from = screen.left() + (PANEL + 14.0) * k;
        let step = BANNER * k;
        let whole = self.ours().count() as f32 * step;
        let arrow = 24.0 * k;
        let too_many = whole > to - from;
        // Whole banners only, so that none is cut off at rest.
        let room = if too_many { (((to - from - 2.0 * arrow) / step).floor() * step).max(step) } else { whole };
        let start = if too_many { from + arrow } else { from };
        let turned = (!self.desk.away).then_some(self.here);
        let unfurl = turned.filter(|_| self.desk.unfurled != turned);
        self.desk.unfurled = turned;
        let mut go = None;
        let high = (CLOTH.y + 34.0) * k;
        let id = Id::unique("banners");
        let mut push = 0.0;
        if too_many {
            for (sign, x, way) in [("‹", from, -1.0), ("›", start + room, 1.0)] {
                fixed(ctx, sign, Align2::LEFT_TOP, pos2(x, top + 12.0 * k), vec2(arrow, 34.0 * k), |ui, rect| {
                    let response = ui.interact(rect, ui.scope_id().with("push"), Sense::click()).on_hover_text("More towns (or scroll)");
                    chip(ui.painter(), pen, rect.shrink2(vec2(2.0 * k, 0.0)), response.hovered());
                    pen.text(ui.painter(), rect.center(), Align2::CENTER_CENTER, sign, Face::Bold, 22.0, THREAD);
                    if response.clicked() {
                        push = way * step * 2.0;
                    }
                });
            }
        }
        egui::Area::new(id).fixed_pos(pos2(start, top)).movable(false).constrain(false).show(ctx, |ui| {
            ui.set_max_size(vec2(room, high));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            // The wheel moves the row, which only goes sideways.
            ui.style_mut().always_scroll_the_only_direction = true;
            let bar = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
            egui::ScrollArea::horizontal().id_salt("row").scroll_bar_visibility(bar).max_width(room).show(ui, |ui| {
                if push != 0.0 {
                    ui.scroll_with_delta(vec2(-push, 0.0));
                }
                ui.horizontal(|ui| {
                    for (n, (v, t)) in self.villages.iter().zip(&self.county.towns).enumerate() {
                        if !self.county.is_players(n) {
                            continue;
                        }
                        let (rect, response) = ui.allocate_exact_size(vec2(step, high), Sense::click());
                        let hard = is_hard(t);
                        banner(ui.painter(), pen.dressed(v.dress), rect, &v.name, Flown { on: turned == Some(n), hot: response.hovered(), hard, cloth: self.realm_colour() });
                        if unfurl == Some(n) {
                            response.scroll_to_me(Some(egui::Align::Center));
                        }
                        let how = if t.population() == 0 { "Nobody lives here".to_string() } else { format!("{}, {}% happy", many(t.population(), "person", "people"), t.happiness().get() / 10) };
                        let loyal = self.county.loyalty(n).map_or(String::new(), |l| format!(", {}% loyal", l.get() / 10));
                        let loyal = if self.county.crown().is_some() && n == self.county.seat() { ", your capital".into() } else { loyal };
                        let worry = if hard { "\nLife is too hard there" } else { "" };
                        if response.on_hover_text(format!("{how}{loyal}{worry}\nV: the next town")).clicked() {
                            go = Some(n);
                        }
                    }
                });
            });
        });
        if let Some(n) = go {
            self.go_to(n);
        }
    }

    /// The time of year, how fast the days go by, and the buttons always at hand. Gives its left
    /// edge.
    fn desk_clock(&mut self, ctx: &Context, pen: Pen) -> f32 {
        let (k, p) = (pen.k, pen.p);
        let screen = ctx.content_rect();
        let (side, step) = (32.0 * k, 38.0 * k);
        let has_cards = self.shows_ambitions() || self.table.is_some();
        let speeds = self.speeds();
        // Starting and ending turns takes a wide one, last from the left.
        let turn = if self.is_by_turns() { 112.0 * k } else { 0.0 };
        let has_realm = self.county.rank() > Rank::Town;
        let has_others = !self.others.known.is_empty();
        let buttons = speeds.len() + 3 + usize::from(has_cards) + usize::from(has_realm) + usize::from(has_others);
        // Wide enough for any time of year, or the buttons would move.
        let size = vec2(196.0 * k + buttons as f32 * step + turn + 10.0 * k, 70.0 * k);
        let day = self.today();
        fixed(ctx, "clock", Align2::RIGHT_TOP, screen.right_top(), size, |ui, rect| {
            let painter = ui.painter().clone();
            let past = FRAME * k;
            let inside = pen.frame(&painter, Rect::from_min_max(rect.min - vec2(0.0, past), rect.max + vec2(past, 0.0)));
            pen.surface(&painter, inside, Stuff::Paper);
            let y = rect.top() + 32.0 * k;
            let said = pen.text(&painter, pos2(rect.left() + 22.0 * k, y), Align2::LEFT_CENTER, time_of_year(day), Face::Title, 21.0, p.ink);
            if ui.interact(said, ui.scope_id().with("day"), Sense::click()).on_hover_text(self.day_hint()).clicked() {
                self.turn_report();
            }
            let first = rect.right() - 10.0 * k - turn - buttons as f32 * step + side / 2.0;
            if turn > 0.0 {
                let size = vec2(turn, side);
                self.turn_button(ui, pen, Rect::from_min_size(pos2(rect.right() - 10.0 * k - turn, y - side / 2.0), size));
            }
            let button = |n: usize, on: bool, hint: &str| {
                let at = Rect::from_center_size(pos2(first + n as f32 * step, y), Vec2::splat(side));
                let response = ui.interact(at, ui.scope_id().with(("button", n)), Sense::click()).on_hover_text(hint);
                let fill = if on { p.chosen.fill } else if response.hovered() { p.note.fill } else { p.button };
                painter.rect(at, 2.0 * k, fill, Stroke::new(pen.pixel(), p.button_edge), egui::StrokeKind::Inside);
                (at, if on { p.chosen.text } else { p.ink }, response.clicked())
            };
            let (at, ink, clicked) = button(0, !self.is_running(), "Pause, or go on (Space)");
            for x in [-4.5, 4.5] {
                painter.rect_filled(Rect::from_center_size(at.center() + vec2(x * k, 0.0), vec2(4.0, 14.0) * k), 0.0, ink);
            }
            if clicked {
                self.pause_or_go_on();
            }
            for (n, speed) in speeds.iter().enumerate() {
                let (at, ink, clicked) = button(n + 1, self.is_running() && self.speed == n, &format!("Speed ({})", n + 1));
                pen.text(&painter, at.center(), Align2::CENTER_CENTER, format!("{speed:.0}×"), Face::Bold, 15.5, ink);
                if clicked {
                    self.go_on(n);
                }
            }
            let mut n = speeds.len() + 1;
            let mut pressed = |on: bool, icon: Icon, hint: &str| {
                let (at, _, clicked) = button(n, on, hint);
                pen.icon(&painter, at.shrink(3.0 * k), icon);
                n += 1;
                clicked
            };
            if pressed(self.labels, Icon::Sign, "The names over the world (N). Without them, point at a building to see its name") {
                self.labels = !self.labels;
            }
            if has_cards && pressed(self.shows_ambitions(), Icon::Cards, "Your secret ambitions (C)") {
                self.turn_up_ambitions();
            }
            if has_realm && pressed(self.has_moment(), Icon::Loyalty, "Your towns together: their name, colours, dues and more") {
                self.show_moment(Moment::Choices);
            }
            if has_others && pressed(self.others.open, Icon::Community, "Who plays") {
                self.others.open = !self.others.open;
            }
            if pressed(self.settings, Icon::Cog, "Settings") {
                self.settings = !self.settings;
                self.put_ambitions_down();
            }
        });
        screen.right() - size.x
    }

    fn desk_tabs(&mut self, ctx: &Context, pen: Pen, bottom: f32, notes: &[Note]) {
        let k = pen.k;
        let screen = ctx.content_rect();
        let here: Vec<Page> = if self.desk.away { &FAR_TABS[..] } else { &Page::TABS[..] }.iter().copied().filter(|p| self.has_window(*p)).collect();
        let top = screen.top() + TABS_TOP * k;
        // Closer together where there is less room.
        let step = ((bottom - top - 8.0 * k) / here.len() as f32).clamp(44.0 * k, 70.0 * k);
        let high = (step - 6.0 * k).min(TAB.y * k);
        let size = vec2((TAB.x + TAB_OUT) * k, step * here.len() as f32);
        let mut toggle = None;
        let amiss = notes.iter().any(|n| n.tone == Tone::Poor);
        fixed(ctx, "tabs", Align2::LEFT_TOP, pos2(screen.left(), top), size, |ui, rect| {
            for (n, page) in here.into_iter().enumerate() {
                let on = self.is_open(page);
                let out = if on { TAB_OUT * k } else { 0.0 };
                let tab = Rect::from_min_size(pos2(rect.left(), rect.top() + n as f32 * step), vec2(TAB.x * k + out, high));
                let (name, icon, _) = page.looks();
                let response = ui.interact(tab, ui.scope_id().with(name), Sense::click());
                ribbon(ui.painter(), pen, tab, page, on, response.hovered());
                let y = tab.center().y;
                pen.icon(ui.painter(), Rect::from_center_size(pos2(rect.left() + 32.0 * k + out, y), Vec2::splat(32.0 * k)), icon);
                let ink = if on { pen.p.ink } else { THREAD };
                pen.text(ui.painter(), pos2(rect.left() + 56.0 * k + out, y), Align2::LEFT_CENTER, name, Face::Bold, 19.5, ink);
                let corner = tab.right_top() + vec2(-3.0, 5.0) * k;
                if page == Page::Chronicle && amiss && !on {
                    pen.alarm(ui.painter(), corner);
                } else if page == Page::Chronicle && self.desk.news && !on {
                    ui.painter().circle(corner, 9.0 * k, GOLD_LINE, Stroke::new(pen.pixel(), pen.p.line));
                } else if page == Page::Stores && self.known_goods().into_iter().any(|g| self.runs_out(g)) {
                    pen.alarm(ui.painter(), corner);
                }
                if response.clicked() {
                    toggle = Some((page, on));
                }
            }
        });
        match toggle {
            Some((page, true)) => self.close_page(page),
            Some((page, false)) => self.open_page(page),
            None => {}
        }
    }

    fn has_window(&self, page: Page) -> bool {
        if self.desk.away {
            return page == Page::Realm || self.is_at_all() && self.page_is_here(page);
        }
        self.page_is_here(page) && (page != Page::Work || self.is_ours())
    }

    fn is_open(&self, page: Page) -> bool {
        if self.desk.away { &self.desk.far } else { &self.desk.windows }.contains(&page)
    }

    fn close_page(&mut self, page: Page) {
        let open = if self.desk.away { &mut self.desk.far } else { &mut self.desk.windows };
        open.retain(|p| *p != page);
    }

    /// `floor` is where the drawer begins.
    fn windows(&mut self, ctx: &Context, pen: Pen, floor: f32, notes: &[Note]) {
        self.desk.news &= !self.is_open(Page::Chronicle);
        let room = ctx.content_rect().width() / pen.k;
        let mut x = WINDOW.x;
        let all = if self.desk.away { self.desk.far.clone() } else { self.desk.windows.clone() };
        for (n, page) in all.into_iter().enumerate() {
            if !self.has_window(page) || !self.is_open(page) {
                continue;
            }
            let wide = match page {
                Page::Work if !self.desk.away => 610.0,
                Page::Stores => 582.0,
                Page::Chronicle => 460.0,
                Page::Realm => 850.0,
                _ => 500.0,
            };
            let title = match page {
                Page::Work if self.desk.away => "Goods and work",
                Page::Work => "Work and pay",
                _ => page.looks().0,
            };
            // Beside the others while there is room, and then over them.
            let at = if x + wide < room { vec2(x, WINDOW.y) } else { WINDOW + NEXT_WINDOW * n as f32 };
            x += wide + 10.0;
            if window(ctx, pen, page, title, Place { at, wide, floor }, |ui| self.window_page(ui, pen, page, notes)) {
                self.close_page(page);
            }
        }
    }

    fn window_page(&mut self, ui: &mut Ui, pen: Pen, page: Page, notes: &[Note]) {
        let small = pen.at(pen.k * PAGE);
        match page {
            Page::Stores => self.stores(ui, pen),
            Page::Work if !self.desk.away => {
                small.space(ui, 6.0);
                self.keepers_strip(ui, small, page);
                self.work(ui, small, false);
            }
            _ => self.page_of(ui, small, page, notes),
        }
        small.space(ui, 10.0);
    }

    /// Whether there is or soon will be none of a good that is used.
    fn runs_out(&self, g: Good) -> bool {
        runs_short(self.town(), g)
    }

    /// What the town holds, on shelves.
    fn stores(&mut self, ui: &mut Ui, pen: Pen) {
        let t = self.town();
        let mut all: Vec<Store> = Vec::new();
        let goods = self.known_goods();
        for g in goods.iter().copied() {
            let (made, used) = t.flow(g);
            let (has, net) = (t.stock().get(g), i64::from(made) - i64::from(used));
            let rots = match g.spoils() {
                0 => String::new(),
                n => format!(", of which {} went bad: {}.{}% of the stock does each day", t.spoils(g) / 1000, n / 10, n % 10),
            };
            let (left, tone) = lasts(has, net);
            let left = if net < 0 { format!("It lasts {left} like this. ") } else { String::new() };
            let hint = format!("{made} made, {used} used{rots}. {left}\nThe price rises when what there is would last less than {FAIR_DAYS} days, and falls when it would last longer");
            all.push(Store { icon: good_icon(g), name: good_name(g), has, net, price: Some(t.price(g)), poor: tone == Tone::Poor, hint });
        }
        if t.has(Resource::Hunt) {
            let hint = format!("The meat still running about in the woods of this parcel, {HUNT_FULL} at most. What grows back, less what the hunters kill");
            all.push(Store { icon: Icon::Hunt, name: "Game", has: t.hunt(), net: i64::from(t.hunt_flow()), price: None, poor: t.hunt_lasts().is_some(), hint });
        }
        let mut turned = None;
        shelves(ui, pen, all.len(), 118.0, |ui, n, cell| {
            let s = &all[n];
            let label = shelf(ui.painter(), pen, cell, s.icon, Color32::WHITE, 62.0);
            let (k, p) = (pen.k, pen.p);
            let painter = ui.painter();
            let (left, right) = (label.left() + 10.0 * k, label.right() - 9.0 * k);
            let rows = [label.top() + 16.0 * k, label.top() + 39.0 * k];
            let ink = if s.poor { p.tone(Tone::Poor) } else { p.ink };
            pen.text(painter, pos2(left, rows[0]), Align2::LEFT_CENTER, s.name, Face::Text, 17.0, ink);
            pen.text(painter, pos2(right, rows[0]), Align2::RIGHT_CENTER, s.has, Face::Bold, 18.0, ink);
            if let Some(price) = s.price {
                pen.icon(painter, Rect::from_center_size(pos2(left + 7.0 * k, rows[1]), Vec2::splat(16.0 * k)), Icon::Coin);
                pen.text(painter, pos2(left + 19.0 * k, rows[1]), Align2::LEFT_CENTER, coins(price), Face::Text, 16.5, p.dim);
            }
            pen.change(painter, pos2(right, rows[1]), s.net, &s.net.unsigned_abs().to_string(), 17.0);
            if s.poor {
                pen.alarm(painter, cell.right_top() + vec2(-15.0, 15.0) * k);
            }
            let response = ui.interact(cell, ui.scope_id().with(("store", n)), Sense::click()).on_hover_text(&s.hint);
            let Some(good) = goods.get(n) else { return };
            if self.shares.is_open(*good) {
                painter.rect_stroke(cell, 0.0, Stroke::new(3.0 * k, GOLD_LINE), egui::StrokeKind::Inside);
            }
            if response.clicked() {
                turned = Some(*good);
            }
        });
        if let Some(good) = turned {
            self.shares.turn_to(good);
        }
        let small = pen.at(pen.k * PAGE);
        match goods.into_iter().find(|g| self.shares.is_open(*g)) {
            Some(good) => {
                small.space(ui, 8.0);
                small.band(ui, &format!("Where the {} goes", good_name(good).to_lowercase()), Part::Goods);
                self.shares_of(ui, small, good);
            }
            None => _ = small.words(ui, ledger::WHERE_IT_GOES, Face::Italic, 16.0, small.p.dim),
        }
    }

    /// The buildings, at the bottom of the window. Gives how far up it reaches.
    fn drawer(&mut self, ctx: &Context, pen: Pen) -> f32 {
        let (k, p) = (pen.k, pen.p);
        let screen = ctx.content_rect();
        let cell = 124.0;
        // Two shelves, or one where the window is low.
        let two = screen.height() > (TABS_TOP + 6.0 * 50.0 + HEAD + 2.0 * cell) * k;
        let body = if self.desk.folded { 0.0 } else { cell * if two { 2.0 } else { 1.0 } };
        let size = vec2(PANEL, HEAD + FRAME + body) * k;
        let mut pick = None;
        let mut scouts = false;
        fixed(ctx, "drawer", Align2::LEFT_BOTTOM, screen.left_bottom(), size, |ui, rect| {
            let painter = ui.painter().clone();
            let past = FRAME * k;
            let inside = pen.frame(&painter, Rect::from_min_max(rect.min - vec2(past, 0.0), rect.max + vec2(0.0, past)));
            pen.surface(&painter, inside, Stuff::Paper);
            let head = Rect::from_min_size(inside.min, vec2(inside.width(), HEAD * k));
            pen.heading(&painter, head);
            let y = head.top() + 22.0 * k;
            pen.text(&painter, pos2(rect.left() + 20.0 * k, y), Align2::LEFT_CENTER, "Buildings", Face::Title, 30.0, p.banner.text);
            let fold = Rect::from_center_size(pos2(inside.right() - 26.0 * k, y), Vec2::splat(26.0 * k));
            let response = ui.interact(fold, ui.scope_id().with("fold"), Sense::click()).on_hover_text("Fold the buildings away, or out (B)");
            chip(&painter, pen, fold, response.hovered());
            let way = if self.desk.folded { -1.0 } else { 1.0 };
            painter.line([vec2(-5.0, -2.5 * way), vec2(0.0, 2.5 * way), vec2(5.0, -2.5 * way)].map(|c| fold.center() + c * k).to_vec(), Stroke::new(2.5 * k, THREAD));
            if response.clicked() {
                self.desk.folded = !self.desk.folded;
            }
            // Always at hand, also while it is folded.
            let mut x = fold.left() - 10.0 * k;
            if self.has_scouts() {
                let (name, hint) = self.scouts_hint();
                let galley = painter.layout_no_wrap(name.into(), pen.font(Face::Bold, 16.5), THREAD);
                let wide = galley.size().x + 16.0 * k;
                let at = Rect::from_min_size(pos2(x - wide, y - 15.0 * k), vec2(wide, 30.0 * k));
                let response = ui.interact(at, ui.scope_id().with("scouts"), Sense::click()).on_hover_text(hint);
                chip(&painter, pen, at, response.hovered());
                painter.galley(pos2(at.left() + 8.0 * k, y - galley.size().y / 2.0), galley, THREAD);
                scouts = response.clicked();
                x = at.left() - 8.0 * k;
            }
            for (tool, icon, name, hint) in [
                (Tool::Demolish, Icon::Pick, "Demolish", "Take a building down".to_string()),
                (Tool::Found, Icon::Connection, "Found a town", format!("In a parcel next to this one, or by boat on a far shore if there is a dock here. {} go there, and build a new life with 2 houses and no meat. A boat takes {BOAT_WOOD} wood more", founding_cost())),
            ] {
                let galley = painter.layout_no_wrap(name.into(), pen.font(Face::Bold, 16.5), THREAD);
                let wide = galley.size().x + 42.0 * k;
                let at = Rect::from_min_size(pos2(x - wide, y - 15.0 * k), vec2(wide, 30.0 * k));
                let response = ui.interact(at, ui.scope_id().with(name), Sense::click()).on_hover_text(hint);
                chip(&painter, pen, at, response.hovered());
                if self.tool == Some(tool) {
                    painter.rect_stroke(at, 0.0, Stroke::new(pen.pixel(), GOLD_LINE), egui::StrokeKind::Inside);
                }
                pen.icon(&painter, Rect::from_center_size(pos2(at.left() + 18.0 * k, y), Vec2::splat(24.0 * k)), icon);
                painter.galley(pos2(at.left() + 34.0 * k, y - galley.size().y / 2.0), galley, THREAD);
                if response.clicked() {
                    pick = Some(tool);
                }
                x = at.left() - 8.0 * k;
            }
            if !self.desk.folded {
                let mut body = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(inside.left(), head.bottom()), pos2(inside.right(), rect.bottom()))));
                body.spacing_mut().item_spacing = Vec2::ZERO;
                egui::ScrollArea::vertical().id_salt(("buildings", self.here)).auto_shrink(false).show(&mut body, |ui| {
                    self.keepers_strip(ui, pen.at(k * PAGE), Page::Building);
                    pick = pick.or(self.building_cells(ui, pen, cell));
                });
            }
        });
        if scouts {
            self.send_or_find_scouts();
        }
        if let Some(tool) = pick {
            self.put_scouts_away();
            self.pick_up(tool);
        }
        screen.bottom() - size.y
    }

    fn building_cells(&self, ui: &mut Ui, pen: Pen, high: f32) -> Option<Tool> {
        let mut pick = None;
        let mut kinds = BuildingKind::ALL.to_vec();
        kinds.sort_by_key(|k| k.stage() > Stage::Peasants);
        shelves(ui, pen, kinds.len(), high, |ui, n, cell| {
            let (k, p, kind) = (pen.k, pen.p, kinds[n]);
            let why = self.why_not_build(kind);
            let on = self.tool == Some(Tool::Build(kind));
            let response = ui.interact(cell, ui.scope_id().with(("kind", n)), Sense::click());
            let tint = if why.is_empty() { Color32::WHITE } else { Color32::from_white_alpha(110) };
            let label = shelf(ui.painter(), pen, cell, ledger::building_icon(kind), tint, 60.0);
            let (mut ink, mut under) = (p.ink, p.dim);
            if on {
                ui.painter().rect_filled(label, 0.0, p.chosen.fill);
                (ink, under) = (p.chosen.text, p.chosen.text);
            } else if response.hovered() {
                ui.painter().rect_filled(label, 0.0, p.note.fill);
            }
            if on || response.hovered() {
                ui.painter().rect_stroke(cell, 0.0, Stroke::new(pen.pixel(), GOLD_LINE), egui::StrokeKind::Inside);
            }
            let name = if kind == BuildingKind::Urban { "Urbanise" } else { building_name(kind) };
            let left = label.left() + 9.0 * k;
            pen.text(ui.painter(), pos2(left, label.top() + 14.0 * k), Align2::LEFT_CENTER, name, Face::Bold, 16.5, ink);
            if let Some(why) = why.first() {
                if !on {
                    under = p.tone(Tone::Poor);
                }
                let galley = ui.painter().layout(why.short.clone(), pen.font(Face::Text, 15.0), under, label.width() - 14.0 * k);
                let painter = ui.painter().with_clip_rect(label.intersect(ui.clip_rect()));
                painter.galley(pos2(left, label.top() + 25.0 * k), galley, under);
            } else {
                let mut x = left;
                let y = label.top() + 41.0 * k;
                for (icon, n) in [(Icon::Wood, kind.wood()), (Icon::Stone, kind.stone()), (Icon::Hammer, kind.labour())] {
                    if n > 0 {
                        pen.icon(ui.painter(), Rect::from_center_size(pos2(x + 9.0 * k, y), Vec2::splat(20.0 * k)), icon);
                        x = pen.text(ui.painter(), pos2(x + 21.0 * k, y), Align2::LEFT_CENTER, n, Face::Text, 16.0, under).right() + 7.0 * k;
                    }
                }
            }
            let response = response.on_hover_text(format!("{}\nIt takes {}", building_hint(kind), ledger::price(kind)));
            if response.clicked() {
                pick = Some(Tool::Build(kind));
            }
        });
        pick
    }

    /// The worst of what is amiss, under the clock. All of it is in the chronicle.
    fn slips(&mut self, ctx: &Context, pen: Pen, notes: &[Note]) {
        let k = pen.k;
        // With a tool in hand, the card for it says what was refused.
        let refused = usize::from(self.refusal.is_some());
        let said = if self.tool.is_some() { refused } else { 0 };
        let worst: Vec<&Note> = notes.iter().enumerate().skip(said).filter(|(n, note)| note.tone == Tone::Poor || *n < refused).map(|n| n.1).take(2).collect();
        // From afar there is only what the others do.
        let letter = self.letter().filter(|_| !self.desk.away).map(|text| Note { tone: Tone::Plain, icon: Icon::Read, text: text.into(), hint: "Read the report. It is also there when you click the date".into() });
        let mut others = self.news_notes();
        others.extend(self.others_notes());
        if worst.is_empty() && letter.is_none() && others.is_empty() {
            return;
        }
        let (mut open, mut read) = (false, false);
        egui::Area::new(Id::unique("slips")).anchor(Align2::RIGHT_TOP, vec2(-EDGE, under_clock(ctx, k)) * k).movable(false).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0 * k;
            for (n, note) in letter.iter().chain(&others).chain(worst).enumerate() {
                let p = pen.p;
                let wide = 366.0 * k;
                let galley = ui.painter().layout(note.text.clone(), pen.font(Face::Text, 17.0), p.ink, wide - 66.0 * k);
                let (rect, response) = ui.allocate_exact_size(vec2(wide, (galley.size().y + 18.0 * k).max(42.0 * k)), Sense::click());
                pen.shadow(ui.painter(), rect);
                pen.surface(ui.painter(), rect, Stuff::Paper);
                ui.painter().rect_stroke(rect, 0.0, Stroke::new(pen.pixel(), p.line), egui::StrokeKind::Inside);
                pen.icon(ui.painter(), Rect::from_center_size(pos2(rect.left() + 28.0 * k, rect.center().y), Vec2::splat(32.0 * k)), note.icon);
                if note.tone == Tone::Poor {
                    pen.alarm(ui.painter(), rect.left_top() + vec2(2.0, 4.0) * k);
                }
                ui.painter().galley(pos2(rect.left() + 52.0 * k, rect.center().y - galley.size().y / 2.0), galley, p.ink);
                let hint = if note.hint.is_empty() { "Open the chronicle" } else { &note.hint };
                let clicked = response.on_hover_text(hint).clicked();
                if n == 0 && letter.is_some() { read |= clicked } else { open |= clicked }
            }
        });
        if read {
            self.turn_report();
        }
        if open {
            self.open_page(Page::Chronicle);
        }
    }

    /// What the land below has, and which towns a new one there would be joined to.
    fn land_card(&mut self, ctx: &Context, pen: Pen) {
        let Some(land) = self.desk.land.as_ref().filter(|_| self.over_land().is_some()) else { return };
        let p = pen.p;
        if self.desk.view.is_some_and(|v| !self.knows(v.middle)) {
            card(ctx, pen, "unseen", Align2::RIGHT_BOTTOM, vec2(-EDGE, -(MAP + 2.0 * EDGE)), 340.0, |ui| {
                heading(ui, pen, "", "Unknown land", p.ink);
                pen.space(ui, 8.0);
                pen.words(ui, "Nobody of yours has been here. Scouts can go and see what there is: a town sends them from the bar with its buildings.", Face::Text, 18.0, p.ink);
                pen.space(ui, 12.0);
            });
            return;
        }
        let village = |settlement: &usize| self.villages.iter().position(|v| v.settlement == *settlement);
        let beside: Vec<usize> = land.beside.iter().filter_map(village).collect();
        let title = match land.town.as_ref().and_then(village) {
            Some(k) => format!("{}'s land", self.villages[k].name.trim_end_matches(NEIGHBOUR)),
            None => "Free land".into(),
        };
        let from = beside.iter().copied().find(|k| self.county.is_players(*k)).or_else(|| {
            // Past the neighbour, from a town of the player's next to them.
            let next_to = |k: &usize| self.county.is_players(*k) && beside.iter().any(|b| self.county.road(*k, *b).is_some());
            (0..self.villages.len()).find(next_to)
        });
        let middle = self.desk.view.map_or(DVec2::ZERO, |v| v.middle);
        let mut found = false;
        card(ctx, pen, "land", Align2::RIGHT_BOTTOM, vec2(-EDGE, -(MAP + 2.0 * EDGE)), 340.0, |ui| {
            heading(ui, pen, "", &title, p.ink);
            pen.space(ui, 8.0);
            pen.words(ui, format!("{} climate", land.climate.name()), Face::Italic, 18.0, p.dim);
            let soil = land.has.soil();
            let mut row = pen.row(ui, 36.0);
            row.icon(0.0, Icon::Grain);
            row.left(42.0, capital(soil_name(soil)), Face::Text, 19.0, p.ink);
            let end = row.width();
            row.right(end, soil_gives(soil), Face::Italic, 16.0, p.dim);
            let has: Vec<Resource> = Resource::ALL.into_iter().filter(|r| land.has.has(*r)).collect();
            for r in &has {
                let mut row = pen.row(ui, 36.0);
                row.icon(0.0, resource_icon(*r));
                row.left(42.0, capital(resource_name(*r)), Face::Text, 19.0, p.ink);
                let end = row.width();
                row.right(end, for_what(*r), Face::Italic, 16.0, p.dim);
            }
            if has.is_empty() {
                pen.words(ui, "No resources", Face::Text, 19.0, p.ink);
            }
            pen.space(ui, 10.0);
            if land.town.is_some() {
                return;
            }
            pen.words(ui, "A town here would be joined to", Face::Bold, 18.0, p.ink);
            for b in &beside {
                let v = &self.villages[*b];
                let mut row = pen.row(ui, 36.0);
                row.icon(0.0, Icon::Connection);
                row.left(42.0, &v.name, Face::Text, 19.0, p.ink);
                let end = row.width();
                row.right(end, format!("{:.1} km", v.hearth.distance(middle) / 1000.0), Face::Text, 18.0, p.dim).on_hover_text("As the crow flies: the road is longer");
            }
            if beside.is_empty() {
                pen.words(ui, "none: no town borders on this land yet.", Face::Text, 18.0, p.ink);
            } else {
                // Where one can go on to from those.
                let on = |k: &usize| !beside.contains(k) && beside.iter().any(|b| self.county.way(*b, *k).is_some());
                let further = (0..self.villages.len()).filter(on).count() as u32;
                if further > 0 {
                    pen.words(ui, format!("and by road or boat to {further} more"), Face::Italic, 17.0, p.dim);
                }
            }
            if let Some(from) = from.filter(|_| !beside.is_empty()) {
                pen.space(ui, 10.0);
                let mut row = pen.bare_row(ui, 38.0);
                let wide = row.width();
                let text = format!("Found a town from {}", self.villages[from].name);
                found = row.put(0.0, vec2(wide, 36.0), Button::new(pen.rich(text, Face::Bold, 18.0))).on_hover_text(format!("It takes {}", founding_cost())).clicked();
            }
            pen.space(ui, 14.0);
        });
        if let (true, Some(from)) = (found, from) {
            self.turn_to(from);
            self.desk.away = false;
            self.pick_up(Tool::Found);
        }
    }

    /// The whole world, with the towns and what the camera shows. A click goes there.
    fn minimap(&mut self, ctx: &Context, pen: Pen) {
        let veil = self.veil(ctx);
        let Some(map) = &self.desk.map else { return };
        let k = pen.k;
        let screen = ctx.content_rect();
        let long = map.size_m.max_element();
        let size = vec2((map.size_m.x / long) as f32, (map.size_m.y / long) as f32) * MAP * k;
        let mut to = None;
        fixed(ctx, "map", Align2::RIGHT_BOTTOM, screen.right_bottom() - Vec2::splat(EDGE * k), size, |ui, rect| {
            let painter = ui.painter();
            let inside = pen.frame(painter, rect);
            painter.image(map.picture.id(), inside, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            let at = |p: DVec2| inside.min + vec2((p.x / map.size_m.x) as f32 * inside.width(), (p.y / map.size_m.y) as f32 * inside.height());
            let painter = painter.with_clip_rect(inside);
            self.view_on_map(&painter, inside, at);
            if let Some(veil) = veil {
                painter.image(veil, inside, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            }
            for p in self.scouts_at() {
                painter.circle(at(p), 3.5 * k, Color32::from_rgb(250, 235, 180), Stroke::new(1.0, Color32::BLACK));
            }
            for (n, v) in self.villages.iter().enumerate().filter(|(_, v)| self.knows(v.hearth)) {
                let (at, on) = (at(v.hearth), !self.desk.away && n == self.here);
                let cloth = v.dress.palette().banner.fill;
                let size = if on { 1.3 } else { 1.0 };
                if self.county.is_players(n) {
                    let pole = Stroke::new(1.5 * k, pen.p.line);
                    painter.line_segment([at, at - vec2(0.0, 13.0 * k * size)], pole);
                    let top = at - vec2(0.0, 13.0 * k * size);
                    let flag = [top, top + vec2(10.0, 3.5) * k * size, top + vec2(0.0, 7.0) * k * size];
                    painter.add(egui::Shape::convex_polygon(flag.to_vec(), cloth, Stroke::new(1.0, if on { GOLD_LINE } else { THREAD })));
                } else {
                    painter.circle(at, 3.5 * k, Color32::from_gray(150), Stroke::new(1.0, pen.p.line));
                }
            }
            if let Some(v) = &self.desk.view {
                painter.add(egui::Shape::closed_line(v.corners.map(at).to_vec(), Stroke::new(1.5 * k, Color32::WHITE)));
            }
            let response = ui.interact(inside, ui.scope_id().with("go"), Sense::click_and_drag()).on_hover_text("Click to go there");
            if let Some(p) = response.interact_pointer_pos().filter(|_| response.clicked() || response.dragged()) {
                let p = (p.clamp(inside.min, inside.max) - inside.min) / inside.size();
                to = Some(DVec2::new(f64::from(p.x), f64::from(p.y)) * map.size_m);
            }
        });
        if to.is_some() {
            self.desk.to_view = to;
        }
    }
}

/// A line of the balance sheet, of yesterday.
#[derive(Clone, Copy, Default)]
struct Account {
    people: u32,
    readers: u32,
    /// Of everybody together, in tenths of a percent.
    happy: u64,
    sales: i64,
    tax: i64,
    /// With merchants.
    trade: i64,
    paid: i64,
}

impl Account {
    fn of(t: &Town) -> Self {
        let b = t.books();
        let [sales, tax, sold, bought, paid] = [b.sales, b.tax, b.sold, b.bought, b.paid].map(i64::from);
        Self { people: t.population(), readers: t.educated(), happy: u64::from(t.happiness().get()) * u64::from(t.population()), sales, tax, trade: sold - bought, paid }
    }

    fn and(self, a: Self) -> Self {
        Self {
            people: self.people + a.people,
            readers: self.readers + a.readers,
            happy: self.happy + a.happy,
            sales: self.sales + a.sales,
            tax: self.tax + a.tax,
            trade: self.trade + a.trade,
            paid: self.paid + a.paid,
        }
    }

    /// On average, where a town counts for as much as it has people.
    fn happiness(&self) -> String {
        if self.people == 0 { "–".into() } else { format!("{}%", self.happy / u64::from(self.people) / 10) }
    }

    fn literacy(&self) -> String {
        if self.people == 0 { "–".into() } else { format!("{}%", self.readers * 100 / self.people) }
    }
}

struct Store {
    icon: Icon,
    name: &'static str,
    has: u32,
    net: i64,
    price: Option<u32>,
    poor: bool,
    hint: String,
}

/// How a banner hangs.
struct Flown {
    on: bool,
    hot: bool,
    hard: bool,
    /// Of the kingdom, if there is one.
    cloth: Option<Color32>,
}

/// Whether a town has none of a good that it uses, or soon will.
pub(super) fn runs_short(t: &Town, g: Good) -> bool {
    let (made, used) = t.flow(g);
    lasts(t.stock().get(g), i64::from(made) - i64::from(used)).1 == Tone::Poor
}

pub(super) fn is_phone(ctx: &Context) -> bool {
    ctx.content_rect().width() < NARROW
}

/// How far down the banners hang: from the top, or from under the clock.
fn drop(ctx: &Context, k: f32) -> f32 {
    // The clock with all its buttons, those of turns too.
    let clock = 622.0;
    let room = ctx.content_rect().width() / k - PANEL - clock;
    if room < 2.0 * BANNER + 76.0 { 74.0 } else { 0.0 }
}

/// Where there is room for a card under the clock.
pub(super) fn under_clock(ctx: &Context, k: f32) -> f32 {
    let drop = drop(ctx, k);
    if drop > 0.0 { drop + CLOTH.y + 42.0 } else { 84.0 }
}

/// A part of the screen that stays where it is.
pub(super) fn fixed(ctx: &Context, id: &str, corner: Align2, at: Pos2, size: Vec2, inside: impl FnOnce(&mut Ui, Rect)) {
    egui::Area::new(Id::unique(id)).pivot(corner).fixed_pos(at).movable(false).constrain(false).show(ctx, |ui| {
        // It takes the clicks, so that they do not fall through to the world.
        let (rect, _) = ui.allocate_exact_size(size, Sense::click_and_drag());
        inside(ui, rect);
    });
}

/// Where a window opens and how wide it is, and where the drawer begins on the screen.
struct Place {
    at: Vec2,
    wide: f32,
    floor: f32,
}

/// A window that can be moved about. True if it was closed.
fn window(ctx: &Context, pen: Pen, page: Page, title: &str, place: Place, body: impl FnOnce(&mut Ui)) -> bool {
    let k = pen.k;
    let screen = ctx.content_rect();
    let at = screen.min + place.at * k;
    let mut close = false;
    egui::Area::new(Id::unique("window").with(page as usize)).default_pos(at).movable(true).constrain_to(screen).show(ctx, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let edge = pen.pixel() * 3.0;
        let whole = place.wide * k;
        // As high as it was, or nothing before it has been measured.
        let id = ui.scope_id().with("high");
        let high = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
        let rect = Rect::from_min_size(ui.max_rect().min, vec2(whole, high));
        let inside = pen.frame(ui.painter(), rect);
        pen.surface(ui.painter(), inside, Stuff::Paper);
        let head = Rect::from_min_size(rect.min + Vec2::splat(edge), vec2(whole - 2.0 * edge, HEAD * k));
        pen.heading(ui.painter(), head);
        let y = head.top() + 22.0 * k;
        pen.text(ui.painter(), pos2(head.left() + 18.0 * k, y), Align2::LEFT_CENTER, title, Face::Title, 28.0, pen.p.banner.text);
        let cross = Rect::from_center_size(pos2(head.right() - 28.0 * k, y), Vec2::splat(26.0 * k));
        let top = head.bottom();
        // Not over the edge of the screen, wherever it has been moved, nor over the drawer.
        let over_drawer = rect.left() < screen.left() + PANEL * k && top + 150.0 * k < place.floor;
        let floor = if over_drawer { place.floor } else { screen.bottom() };
        let most = (floor - top - edge - 10.0 * k).clamp(150.0 * k, 540.0 * k);
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(head.left(), top), vec2(head.width(), most))).id_salt("body"));
        inner.spacing_mut().item_spacing = Vec2::ZERO;
        let shown = egui::ScrollArea::vertical().max_height(most).auto_shrink([false, true]).show(&mut inner, body);
        let now = head.height() + shown.content_size.y.min(shown.inner_rect.height()) + 2.0 * edge;
        if (now - high).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, now));
            ui.ctx().request_repaint();
        }
        ui.allocate_rect(Rect::from_min_size(rect.min, vec2(whole, now)), Sense::hover());
        // Last, to lie over the heading.
        let response = ui.interact(cross, ui.scope_id().with("close"), Sense::click()).on_hover_text("Close");
        chip(ui.painter(), pen, cross, response.hovered());
        pen.text(ui.painter(), cross.center(), Align2::CENTER_CENTER, "×", Face::Bold, 24.0, THREAD);
        close = response.clicked();
    });
    close
}

/// A dark button on a heading.
fn chip(painter: &egui::Painter, pen: Pen, at: Rect, hot: bool) {
    let fill = if hot { pen.p.hem.fill } else { pen.p.hem.fill.lerp_to_gamma(Color32::BLACK, 0.35) };
    painter.rect_filled(at, 3.0 * pen.k, fill);
    if hot {
        painter.rect_stroke(at, 3.0 * pen.k, Stroke::new(1.0, THREAD), egui::StrokeKind::Inside);
    }
}

/// A tab: a stitched ribbon out of the edge of the window, or of paper while its page is open.
fn ribbon(painter: &egui::Painter, pen: Pen, at: Rect, page: Page, on: bool, hot: bool) {
    let (k, px) = (pen.k, pen.pixel());
    let p = pen.p;
    let dye = p.dye(page.looks().2).tab.fill;
    pen.shadow(painter, at);
    painter.rect_filled(at, 0.0, p.line);
    let cloth = Rect::from_min_max(at.min + vec2(0.0, px), at.max - vec2(px, px));
    if on {
        pen.surface(painter, cloth, Stuff::Paper);
    } else {
        painter.rect_filled(cloth, 0.0, dye);
    }
    let under = Rect::from_min_max(pos2(cloth.left(), cloth.bottom() - 2.0 * px), cloth.max);
    painter.rect_filled(under, 0.0, Color32::from_black_alpha(if on { 30 } else { 60 }));
    let thread = if on { p.hem.fill } else if hot { GOLD_LINE } else { THREAD.gamma_multiply(0.75) };
    let seam = Rect::from_min_max(cloth.min - vec2(10.0 * k, -3.0 * px), cloth.max - vec2(3.0 * px, 4.5 * px));
    let round = [seam.left_top(), seam.right_top(), seam.right_bottom(), seam.left_bottom()];
    painter.extend(egui::Shape::dashed_line(&round, Stroke::new(px, thread), 7.0 * k, 5.0 * k));
}

/// Cells next to and under each other, with the wood between them.
fn shelves(ui: &mut Ui, pen: Pen, count: usize, high: f32, mut cell: impl FnMut(&mut Ui, usize, Rect)) {
    let wide = ui.available_width() / ACROSS as f32;
    let rows = count.div_ceil(ACROSS);
    let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * high * pen.k), Sense::hover());
    for n in 0..rows * ACROSS {
        let (x, y) = (n % ACROSS, n / ACROSS);
        let at = Rect::from_min_size(all.min + vec2(x as f32 * wide, y as f32 * high * pen.k), vec2(wide, high * pen.k));
        let gap = pen.pixel();
        ui.painter().rect_filled(at, 0.0, pen.p.frame);
        let within = Rect::from_min_max(at.min, at.max - vec2(if x + 1 < ACROSS { gap } else { 0.0 }, gap));
        if n < count {
            cell(ui, n, within);
        } else {
            pen.surface(ui.painter(), within, Stuff::Shelf);
        }
    }
}

/// Something on a shelf `high` high. Gives the slip of paper under it, to write on.
fn shelf(painter: &egui::Painter, pen: Pen, cell: Rect, icon: Icon, tint: Color32, high: f32) -> Rect {
    let (k, px) = (pen.k, pen.pixel());
    let board = cell.top() + high * k;
    let back = Rect::from_min_max(cell.min, pos2(cell.right(), board));
    pen.surface(painter, back, Stuff::Shelf);
    // It stands on the board.
    painter.rect_filled(Rect::from_min_max(pos2(cell.left(), board - 10.0 * k), pos2(cell.right(), board)), 0.0, THREAD.gamma_multiply(0.14));
    let middle = pos2(cell.center().x, board - 5.0 * k - 24.0 * k);
    painter.add(egui::Shape::ellipse_filled(pos2(middle.x, board - 5.0 * k), vec2(24.0, 3.5) * k, Color32::from_black_alpha(80)));
    pen.sharp_icon(painter, Rect::from_center_size(middle, Vec2::splat(48.0 * k)), icon, tint);
    let label = Rect::from_min_max(pos2(cell.left(), board), cell.max);
    pen.surface(painter, label, Stuff::Paper);
    painter.rect_filled(Rect::from_min_size(label.min, vec2(label.width(), px)), 0.0, pen.p.line);
    label
}

/// A pennant on its cord, with the town's name under it.
fn banner(painter: &egui::Painter, pen: Pen, at: Rect, name: &str, how: Flown) {
    let (k, px, p) = (pen.k, pen.pixel(), pen.p);
    let size = CLOTH * k + if how.on { vec2(4.0, 6.0) * k } else { Vec2::ZERO };
    let x = (at.center().x - size.x / 2.0).round();
    let cloth = Rect::from_min_size(pos2(x, at.top() + 6.0 * k), size);
    let cord = Stroke::new(1.5 * k, Color32::from_rgb(0xe6, 0xd6, 0xb0));
    painter.line_segment([pos2(at.left() + 12.0 * k, at.top()), cloth.left_top() + vec2(0.0, 2.0 * k)], cord);
    painter.line_segment([pos2(at.right() - 12.0 * k, at.top()), cloth.right_top() + vec2(0.0, 2.0 * k)], cord);
    // A pennant is two halves, as its end is cut in.
    let halves = |grown: f32, colour: Color32| {
        let r = cloth.expand(grown);
        let notch = pos2(r.center().x, r.bottom() - 9.0 * k);
        for side in [r.left(), r.right()] {
            let half = vec![pos2(side, r.top()), pos2(notch.x, r.top()), notch, pos2(side, r.bottom())];
            painter.add(egui::Shape::convex_polygon(half, colour, Stroke::NONE));
        }
    };
    halves(px + if how.on { px } else { 0.0 }, p.line);
    halves(if how.on { px } else { 0.0 }, if how.on || how.hot { GOLD_LINE } else { p.hem.fill });
    halves(-px, how.cloth.unwrap_or(p.banner.fill));
    let hem = cloth.shrink(px);
    pen.edging(&painter.with_clip_rect(Rect::from_min_max(hem.min, pos2(hem.right(), hem.top() + 12.0 * k)).intersect(painter.clip_rect())), hem.x_range(), hem.top() - px);
    let emblem = pos2(cloth.center().x, cloth.top() + 27.0 * k);
    painter.circle_filled(emblem, 12.5 * k, p.page);
    pen.icon(painter, Rect::from_center_size(emblem, Vec2::splat(20.0 * k)), Icon::Shelter);
    if how.hard {
        pen.alarm(painter, cloth.right_top() + vec2(1.0, 5.0) * k);
    }
    // Outlined, to be read on any ground.
    let font = |size: f32| pen.font(if how.on { Face::Bold } else { Face::Text }, size);
    let lay = |size: f32| painter.layout_no_wrap(name.to_string(), font(size), THREAD);
    let galley = lay(16.0);
    let most = at.width() - 5.0 * k;
    let galley = if galley.size().x > most { lay(16.0 * most / galley.size().x) } else { galley };
    let corner = pos2(at.center().x - galley.size().x / 2.0, at.top() + (CLOTH.y + 15.0) * k);
    let dark = Color32::from_rgb(0x2a, 0x15, 0x0c);
    for turn in 0..8 {
        let off = Vec2::angled(turn as f32 * std::f32::consts::TAU / 8.0) * 1.8 * k;
        painter.galley_with_override_text_color(corner + off, galley.clone(), dark);
    }
    painter.galley(corner, galley, THREAD);
}

pub(super) fn resource_icon(r: Resource) -> Icon {
    match r {
        Resource::Fish => Icon::Fish,
        Resource::Hunt => Icon::Hunt,
        Resource::Fruit => Icon::Fruit,
        Resource::Stone => Icon::Stone,
        Resource::Iron => Icon::Iron,
    }
}

/// What can be built where there is some.
pub(super) fn for_what(r: Resource) -> String {
    let kinds = BuildingKind::ALL.into_iter().filter(|k| k.needs() == Some(r));
    format!("for {}", kinds.map(|k| building_name(k).to_lowercase()).collect::<Vec<_>>().join(", "))
}

pub(super) fn capital(text: &str) -> String {
    let mut all = text.chars();
    all.next().map_or(String::new(), |c| c.to_uppercase().chain(all).collect())
}
