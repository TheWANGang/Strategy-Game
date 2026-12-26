//! The village's ledger: a page for each part of the game, the settings, and a card for the tool in
//! hand. It shows what `TownPlay` knows and turns clicks into orders. On a phone it lies open
//! beside the world with a clock over it; on a computer its pages are in windows (`desk.rs`).

use std::collections::BTreeMap;

use eframe::egui::{self, Align2, Button, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};

use sim::town::county::METRES_A_DAY;

use super::reasons::Reason;
use super::*;
use super::desk::{is_phone, under_clock};
use crate::saves::SHORT;
use crate::style::{self, Dress, Face, Icon, LEFT, Look, NARROW, Part, Pen, RIGHT, Row, Stuff, Style, Tone};

/// The size the ledger is drawn for (`Pen::k`).
const HIGH: f32 = 900.0;
pub(super) const WIDE: f32 = 548.0;
/// How far down the tabs start.
pub(super) const TABS: f32 = 122.0;
/// How far down the clock reaches, which lies over the ledger's edge.
const CLOCK: f32 = 72.0;
/// The clock's cells: pause, the speeds, then these three.
const NAMES: usize = SPEEDS.len() + 1;
const AMBITIONS: usize = NAMES + 1;
const SETTINGS: usize = AMBITIONS + 1;
const CELLS: usize = SETTINGS + 1;
/// How wide the card for the tool in hand is.
pub(super) const CARD: f32 = 360.0;
/// Over the goods.
pub(super) const WHERE_IT_GOES: &str = "Click a good to see where it goes, and to decide it.";
/// More at work or wanted than this is told in numbers and not scored.
const MOST_SCORED: u32 = 10;
/// How many notes the foot of a page has room for.
const FOOT_NOTES: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Page {
    People,
    Work,
    Stores,
    Building,
    Merchants,
    Hall,
    Chronicle,
    /// Of all the player's towns together, and only while none is turned to.
    Realm,
}

impl Page {
    /// In the ledger, where the stores are on the page of the work.
    pub(super) const ALL: [Self; 6] = [Self::People, Self::Work, Self::Building, Self::Merchants, Self::Hall, Self::Chronicle];
    /// On a computer, where the buildings have a drawer of their own.
    pub(super) const TABS: [Self; 6] = [Self::People, Self::Work, Self::Stores, Self::Merchants, Self::Hall, Self::Chronicle];

    pub(super) fn looks(self) -> (&'static str, Icon, Part) {
        match self {
            Self::People => ("People", Icon::Community, Part::People),
            Self::Work => ("Work", Icon::Tools, Part::Work),
            Self::Stores => ("Stores", Icon::Grain, Part::Goods),
            Self::Building => ("Building", Icon::Hammer, Part::Building),
            Self::Merchants => ("Merchants", Icon::Connection, Part::Merchants),
            Self::Hall => ("The Hall", Icon::Hall, Part::Hall),
            Self::Chronicle => ("Chronicle", Icon::Read, Part::Chronicle),
            Self::Realm => ("Balance sheet", Icon::Coin, Part::Goods),
        }
    }
}

/// In every note on people who have had enough.
pub(super) const LEAVES: &str = "leave in";

/// Something the player should know now.
pub(super) struct Note {
    pub(super) tone: Tone,
    pub(super) icon: Icon,
    pub(super) text: String,
    pub(super) hint: String,
}

/// On villages that nobody plays.
const ALONE: &str = "They look after themselves, with a treasury of their own. Merchants trade between you.";

/// What the player asked for that is not the village's to do.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asks {
    /// Let others join, or no more.
    pub company: bool,
    pub end: bool,
    pub tools: bool,
    /// Another game, from the start.
    pub anew: bool,
    /// The game before this one.
    pub back: bool,
}

fn scale(ctx: &egui::Context, look: Look) -> f32 {
    let room = ctx.content_rect().size();
    let k = (room.y / HIGH).min((room.x - 60.0) / WIDE).clamp(0.6, 1.3) * look.percent(ctx) as f32 / 100.0;
    // In steps, so that dragging the window's edge does not draw every glyph anew each time.
    (k * 20.0).floor() / 20.0
}

/// Whether somebody is at the mouse, the keys or the screen.
fn touches(i: &egui::InputState) -> bool {
    use egui::Event as E;
    let by_hand = |e: &E| matches!(e, E::Key { .. } | E::Text(_) | E::PointerButton { .. } | E::MouseWheel { .. } | E::Touch { .. } | E::Zoom(_));
    // Some mice say where they are also when they lie still.
    i.pointer.delta() != egui::Vec2::ZERO || i.events.iter().any(by_hand)
}

impl TownPlay {
    /// How much of the right of the window is covered now.
    pub fn covers(&self, ctx: &egui::Context) -> f32 {
        if self.open && is_phone(ctx) { self.wide } else { 0.0 }
    }

    /// Everything of the game that is not in the world.
    pub fn show(&mut self, ctx: &egui::Context, style: &Style, look: &mut Look) -> Asks {
        self.set_tempo(if self.is_shared() { Tempo::RealTime } else { look.tempo });
        let (dt, touched) = ctx.input(|i| (i.unstable_dt.min(1.0), touches(i)));
        self.watch(dt, touched);
        style.put_on(ctx, *look, self.dress(ctx));
        if !is_phone(ctx) {
            return self.show_desk(ctx, style.pen(style::scale(ctx, *look)), look);
        }
        let pen = style.pen(scale(ctx, *look));
        self.wide = WIDE * pen.k;
        let notes = self.notes_and_saving();
        let screen = ctx.content_rect();
        if self.open {
            let size = vec2(self.wide, screen.height());
            egui::Area::new(egui::Id::unique("ledger")).fixed_pos(pos2(screen.right() - size.x, screen.top())).movable(false).constrain(false).show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(size, Sense::click());
                pen.surface(ui.painter(), rect, Stuff::Paper);
                self.ledger(&mut ui.new_child(egui::UiBuilder::new().max_rect(rect)), pen, &notes);
                let edge = rect.left() + pen.p.width / 2.0;
                ui.painter().vline(edge, rect.y_range(), Stroke::new(pen.p.width, pen.p.line));
            });
        }
        self.tabs(ctx, pen, notes.iter().any(|n| n.tone == Tone::Poor));
        self.clock(ctx, pen);
        self.view_buttons(ctx, pen);
        self.players(ctx, pen);
        let asks = if self.settings { self.settings_card(ctx, pen, look) } else { Asks::default() };
        self.order_card(ctx, pen);
        if !self.scouts_card(ctx, pen) {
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

    pub(super) fn page_is_here(&self, page: Page) -> bool {
        match page {
            _ if self.is_private() => false,
            Page::Building => self.is_ours(),
            Page::Hall if self.is_at_all() => true,
            Page::Hall => self.is_ours() && self.town().hall().is_some(),
            _ => true,
        }
    }

    fn tabs(&mut self, ctx: &egui::Context, pen: Pen, urgent: bool) {
        let (k, p) = (pen.k, pen.p);
        let screen = ctx.content_rect();
        // They stand out from the ledger's left edge, or from the window's right one.
        let right = screen.right() - self.covers(ctx) + if self.open { p.width } else { 0.0 };
        let here: Vec<Page> = Page::ALL.into_iter().filter(|p| self.page_is_here(*p)).collect();
        let area = egui::Area::new(egui::Id::unique("ledger tabs")).pivot(Align2::RIGHT_TOP).fixed_pos(pos2(right, screen.top() + TABS * k));
        area.movable(false).constrain(false).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0 * k;
            for page in here {
                let (name, icon, part) = page.looks();
                // The stores are on it as well.
                let (name, icon) = if page == Page::Work { ("Goods & Work", Icon::Grain) } else { (name, icon) };
                let on = self.open && self.page == page;
                let cloth = if on { crate::style::Cloth { fill: p.page, text: p.ink } } else { p.dye(part).tab };
                let (_, rect) = ui.allocate_space(vec2(66.0, 58.0) * k);
                let response = ui.interact(rect, ui.scope_id().with(name), Sense::click());
                ui.painter().rect(rect, 0.0, cloth.fill, Stroke::new(p.width, p.line), egui::StrokeKind::Inside);
                if self.open {
                    // Open towards its page, or tucked in under it.
                    let edge = Rect::from_min_max(pos2(rect.right() - p.width, rect.top()), rect.max);
                    let seam = if on { edge.shrink2(vec2(0.0, p.width)) } else { edge };
                    ui.painter().rect_filled(seam, 0.0, if on { p.page } else { p.line });
                }
                if response.hovered() && !on {
                    let y = rect.bottom() - p.width - 2.0 * k;
                    ui.painter().hline(rect.shrink(p.width + 3.0 * k).x_range(), y, Stroke::new(2.0, cloth.text));
                }
                pen.icon(ui.painter(), Rect::from_min_size(pos2(rect.left() + 16.0 * k, rect.center().y - 16.0 * k), vec2(32.0, 32.0) * k), icon);
                if page == Page::Chronicle && urgent && !self.open {
                    ui.painter().circle(rect.left_top(), 7.0 * k, p.urgent.fill, Stroke::new(2.0, p.line));
                }
                let hint = if on { "Click again or press L to fold the ledger away" } else { name };
                if response.on_hover_text(hint).clicked() {
                    (self.page, self.open) = (page, !on);
                }
            }
        });
    }

    /// What day it is, how fast they go by, and the buttons that are always at hand.
    fn clock(&mut self, ctx: &egui::Context, pen: Pen) {
        let (k, p) = (pen.k, pen.p);
        let gap = vec2(26.0, 22.0) * k;
        // Above the ledger also after a click on that.
        egui::Area::new(egui::Id::unique("clock")).order(egui::Order::Foreground).anchor(Align2::LEFT_TOP, gap).movable(false).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let day = time_of_year(self.today());
            let day = ui.painter().layout_no_wrap(day, pen.font(Face::Title, 27.0), p.ink);
            let (cell, high) = (48.0 * k, 56.0 * k);
            let (rect, response) = ui.allocate_exact_size(vec2(day.size().x + 36.0 * k + cell * CELLS as f32, high), Sense::click());
            if response.on_hover_text(self.day_hint()).clicked() {
                self.turn_report();
            }
            ui.painter().rect_filled(rect, 0.0, p.page);
            ui.painter().galley(pos2(rect.left() + 18.0 * k, rect.center().y - day.size().y / 2.0), day, p.ink);
            let left = rect.right() - cell * CELLS as f32;
            let (speeds, by_turns, speed) = (self.speeds(), self.is_by_turns(), self.speed);
            let button = |n: usize, on: bool, hint: &str| {
                let rect = Rect::from_min_size(pos2(left + n as f32 * cell, rect.top()), vec2(cell, high));
                let response = ui.interact(rect, ui.scope_id().with(("clock", n)), Sense::click()).on_hover_text(hint);
                let cloth = if on {
                    p.chosen
                } else if response.hovered() {
                    p.note
                } else {
                    crate::style::Cloth { fill: p.page, text: p.ink }
                };
                ui.painter().rect_filled(rect, 0.0, cloth.fill);
                ui.painter().vline(rect.left(), rect.y_range(), Stroke::new(1.0, p.line));
                let middle = rect.center();
                match n {
                    0 => {
                        for x in [-4.5, 4.5] {
                            let bar = Rect::from_center_size(middle + vec2(x * k, 0.0), vec2(4.0, 17.0) * k);
                            ui.painter().rect_filled(bar, 0.0, cloth.text);
                        }
                    }
                    NAMES | AMBITIONS | SETTINGS => {
                        let icon = match n {
                            NAMES => Icon::Sign,
                            AMBITIONS => Icon::Cards,
                            _ => Icon::Cog,
                        };
                        pen.icon(ui.painter(), Rect::from_center_size(middle, vec2(32.0, 32.0) * k), icon);
                    }
                    _ => _ = pen.text(ui.painter(), middle, Align2::CENTER_CENTER, format!("{:.0}×", speeds[if by_turns { speed } else { n - 1 }]), Face::Text, 20.0, cloth.text),
                }
                response.clicked()
            };
            if button(0, !self.is_running(), "Pause, or go on (Space)") {
                self.pause_or_go_on();
            }
            if by_turns {
                // One button for all speeds, to leave room for the turn's.
                if button(1, self.is_running(), "Speed: the next one (1 to 4)") {
                    self.go_on(if self.is_running() { (self.speed + 1) % speeds.len() } else { self.speed });
                }
            } else {
                for n in 0..SPEEDS.len() {
                    if button(n + 1, self.is_running() && self.speed == n, &format!("Speed ({})", n + 1)) {
                        self.go_on(n);
                    }
                }
            }
            let hint = if self.labels { "Hide the names over the world (N)" } else { "Show the names over the world (N). Without them, point at a building to see its name" };
            if button(NAMES, self.labels, hint) {
                self.labels = !self.labels;
            }
            if button(AMBITIONS, self.shows_ambitions(), "Your secret ambitions (C)") {
                self.turn_up_ambitions();
            }
            if button(SETTINGS, self.settings, "Settings") {
                self.settings = !self.settings;
                self.put_ambitions_down();
            }
            if by_turns {
                let at = Rect::from_min_size(pos2(left + 2.0 * cell, rect.top()), vec2(cell * (NAMES - 2) as f32, high));
                self.turn_button(ui, pen, at);
            }
            ui.painter().rect_stroke(rect, 0.0, Stroke::new(p.width, p.line), egui::StrokeKind::Inside);
        });
    }

    pub(super) fn settings_card(&mut self, ctx: &egui::Context, pen: Pen, look: &mut Look) -> Asks {
        let mut asks = Asks::default();
        let k = pen.k;
        let (corner, gap) = if is_phone(ctx) { (Align2::LEFT_TOP, vec2(26.0, 90.0)) } else { (Align2::RIGHT_TOP, vec2(-16.0, under_clock(ctx, pen.k))) };
        card(ctx, pen, "settings", corner, gap, 360.0, |ui| {
            heading(ui, pen, "", "Settings", pen.p.ink);
            pen.space(ui, 8.0);
            look_rows(ui, pen, look, &mut self.desk.size);
            pen.space(ui, 20.0);
            self.realm_button(ui, pen);
            if let Some(next) = self.next_rank_says() {
                pen.words(ui, format!("{next}."), Face::Italic, 17.0, pen.p.dim);
            }
            pen.space(ui, 6.0);
            asks.company = self.company_card(ui, pen);
            self.saving(ui, pen, &mut asks);
            let mut row = pen.bare_row(ui, 38.0);
            let half = (row.width() - 10.0) / 2.0;
            let button = |text: &str| Button::new(pen.rich(text, Face::Text, 18.0));
            asks.tools = row.put(0.0, vec2(half, 36.0), button("World tools")).on_hover_text("The world, its view and its seeds (Tab)").clicked();
            asks.end = row.put(half + 10.0, vec2(half, 36.0), button("Main menu")).on_hover_text("The game is kept, and you can go on with it from there").clicked();
            pen.space(ui, 6.0);
            pen.words(ui, format!("Version {}", super::realm::VERSION), Face::Italic, 15.0, pen.p.dim);
            ui.add_space(16.0 * k);
        });
        asks
    }

    /// The list of who plays, while it lies open.
    pub(super) fn players(&mut self, ctx: &egui::Context, pen: Pen) {
        let (corner, gap) = if is_phone(ctx) { (Align2::LEFT_TOP, vec2(26.0, 90.0)) } else { (Align2::CENTER_CENTER, vec2(0.0, 0.0)) };
        let towns: BTreeMap<String, usize> = self.others.known.iter().map(|k| (k.id.clone(), self.towns_of(&k.id))).collect();
        self.others.list(ctx, pen, corner, gap, |id| towns.get(id).copied().unwrap_or(0));
    }

    /// Playing with others. True if the player wants to begin or end it.
    fn company_card(&mut self, ui: &mut Ui, pen: Pen) -> bool {
        let p = pen.p;
        let button = |text: &str| Button::new(pen.rich(text, Face::Text, 18.0));
        let (says, does) = self.others.company.says(self.others.count());
        pen.words(ui, says, Face::Text, 17.0, p.ink);
        pen.space(ui, 4.0);
        let mut copies = None;
        let mut row = pen.bare_row(ui, 42.0);
        let half = (row.width() - 10.0) / 2.0;
        if let Some(link) = self.others.company.link()
            && row.put(half + 10.0, vec2(half, 36.0), button("Copy the link")).on_hover_text(link).clicked()
        {
            copies = Some(link.to_string());
        }
        let asked = row.put(0.0, vec2(half, 36.0), button(does)).clicked();
        if let Some(link) = copies {
            ui.ctx().copy_text(link);
        }
        if !self.others.known.is_empty() {
            let mut row = pen.bare_row(ui, 42.0);
            let wide = row.width();
            if row.put(0.0, vec2(wide, 36.0), button("Players")).clicked() {
                (self.others.open, self.settings) = (true, false);
            }
        }
        asked
    }

    /// How the game is kept, and the way to another.
    fn saving(&mut self, ui: &mut Ui, pen: Pen, asks: &mut Asks) {
        let p = pen.p;
        let button = |text: &str| Button::new(pen.rich(text, Face::Text, 18.0));
        if self.leaving {
            let kept = match &self.before {
                Some(before) if self.today() < SHORT => format!("This game has hardly begun, so it is not kept. The one before it is: {before}."),
                Some(before) => format!("This game is kept, in place of the one before it ({before})."),
                None => "This game is kept, and you can come back to it here.".into(),
            };
            pen.words(ui, format!("Start a new game? {kept}"), Face::Text, 17.0, p.ink);
            pen.space(ui, 4.0);
            let mut row = pen.bare_row(ui, 38.0);
            let half = (row.width() - 10.0) / 2.0;
            // A second tap in the same place changes nothing.
            let stay = row.put(0.0, vec2(half, 36.0), button("Stay")).clicked();
            asks.anew = row.put(half + 10.0, vec2(half, 36.0), button("Start")).clicked();
            self.leaving = !asks.anew && !stay;
            return pen.space(ui, 10.0);
        }
        let _ = match self.kept.why_not() {
            Some(why) => pen.words(ui, why, Face::Text, 17.0, p.tone(Tone::Poor)),
            None => pen.words(ui, "The game saves itself. Go on with it from the main menu.", Face::Italic, 17.0, p.dim),
        };
        pen.space(ui, 4.0);
        let mut row = pen.bare_row(ui, 42.0);
        let half = (row.width() - 10.0) / 2.0;
        self.leaving = row.put(0.0, vec2(half, 36.0), button("New game")).clicked();
        if let Some(before) = &self.before {
            let hint = format!("Go back to {before}. This game is kept in its place");
            let at = row.put_if(self.before_opens, half + 10.0, vec2(half, 36.0), button("Game before"));
            asks.back = at.on_hover_text(hint).on_disabled_hover_text("It is kept, but this version cannot open it").clicked();
        }
    }

    /// What is amiss, and with it whether the game is not being saved.
    pub(super) fn notes_and_saving(&self) -> Vec<Note> {
        // What others did is soon gone.
        let mut out = self.news_notes();
        out.extend(self.notes());
        out.extend(self.others_notes());
        if let Some(why) = self.kept.why_not() {
            out.insert(0, Note { tone: Tone::Poor, icon: Icon::Read, text: "This game is not being saved".into(), hint: why.into() });
        }
        out
    }

    /// The ledger lies open at a page: its title, the money, the page, and what is amiss.
    fn ledger(&mut self, ui: &mut Ui, pen: Pen, notes: &[Note]) {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        ui.set_clip_rect(ui.max_rect());
        if !self.page_is_here(self.page) {
            self.page = Page::Work;
        }
        self.title(ui, pen);
        self.choose_village(ui, pen);
        if self.is_ours() || self.is_at_all() {
            self.money(ui, pen);
        } else {
            pen.space(ui, 6.0);
            let (who, what) = match () {
                () if self.owner(self.here).is_some() => ("Another player's", "They have a treasury of their own. You can send each other goods from a trading post, by road or by boat."),
                () if self.county.is_others(self.here) => ("Another player's neighbour", "They look after themselves. You can send them goods, but they buy from the player near them."),
                () if self.county.has_left(self.here) => ("Once yours", ALONE),
                () => ("Your neighbour", ALONE),
            };
            pen.words(ui, who, Face::Bold, 19.0, pen.p.ink);
            pen.words(ui, what, Face::Text, 17.0, pen.p.dim);
            pen.space(ui, 8.0);
        }
        // The foot is measured before the page, which gets the room that is left.
        let foot = self.foot(ui, pen, notes);
        let mut rest = ui.available_rect_before_wrap();
        rest.max.y = foot;
        let mut body = ui.new_child(egui::UiBuilder::new().max_rect(rest).id_salt(("page", self.page as usize)));
        egui::ScrollArea::vertical().id_salt((self.page as usize, self.here, self.is_at_all())).auto_shrink(false).show(&mut body, |ui| {
            let page = self.page;
            self.page_of(ui, pen, page, notes);
            pen.space(ui, 16.0);
        });
    }

    /// All that is on a page, but for its title.
    pub(super) fn page_of(&mut self, ui: &mut Ui, pen: Pen, page: Page, notes: &[Note]) {
        if self.is_at_all() && !matches!(page, Page::Chronicle | Page::Realm) {
            return self.page_of_all(ui, pen, page);
        }
        if self.is_private() {
            return;
        }
        self.keepers_strip(ui, pen, page);
        match page {
            Page::People => self.people(ui, pen),
            Page::Work | Page::Stores => {
                self.goods_page(ui, pen);
                if self.is_ours() {
                    self.work(ui, pen, true);
                }
            }
            Page::Building => self.buildings(ui, pen),
            Page::Merchants => self.trade(ui, pen),
            Page::Hall => self.hall_page(ui, pen),
            Page::Chronicle => self.chronicle(ui, pen, notes),
            Page::Realm => self.balance_sheet(ui, pen),
        }
    }

    fn title(&self, ui: &mut Ui, pen: Pen) {
        let (k, p) = (pen.k, pen.p);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), (CLOCK + 99.0) * k), Sense::hover());
        let painter = ui.painter();
        pen.heading(painter, rect);
        let top = rect.top() + CLOCK * k;
        let left = rect.left() + LEFT * k;
        let all = self.is_at_all();
        let ours = self.realm_name();
        let name = if all { &ours } else { self.villages[self.here].name.trim_end_matches(NEIGHBOUR) };
        pen.text(painter, pos2(left, top + 30.0 * k), Align2::LEFT_CENTER, name, Face::Title, 38.0, p.banner.text);
        let sum = |of: fn(&Town) -> u32| if all { self.ours().map(of).sum() } else { of(self.town()) };
        let under = format!("{}, {}, {} who can read", many(sum(Town::population), "soul", "souls"), many(sum(Town::beds), "bed", "beds"), sum(Town::educated));
        let under = pen.text(painter, pos2(left, top + 64.0 * k), Align2::LEFT_CENTER, under, Face::Text, 18.0, p.banner.text);
        ui.interact(under, ui.scope_id().with("souls"), Sense::hover())
            .on_hover_text("Those who can read work 10% faster. Priests need it, and teach themselves if they must. A church teaches one in ten of the happy, a schoolhouse half");
    }

    /// The villages, one of which is turned to. Those in trouble are marked.
    fn choose_village(&mut self, ui: &mut Ui, pen: Pen) {
        if self.villages.len() < 2 {
            return;
        }
        let (k, p) = (pen.k, pen.p);
        let (mut to, mut all) = (None, false);
        let at_all = self.is_at_all();
        let margin = egui::Margin { left: ((LEFT - 10.0) * k) as i8, right: (RIGHT * k) as i8, top: (5.0 * k) as i8, bottom: (5.0 * k) as i8 };
        let shown = egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(4.0, 2.0) * k;
            ui.horizontal_wrapped(|ui| {
                if self.ours().count() > 1 {
                    let colour = p.ink;
                    let galley = ui.painter().layout_no_wrap("All".into(), pen.font(if at_all { Face::Bold } else { Face::Text }, 18.0), colour);
                    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(20.0, 8.0) * k, Sense::click());
                    if at_all || response.hovered() {
                        ui.painter().hline(rect.shrink2(vec2(10.0 * k, 0.0)).x_range(), rect.bottom() - 1.0, Stroke::new(if at_all { p.width } else { 1.0 }, colour));
                    }
                    ui.painter().galley(rect.min + vec2(10.0, 3.0) * k, galley, colour);
                    all = response.on_hover_text("All your towns, one to a row (T)").clicked();
                }
                for (n, (v, t)) in self.villages.iter().zip(&self.county.towns).enumerate() {
                    let closed = self.is_closed(n);
                    let (on, hard) = (n == self.here && !at_all, !closed && is_hard(t));
                    let colour = if hard { p.tone(Tone::Poor) } else { p.ink };
                    let text = if closed { v.name.clone() } else { format!("{} · {}", v.name, t.population()) };
                    let galley = ui.painter().layout_no_wrap(text, pen.font(if on { Face::Bold } else { Face::Text }, 18.0), colour);
                    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(20.0, 8.0) * k, Sense::click());
                    if on || response.hovered() {
                        let y = rect.bottom() - 1.0;
                        ui.painter().hline(rect.shrink2(vec2(10.0 * k, 0.0)).x_range(), y, Stroke::new(if on { p.width } else { 1.0 }, colour));
                    }
                    ui.painter().galley(rect.min + vec2(10.0, 3.0) * k, galley, colour);
                    let hint = if hard { "Life is too hard there. V: the next village" } else { "V: the next village" };
                    let whose = if self.county.is_players(n) { "" } else if self.county.has_left(n) { "Once yours. " } else if closed { "Another player's. " } else { "Your neighbour. " };
                    if response.on_hover_text(format!("{whose}{hint}")).clicked() {
                        to = Some(n);
                    }
                }
            });
        });
        let rect = shown.response.rect;
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.rule));
        if all {
            self.turn_to_all();
        } else if let Some(to) = to {
            self.go_to(to);
        }
    }

    /// The player's treasury, and what came in and went out yesterday in all their villages.
    fn money(&self, ui: &mut Ui, pen: Pen) {
        let p = pen.p;
        let sum = |of: fn(&Books) -> u32| self.ours().map(|t| of(&t.books())).sum::<u32>();
        let (sales, tax, paid) = (i64::from(sum(|b| b.sales)), i64::from(sum(|b| b.tax)), i64::from(sum(|b| b.paid)));
        let trade = i64::from(sum(|b| b.sold)) - i64::from(sum(|b| b.bought));
        let net = sales + tax + trade - paid;
        let mut row = pen.row(ui, 47.0);
        let end = row.width();
        row.icon(0.0, Icon::Coin);
        row.left(41.0, "In the treasury", Face::Text, 19.0, p.ink)
            .on_hover_text("Yours, for all villages. It gets what people spend at the market and the tax on what they save, and pays everybody who works. While it holds less than 20 days of salaries, those on auto come down");
        let coins_at = row.right(end, "coins", Face::Text, 18.0, p.dim).rect;
        let short = end - coins_at.width() / pen.k - 7.0;
        row.right(short, self.town().treasury() / COIN, Face::Bold, 30.0, p.ink);

        let mut cells = vec![
            ("Sales", sales, "What people spent at the market yesterday"),
            ("Savings tax", tax, "What you took of their savings. The rates are on the page of the people"),
            ("Salaries", -paid, "What you paid everybody who works"),
        ];
        if trade != 0 {
            cells.push(("Merchants", trade, "What merchants paid you, less what you paid them"));
        }
        let mut row = pen.bare_row(ui, 54.0);
        let step = end / (cells.len() + 1) as f32;
        let painter = row.ui.painter().clone();
        let mut cell = |x: f32, align: Align2, name: &str, sum: i64, face: Face, hint: &str| {
            let (high, k) = (row.rect.top(), pen.k);
            let above = pen.text(&painter, pos2(row.at(x).x, high + 16.0 * k), align, name, Face::Italic, 17.0, p.dim);
            let tone = if sum < 0 { p.tone(Tone::Poor) } else if face == Face::Bold { p.tone(Tone::Good) } else { p.ink };
            let below = pen.text(&painter, pos2(row.at(x).x, high + 36.0 * k), align, signed(sum), face, 17.0, tone);
            row.hint_at(above.union(below)).on_hover_text(hint);
        };
        for (n, (name, sum, hint)) in cells.into_iter().enumerate() {
            cell(n as f32 * step, Align2::LEFT_CENTER, name, sum, Face::Text, hint);
        }
        cell(end, Align2::RIGHT_CENTER, "Yesterday", net, Face::Bold, "What came in, less what went out");
    }

    /// The worst of what is amiss, at the bottom so that no button moves when it comes. Says where
    /// it begins.
    fn foot(&mut self, ui: &mut Ui, pen: Pen, notes: &[Note]) -> f32 {
        let (k, p) = (pen.k, pen.p);
        let whole = ui.max_rect();
        let wide = whole.width();
        let more = notes.len().saturating_sub(FOOT_NOTES);
        let mut bottom = whole.bottom();
        for (n, note) in notes.iter().take(FOOT_NOTES).enumerate().rev() {
            let cloth = if note.tone == Tone::Poor { p.urgent } else { p.note };
            let last = n + 1 == notes.len().min(FOOT_NOTES);
            let text = if last && more > 0 { format!("{} ({more} more in the chronicle)", note.text) } else { note.text.clone() };
            let galley = ui.painter().layout(text, pen.font(Face::Text, 18.0), cloth.text, wide - 100.0 * k);
            let high = (galley.size().y + 16.0 * k).max(46.0 * k);
            let rect = Rect::from_min_size(pos2(whole.left(), bottom - high), vec2(wide, high));
            ui.painter().rect_filled(rect, 0.0, cloth.fill);
            ui.painter().hline(rect.x_range(), rect.top(), Stroke::new((p.width / 2.0).max(1.0), p.line));
            let icon = Rect::from_center_size(pos2(rect.left() + 46.0 * k, rect.center().y), vec2(32.0, 32.0) * k);
            pen.icon(ui.painter(), icon, note.icon);
            ui.painter().galley(pos2(rect.left() + 74.0 * k, rect.center().y - galley.size().y / 2.0), galley, cloth.text);
            let response = ui.interact(rect, ui.scope_id().with(("foot", n)), Sense::click());
            let response = if note.hint.is_empty() { response } else { response.on_hover_text(&note.hint) };
            if response.clicked() {
                self.page = Page::Chronicle;
            }
            bottom -= high;
        }
        bottom
    }

    /// All that is amiss, the worst first.
    pub(super) fn notes(&self) -> Vec<Note> {
        let mut out = Vec::new();
        let mut note = |tone, icon, text: String, hint: &str| out.push(Note { tone, icon, text, hint: hint.into() });
        if self.is_at_all() {
            for k in self.our_numbers() {
                let (t, name) = (&self.county.towns[k], &self.villages[k].name);
                if t.population() == 0 {
                    note(Tone::Poor, Icon::Shelter, format!("Everybody has left {name}"), "");
                } else if is_hard(t) {
                    note(Tone::Poor, Icon::Shelter, format!("Life is too hard in {name}"), "Turn to it to see who goes short of what");
                }
                if let Some(n) = self.winter_note(k) {
                    note(n.tone, n.icon, format!("{name}: {}", n.text), &n.hint);
                }
                if t.hall().is_some_and(|h| h.keeper().is_none() && !h.candidates().is_empty()) {
                    note(Tone::Good, Icon::Hall, format!("Nobody keeps the guild hall in {name}"), "Turn to it to choose somebody");
                }
            }
            out.extend(self.region_notes().into_iter().map(|n| n.1));
            out.extend(self.works_notes().into_iter().map(|n| n.1));
            out.extend(self.refugee_notes().into_iter().map(|n| n.1));
            out.extend(self.our_numbers().into_iter().chain(self.would_return()).filter_map(|k| self.loyalty_note(k, true)));
            if self.town().is_broke() {
                let mut note = |tone, icon, text: String, hint: &str| out.push(Note { tone, icon, text, hint: hint.into() });
                note(Tone::Poor, Icon::Coin, "The treasury cannot pay everybody".into(), "It pays for all your towns. Close posts, or raise taxes");
            }
            out.sort_by_key(|n| n.tone != Tone::Poor);
            return out;
        }
        let t = self.town();
        if self.ours().all(|t| t.population() == 0) {
            note(Tone::Poor, Icon::Shelter, "Everybody has left. Start a new game, under Settings.".into(), "");
        } else if t.population() == 0 {
            note(Tone::Poor, Icon::Shelter, "Everybody has left this village.".into(), "");
        }
        if !self.is_ours() {
            return out;
        }
        if let Some(n) = self.scouts_note() {
            note(n.tone, n.icon, n.text, &n.hint);
        }
        if t.is_broke() {
            let hint = "Everybody got a part of their pay, and one in ten quits a day until all are paid in full. Lower salaries, pay for fewer jobs, raise taxes, or have more for people to buy";
            note(Tone::Poor, Icon::Coin, "The treasury cannot pay everybody".into(), hint);
        }
        // The bars are averages, in which the well fed hide the hungry. Those in the same plight
        // share a note.
        let mut short: Vec<(Vec<Need>, Option<u32>, Vec<String>)> = Vec::new();
        let mut groups: Vec<&Group> = t.groups.iter().map(|(_, g)| g).filter(|g| g.amount > 0).collect();
        groups.sort_by_key(|g| g.kind);
        for g in &groups {
            let lacks: Vec<Need> = Need::ALL.into_iter().filter(|n| n.is_basic() && g.need(*n) < Permille::new(500)).collect();
            if lacks.is_empty() {
                continue;
            }
            let who = g.kind.job.map_or("People without work", job_name);
            let who = if g.kind.class == Class::Townsfolk { format!("Townsfolk ({})", who.to_lowercase()) } else { who.to_string() };
            let leave = g.lacks(SCARCE).then(|| LEAVES_AFTER.saturating_sub(g.misery));
            match short.iter_mut().find(|s| s.0 == lacks && s.1 == leave) {
                Some(s) => s.2.push(who),
                None => short.push((lacks, leave, vec![who])),
            }
        }
        short.sort_by_key(|s| s.1.unwrap_or(u32::MAX));
        for (lacks, leave, mut who) in short {
            let all = who.len() == groups.len() && who.len() > 1;
            who.dedup();
            let who = if all { "All".to_string() } else { in_a_row(&who) };
            let what: Vec<String> = lacks.iter().map(|n| need_name(*n).to_lowercase()).collect();
            let leave = leave.map_or(String::new(), |days| format!(" and {LEAVES} {}", many(days, "day", "days")));
            let text = format!("{who} go short of {}{leave}", in_a_row(&what));
            note(Tone::Poor, need_icon(lacks[0]), text, "People without work gather their own food and wood");
        }
        if let Some(n) = self.winter_note(self.here) {
            note(n.tone, n.icon, n.text, &n.hint);
        }
        if let Some(days) = t.hunt_lasts() {
            let hint = "With fewer hunters the game grows back, fastest when half of it is left. Once it is gone it never does";
            note(Tone::Poor, Icon::Hunt, format!("Overhunting: the game is gone in {}", many(days, "day", "days")), hint);
        }
        let living = t.living();
        if expects(&Kind::default(), living) > expects(&Kind::default(), [0; Class::ALL.len()]) {
            let hint = "Food for a day and a share of a fire, at today's prices. People take no job that pays less. Have more food and wood made, and it gets cheaper";
            note(Tone::Fair, Icon::Coin, format!("Living costs {} a day, so people ask for more", coins(living[Class::Peasant as usize])), hint);
        }
        for job in Job::ALL.into_iter().filter(|j| self.can_have(*j) && t.posts(*j) > t.workers(*j)) {
            let (least, pay) = (least_for(job, living), t.salary(job));
            if pay < least {
                let text = format!("No more {}: they get {}, and want {}", job_name(job).to_lowercase(), coins(pay), coins(least));
                note(Tone::Fair, Icon::Coin, text, &salary_hint(job, living));
            }
        }
        for job in Job::ALL.into_iter().filter(|j| j.builds_own()) {
            let waiting = t.workers(job).saturating_sub(t.places(job).unwrap_or(0));
            if waiting > 0 {
                note(Tone::Fair, Icon::Hammer, format!("{} still building their farm: {waiting}", job_name(job)), "");
            }
        }
        let (raised, most) = (t.raised(), t.makes(Job::Herder));
        if raised < most {
            let hint = format!("Animals get only the grain that is left when {KEPT_DAYS} days' worth is put by for people");
            note(Tone::Fair, Icon::Meat, format!("Too little grain to spare for the animals: {raised} meat a day, not {most}"), &hint);
        }
        for job in [Job::CiderMaker, Job::Baker, Job::Brewer, Job::Crafter, Job::Smith] {
            let (made, most) = (t.turns_out(job), t.makes(job));
            let Some(kind) = job.workplace().filter(|_| made < most) else { continue };
            let takes: Vec<String> = kind.uses().iter().map(|(g, _)| good_name(*g).to_lowercase()).collect();
            let hint = format!("They get only what is left when {KEPT_DAYS} days' worth of grain and firewood is put by for people, and fruit only if there would be too little to eat without it");
            let text = format!("Too little {} for the {}: {made} a day, not {most}", takes.join(" or "), job_name(job).to_lowercase());
            note(Tone::Fair, kind.makes().map_or(Icon::Tools, good_icon), text, &hint);
        }
        if t.alehouse_seats() > 0 && t.alehouse_guests() == 0 {
            note(Tone::Fair, Icon::Beer, "The alehouse has nothing to pour".into(), "It needs beer or cider in stock");
        }
        if t.workers(Job::Priest) > 0 && t.seats() == 0 {
            note(Tone::Fair, Icon::Community, "The priest is still learning to read".into(), "");
        }
        if t.workers(Job::Teacher) > 0 && t.teachers() == 0 {
            let hint = format!("That takes {LEARNING_DAYS} days, one teacher at a time");
            note(Tone::Fair, Icon::Read, "The teacher is still getting a high education".into(), &hint);
        }
        let sites = t.buildings.iter().filter(|(_, b)| t.is_going_up(b)).count();
        if sites > 0 && t.workers(Job::Builder) == 0 {
            note(Tone::Fair, Icon::Hammer, "Nobody is building: pay for a builder, or pay them more".into(), "");
        }
        if t.rising() > 0 {
            let who = if t.rising() == 1 { "1 peasant is".to_string() } else { format!("{} peasants are", t.rising()) };
            let hint = "They can read and are happy. Turn a house into a townhouse for them. That takes stone, from a quarry";
            note(Tone::Good, Icon::Read, format!("{who} ready to become townsfolk"), hint);
        }
        if t.hall().is_some_and(|h| h.keeper().is_none() && !h.candidates().is_empty()) {
            note(Tone::Good, Icon::Hall, "The guild hall has nobody to keep it: choose somebody on its page".into(), "They can look after pages of this ledger for you");
        }
        out.extend(self.loyalty_note(self.here, false));
        if let Some(why) = &self.refusal {
            out.insert(0, Note { tone: Tone::Fair, icon: Icon::Hammer, text: why.clone(), hint: String::new() });
        }
        out
    }

    fn people(&mut self, ui: &mut Ui, pen: Pen) {
        self.loyalty(ui, pen);
        let p = pen.p;
        let mut order = None;
        let t = self.town();
        let folk = t.of_class(Class::Townsfolk);
        for class in Class::ALL.into_iter().filter(|c| folk == 0 && *c == Class::Peasant || t.of_class(*c) > 0) {
            pen.band(ui, &format!("Of the {}", class_name(class).to_lowercase()), Part::People);
            let n = t.of_class(class);
            let who = if class == Class::Peasant { many(n, "peasant", "peasants") } else { format!("{n} townsfolk") };
            let happiness = t.happiness_of(class);
            let mut row = pen.bare_row(ui, 34.0);
            let end = row.width();
            row.left(0.0, who, Face::Bold, 19.0, p.ink);
            let (mood, tone) = mood_name(Mood::at(happiness));
            row.right(end, mood, Face::Italic, 19.0, p.tone(tone));
            let bar = |ui: &mut Ui, icon: Icon, name: &str, kind: &str, v: Permille, hint: String| {
                let mut row = pen.row(ui, 37.0);
                let share = f32::from(v.get()) / 1000.0;
                let tone = if share >= 0.6 { Tone::Good } else if share >= 0.3 { Tone::Fair } else { Tone::Poor };
                row.icon(0.0, icon);
                let name = row.left(46.0, name, if kind == "all" { Face::Bold } else { Face::Text }, 19.0, p.ink).rect;
                if !matches!(kind, "" | "all") {
                    row.left((name.right() - row.rect.left()) / pen.k + 6.0, format!("({kind})"), Face::Italic, 16.0, p.dim);
                }
                let at = Rect::from_min_max(row.at(226.0) - vec2(0.0, 7.0 * pen.k), row.at(end - 56.0) + vec2(0.0, 7.0 * pen.k));
                pen.bar(row.ui.painter(), at, share, tone);
                row.right(end, format!("{}%", v.get() / 10), Face::Text, 19.0, p.ink);
                let whole = row.rect;
                row.hint_at(whole).on_hover_text(hint);
            };
            let hint = format!("Needs make 35% of it, wants the rest. While everybody is at 50% on average, newcomers come if there is a free bed, each with {} coins", POCKET / COIN);
            bar(ui, Icon::Community, "Happiness", "all", happiness, format!("{mood}. {hint}"));
            // Needs first, then wants.
            let (needs, wants): (Vec<Need>, Vec<Need>) = Need::ALL.iter().filter(|n| class.asks(**n) > 0).partition(|n| n.is_basic());
            for n in needs.into_iter().chain(wants) {
                let kind = if n.is_basic() { "" } else { "want" };
                bar(ui, need_icon(n), need_name(n), kind, t.need_of(class, n), need_hint(class, n));
            }
            // What they only enjoy is shown while there is any.
            for n in Need::ALL.into_iter().filter(|n| class.enjoys(*n)) {
                let has = t.need_of(class, n);
                if has > Permille::ZERO || t.stock().get(Good::Crafts) > 0 {
                    let hint = format!("They do not ask for crafts, and are up to {}% happier with one a day each. They spend up to a tenth of the money they have left on them, so more buy when crafts are cheap. Townsfolk get theirs first", PLEASURE.get() / 10);
                    bar(ui, need_icon(n), need_name(n), "extra", has, hint);
                }
            }
            if self.is_ours() {
                let each = t.purses_of(class) / n.max(1);
                let mut rate = u32::from(t.tax(class).get()) / 10;
                let mut row = pen.row(ui, 44.0);
                row.icon(0.0, Icon::Coin);
                row.left(46.0, "Savings tax", Face::Text, 19.0, p.ink);
                let hint = "The share of the money they have left in the evening that goes back to the treasury each day. Drag, or click to type";
                let drag = egui::DragValue::new(&mut rate).range(0..=100).speed(0.2).suffix("%");
                if row.put(226.0, vec2(64.0, 30.0), sized(pen, drag)).on_hover_text(hint).changed() {
                    order = Some(Command::SetTax { class, rate: Permille::new(rate as u16 * 10) });
                }
                row.right(end, format!("they have {} each", coins(each)), Face::Italic, 17.0, p.dim);
            }
            pen.space(ui, 14.0);
        }
        if self.is_ours() {
            self.gates_choice(ui, pen);
        }
        self.groups(ui, pen);
        if let Some(c) = order {
            self.order(c);
        }
    }

    /// Everybody with the same class, schooling and job is one line.
    fn groups(&self, ui: &mut Ui, pen: Pen) {
        let p = pen.p;
        pen.band(ui, "Who does what", Part::People);
        let mut groups: Vec<&Group> = self.town().groups.iter().map(|(_, g)| g).collect();
        groups.sort_by_key(|g| g.kind);
        for g in groups {
            let does = g.kind.job.map_or("Idle", job_name);
            let reads = match g.kind.class {
                Class::Townsfolk if g.kind.education == Education::High => "townsfolk, high education",
                Class::Townsfolk => "townsfolk",
                Class::Peasant if g.kind.is_educated() => "can read",
                Class::Peasant => "",
            };
            let mut row = pen.row(ui, 32.0);
            let end = row.width();
            row.right(26.0, g.amount, Face::Bold, 18.0, p.ink);
            let does = row.left(38.0, does, Face::Text, 18.0, p.ink).rect;
            row.left((does.right() - row.rect.left()) / pen.k + 7.0, reads, Face::Italic, 16.0, p.dim);
            let (name, tone) = mood_name(g.mood());
            row.right(end - 88.0, format!("{name} {}%", g.happiness().get() / 10), Face::Text, 18.0, p.tone(tone))
                .on_hover_text(format!("Works at {}% speed: slower if unhappy, 10% faster if they can read, 20% with a high education", g.speed() / 10));
            row.right(end, coins(g.purse / g.amount.max(1)), Face::Text, 18.0, p.ink).on_hover_text("Coins each of them has");
        }
    }

    /// What the village holds, how fast it comes and goes, and what it costs.
    fn goods_page(&mut self, ui: &mut Ui, pen: Pen) {
        let p = pen.p;
        pen.band(ui, "Of goods", Part::Goods)
            .on_hover_text(format!("The village's stock, and what each good costs here: wood for a home for a day, or one of anything else. A price rises when what is there would last less than {FAIR_DAYS} days, and falls when it would last longer. People buy what they need first and then what they want. What is short goes to townsfolk first"));
        pen.words(ui, WHERE_IT_GOES, Face::Italic, 16.0, p.dim);
        let mut row = pen.bare_row(ui, 20.0);
        let end = row.width();
        let ends = [end - 180.0, end - 124.0, end - 74.0, end];
        for (x, head) in ends.into_iter().zip(["in store", "a day", "price", "lasts"]) {
            row.right(x, head, Face::Italic, 16.0, p.dim);
        }
        let line = |ui: &mut Ui, on: bool, icon: Icon, name: &str, has: u32, net: i64, price: Option<u32>, lasts: (String, Tone), hints: [String; 2]| {
            let mut row = pen.row(ui, 37.0);
            let clicked = row.ui.interact(row.rect, row.ui.scope_id().with(("goods", name)), Sense::click()).clicked();
            row.icon(0.0, icon);
            row.left(46.0, name, if on { Face::Bold } else { Face::Text }, 19.0, p.ink).on_hover_text(&hints[0]);
            row.right(ends[0], has, Face::Text, 19.0, p.ink).on_hover_text(&hints[0]);
            let (change, face, colour) = match net {
                0 => ("0".to_string(), Face::Text, p.dim),
                1.. => (format!("+{net}"), Face::Bold, p.tone(Tone::Good)),
                _ => (format!("−{}", -net), Face::Bold, p.tone(Tone::Poor)),
            };
            row.right(ends[1], change, face, 19.0, colour).on_hover_text(&hints[1]);
            if let Some(price) = price {
                let tone = if price > COIN * 3 / 2 { Tone::Poor } else if price > COIN { Tone::Fair } else { Tone::Plain };
                row.right(ends[2], coins(price), Face::Text, 19.0, p.tone(tone)).on_hover_text("What it costs here, in coins. Have more of it made to bring this down");
            }
            let colour = if lasts.1 == Tone::Plain { p.dim } else { p.tone(lasts.1) };
            row.right(ends[3], lasts.0, Face::Text, 19.0, colour).on_hover_text(&hints[1]);
            clicked
        };
        for g in self.known_goods() {
            let t = self.town();
            let (made, used) = t.flow(g);
            let (has, net) = (t.stock().get(g), i64::from(made) - i64::from(used));
            let rots = match g.spoils() {
                0 => String::new(),
                n => format!(", of which {} went bad: {}.{}% of the stock does each day", t.spoils(g) / 1000, n / 10, n % 10),
            };
            let hint = format!("{made} made, {used} used{rots}. People eat more of the food that is cheap");
            if line(ui, self.shares.is_open(g), good_icon(g), good_name(g), has, net, Some(t.price(g)), lasts(has, net), ["What the village has of it".into(), hint]) {
                self.shares.turn_to(g);
            }
            self.shares_of(ui, pen, g);
        }
        let t = self.town();
        if t.has(Resource::Hunt) {
            let net = i64::from(t.hunt_flow());
            let (left, hint) = match t.hunt_lasts() {
                Some(days) => ((many(days, "day", "days"), Tone::Poor), "What grows back, less what the hunters kill"),
                None if net < 0 => (("levels off".into(), Tone::Plain), "What grows back, less what the hunters kill. It will level off: this many hunters can go on for ever"),
                None => (lasts(t.hunt(), net), "What grows back, less what the hunters kill"),
            };
            let where_from = format!("The meat still running about in the woods of this parcel, {HUNT_FULL} at most");
            line(ui, false, Icon::Hunt, "Game in the woods", t.hunt(), net, None, left, [where_from, hint.into()]);
        }
        pen.space(ui, 12.0);
    }

    /// The goods that are made here, or could be, or that there are some of.
    pub(super) fn known_goods(&self) -> Vec<Good> {
        let known = |g: &Good| {
            let made = BuildingKind::ALL.into_iter().any(|k| k.makes() == Some(*g) && self.has_use_for(k));
            made || self.town().stock().get(*g) > 0
        };
        Good::ALL.into_iter().filter(known).collect()
    }

    /// Jobs that need what the parcel does not have are left out, and so are those the player has
    /// not come to yet.
    fn can_have(&self, job: Job) -> bool {
        job.workplace().is_none_or(|k| self.has_use_for(k))
    }

    pub(super) fn work(&mut self, ui: &mut Ui, pen: Pen, titled: bool) {
        let p = pen.p;
        if titled {
            pen.band(ui, "Of work, and what it is paid", Part::Work);
        }
        let about = "You pay everybody who works. People take the best paid job that is open to them. You say how many posts there are. Salaries follow the prices of what people make, unless you set them. The idle gather food and wood, just enough for themselves. So does anybody who goes hungry or cold in a job";
        let mut row = pen.bare_row(ui, 22.0);
        let end = row.width();
        // With room for them, a pay has buttons as well.
        let wide = end > 540.0;
        let (posts, pay) = if wide { (end - 282.0, end - 168.0) } else { (end - 214.0, end - 134.0) };
        let (tally, auto, fill) = (156.0, end - 68.0, end - 26.0);
        row.left(0.0, "job", Face::Italic, 16.0, p.dim).on_hover_text(about);
        row.left(tally, "at work", Face::Italic, 16.0, p.dim).on_hover_text("How many do it. A ring is a post that nobody has taken");
        row.middle(posts, "posts", Face::Italic, 16.0, p.dim).on_hover_text("How many you pay for");
        row.middle(pay + 26.0, "pay", Face::Italic, 16.0, p.dim).on_hover_text("Coins a day for each, out of the treasury");
        row.middle(auto + 7.0, "auto", Face::Italic, 16.0, p.dim).on_hover_text("Whether a salary follows the price of what they make, by itself. It then changes once a week");
        row.middle(fill + 7.0, "subsidy", Face::Italic, 16.0, p.dim).on_hover_text("Whether a job is subsidised: you pay whatever it takes to have all its posts filled");
        let mut order = None;
        let t = self.town();
        let living = t.living();
        for job in Job::ALL.into_iter().filter(|j| self.can_have(*j)) {
            let (now, wanted, places) = (t.workers(job), t.posts(job), t.places(job));
            let set = |count| Some(Command::SetPosts { job, count });
            let mut row = pen.row(ui, 44.0);
            let corner = pos2(row.rect.left(), row.rect.center().y - 20.5 * pen.k);
            pen.shield(row.ui.painter(), corner, job);
            row.left(46.0, job_name(job), Face::Text, 19.0, p.ink).on_hover_text(job_hint(job));
            if now.max(wanted) <= MOST_SCORED {
                pen.tally(row.ui.painter(), row.at(tally), now, wanted);
            } else {
                row.left(tally, format!("{now} of {wanted}"), Face::Text, 19.0, p.ink);
            }
            let there = places.map_or("They need no workplace".into(), |n| format!("There are places for {n}"));
            let over = Rect::from_min_max(row.at(tally), row.at(posts - 50.0));
            row.hint_at(over).on_hover_text(format!("{now} at work in {}. {there}", many(wanted, "post", "posts")));
            let button = |sign: &str| Button::new(pen.rich(sign, Face::Text, 21.0));
            if row.put_if(wanted > 0, posts - 46.0, vec2(30.0, 30.0), button("−")).on_hover_text("One post fewer").clicked() {
                order = set(wanted - 1);
            }
            let (face, tone) = if now < wanted { (Face::Bold, Tone::Poor) } else { (Face::Text, Tone::Plain) };
            row.middle(posts, wanted, face, 19.0, p.tone(tone));
            let starts_farm = job.builds_own() && t.builds_farms();
            let room = starts_farm || places.is_none_or(|n| wanted < n);
            let more = row.put_if(room, posts + 16.0, vec2(30.0, 30.0), button("+"));
            if more.on_hover_text("One post more").on_disabled_hover_text("No free places: build another workplace").clicked() {
                order = set(wanted + 1);
            }
            let mut coins = f64::from(t.salary(job)) / f64::from(COIN);
            let drag = egui::DragValue::new(&mut coins).range(0.0..=f64::from(MOST_PAY / COIN)).speed(0.02).fixed_decimals(2);
            if row.put(pay, vec2(52.0, 30.0), sized(pen, drag)).on_hover_text(salary_hint(job, living)).changed() {
                order = Some(Command::SetSalary { job, pay: (coins * f64::from(COIN)).round() as u32 });
            }
            for (sign, x, step) in [("−", pay - 34.0, -5), ("+", pay + 56.0, 5)].into_iter().filter(|_| wide) {
                let next = t.salary(job).saturating_add_signed(step).min(MOST_PAY);
                if row.put(x, vec2(30.0, 30.0), button(sign)).on_hover_text("0.05 a day. Then it stays so, in all towns").clicked() {
                    order = Some(Command::SetSalary { job, pay: next });
                }
            }
            let mut by_itself = t.is_auto_pay(job);
            let hint = "On: more when what they make is dear and less when it is cheap, but always enough to live on. Off: it stays as it is until you change it";
            if row.put(auto, vec2(18.0, 24.0), egui::Checkbox::without_text(&mut by_itself)).on_hover_text(hint).changed() {
                order = Some(if by_itself { Command::SetAutoSalary { job } } else { Command::SetSalary { job, pay: t.salary(job) } });
            }
            let mut on = t.is_subsidised(job);
            let hint = "Subsidise it: the automatic salary rises as far as it takes to fill all the posts, a little above what other jobs pay. Good for priests and teachers. Nobody comes if nobody can do the job, or if there is no food or firewood to buy";
            if row.put(fill, vec2(18.0, 24.0), egui::Checkbox::without_text(&mut on)).on_hover_text(hint).changed() {
                order = Some(Command::SetSubsidy { job, on });
            }
        }
        let mut row = pen.bare_row(ui, 36.0);
        row.left(0.0, "Idle, and feeding themselves", Face::Italic, 19.0, p.ink);
        row.right(end, t.idle(), Face::Text, 19.0, p.ink);
        let mut farms = t.builds_farms();
        let hint = "A farm, orchard or animal farm is started by itself when you ask for more farmers, tree keepers or herders than there are places";
        let mut row = pen.bare_row(ui, 32.0);
        let tick = |ui: &mut Ui| {
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.checkbox(&mut farms, pen.rich("Start farms for new farmers, keepers and herders", Face::Text, 18.0))
            })
            .inner
        };
        if row.put(0.0, vec2(end, 28.0), tick).on_hover_text(hint).changed() {
            order = Some(Command::SetBuildsFarms { on: farms });
        }
        if let Some(c) = order {
            self.order(c);
        }
    }

    /// All there is to build, in two columns.
    fn buildings(&mut self, ui: &mut Ui, pen: Pen) {
        let p = pen.p;
        let has = Resource::ALL.into_iter().filter(|r| self.town().has(*r));
        let has = has.fold(Resources::default().on(self.town().soil()), Resources::and);
        let has = format!("This parcel has {}", land_names(has));
        let mut pick = None;
        for (title, tier) in [("Of building", false), ("For townsfolk", true)] {
            pen.band(ui, title, Part::Building);
            if !tier {
                pen.words(ui, &has, Face::Italic, 17.0, p.dim)
                    .on_hover_text("Some buildings need a resource. Fish: any parcel by the sea has it. Hunt: any parcel with a large forest, until it is hunted out. Fruit: any parcel with warm summers. Stone: any parcel with hills. Iron: some parcels in the mountains");
            }
            let kinds: Vec<BuildingKind> = BuildingKind::ALL.into_iter().filter(|k| (k.stage() > Stage::Peasants) == tier).collect();
            for pair in kinds.chunks(2) {
                let mut row = pen.bare_row(ui, 56.0);
                let half = (row.width() - 10.0) / 2.0;
                for (n, kind) in pair.iter().enumerate() {
                    let tool = Tool::Build(*kind);
                    let why = self.why_not_build(*kind);
                    let name = if *kind == BuildingKind::Urban { "Urbanise" } else { building_name(*kind) };
                    let on = self.tool == Some(tool);
                    let response = row.put(n as f32 * (half + 10.0), vec2(half, 50.0), |ui: &mut Ui| plaque(ui, pen, building_icon(*kind), name, &price(*kind), why.first(), on));
                    if response.on_hover_text(building_hint(*kind)).clicked() {
                        pick = Some(tool);
                    }
                }
            }
            pen.space(ui, 10.0);
        }
        pen.band(ui, "Further orders", Part::Building);
        pen.space(ui, 4.0);
        let why = self.in_the_way(Tool::Found);
        let on = self.tool == Some(Tool::Found);
        let cost = founding_cost();
        let hint = format!("In a parcel next to this one. {cost} go there, and build a new life with 2 houses and no meat");
        let mut row = pen.bare_row(ui, 56.0);
        let half = (row.width() - 10.0) / 2.0;
        let found = row.put(0.0, vec2(half, 50.0), |ui: &mut Ui| plaque(ui, pen, Icon::Connection, "Found a new village", "in a parcel next door", why.first(), on));
        if found.on_hover_text(hint).clicked() {
            pick = Some(Tool::Found);
        }
        let on = self.tool == Some(Tool::Demolish);
        if row.put(half + 10.0, vec2(half, 50.0), |ui: &mut Ui| plaque(ui, pen, Icon::Pick, "Demolish", "take a building down", None, on)).clicked() {
            pick = Some(Tool::Demolish);
        }
        if self.has_scouts() {
            let (name, hint) = self.scouts_hint();
            let mut row = pen.bare_row(ui, 56.0);
            if row.put(0.0, vec2(half, 50.0), |ui: &mut Ui| plaque(ui, pen, Icon::Sign, name, "to see what land there is", None, false)).on_hover_text(hint).clicked() {
                self.send_or_find_scouts();
                // They are led on the map, which this covers.
                self.open &= !is_phone(ui.ctx()) || self.refusal.is_some();
            }
        }
        pen.words(ui, "Building graphics are placeholders", Face::Italic, 16.0, p.dim);
        if let Some(tool) = pick {
            self.pick_up(tool);
        }
    }

    /// Takes a tool in hand, or puts it away if it was already.
    pub(super) fn pick_up(&mut self, tool: Tool) {
        let was = self.tool;
        self.put_tool_away();
        self.tool = (was != Some(tool)).then_some(tool);
    }

    /// What neighbours ask for, goods asked for and sent, those on the road, and the merchants.
    pub(super) fn trade(&mut self, ui: &mut Ui, pen: Pen) {
        let p = pen.p;
        let others: Vec<usize> = (0..self.villages.len()).filter(|k| *k != self.here && self.is_ours() && !self.is_at_all() && (self.county.is_players(*k) || self.county.has_left(*k) || self.county.is_others(*k) && self.county.away(self.here, *k).is_some())).collect();
        if !others.contains(&self.send_to) {
            self.send_to = others.first().copied().unwrap_or(1);
        }
        if !self.is_at_all() {
            self.neighbours_ask(ui, pen);
        }
        if others.contains(&self.send_to) {
            self.sending(ui, pen, &others);
        }
        self.routes(ui, pen);
        self.waiting(ui, pen);
        if self.is_ours() && !self.is_at_all() {
            self.of_roads(ui, pen);
        }
        if self.is_ours() && self.villages.len() > 1 && !self.is_at_all() {
            self.asking(ui, pen);
        }
        let days = |n: u32| many(n, "day", "days");
        let loads = self.county.shipments();
        if !loads.is_empty() {
            pen.band(ui, "On the road", Part::Merchants);
            for s in loads {
                let mut row = pen.row(ui, 37.0);
                let end = row.width();
                row.icon(0.0, good_icon(s.good));
                row.left(46.0, format!("{} {} to {}", s.amount, good_name(s.good).to_lowercase(), self.villages[s.to].name), Face::Text, 19.0, p.ink);
                row.right(end, days(s.left), Face::Text, 19.0, p.dim);
            }
            pen.space(ui, 12.0);
        }
        pen.band(ui, "Of merchants", Part::Merchants);
        let hint = format!("One comes with every village you found, and one is from every neighbour. They buy what a village can do without where it is cheap, up to {CARRIES} goods at a time, and sell it to you where it is dear. They keep {} coins to trade with and spend the rest.", MERCHANTS_PURSE / COIN);
        for m in self.county.merchants() {
            let to = &self.villages[m.to].name;
            let mut row = pen.row(ui, 50.0);
            let end = row.width();
            row.icon(0.0, Icon::Connection);
            let has = if m.load() > 0 { list(&m.cargo) } else { "nothing".into() };
            two_lines(&mut row, pen, if m.is_in().is_some() { format!("In {to}") } else { format!("On the way to {to}") }, format!("with {has}"));
            if m.is_in().is_none() {
                row.right(end, days(m.left), Face::Text, 19.0, p.dim);
            }
        }
        if self.county.merchants().is_empty() {
            pen.words(ui, "None come here yet.", Face::Text, 18.0, p.ink);
        }
        pen.space(ui, 4.0);
        pen.words(ui, hint, Face::Italic, 17.0, p.dim);
    }

    /// The standing routes from and to here, or all of them, and how they are getting on.
    fn routes(&mut self, ui: &mut Ui, pen: Pen) {
        let at_all = self.is_at_all();
        let about = |r: &Route| at_all || r.from == self.here || r.to == self.here;
        let all: Vec<_> = self.county.routes().iter().copied().enumerate().filter(|(_, r)| about(r)).collect();
        if all.is_empty() {
            return;
        }
        pen.band(ui, "Of standing routes", Part::Merchants).on_hover_text("Each keeps a town stocked with so many days of a good. Every morning what is lacking there leaves, as far as the sender can spare it and the road has room");
        let (mut end_it, mut change) = (None, None);
        for (k, r) in all {
            let mut row = pen.row(ui, 50.0);
            let end = row.width();
            row.icon(0.0, good_icon(r.good));
            let name = |k: usize| self.villages[k].name.trim_end_matches(NEIGHBOUR);
            let good = good_name(r.good).to_lowercase();
            let should = self.county.should_have(&r);
            let there = self.county.towns[r.to].stock().get(r.good);
            let (what, how) = match r.a_day {
                Some(n) => (format!("{}: {n} {good} a day", name(r.to)), format!("from {}, {}", name(r.from), if n == 0 { "none is to go" } else { going(r.going) })),
                None if self.is_closed(r.to) => (format!("{}: {} days of {good}", name(r.to), r.days), format!("from {}, {}", name(r.from), going(r.going))),
                None => (format!("{}: {} days of {good}", name(r.to), r.days), format!("from {}, {there} of {should}, {}", name(r.from), going(r.going))),
            };
            two_lines(&mut row, pen, what, how);
            let button = |text| Button::new(pen.rich(text, Face::Text, 18.0));
            if r.a_day.is_some() && r.going != Going::Stopped {
                // It is set where the good is (shares.rs).
            } else if r.going == Going::Stopped {
                let can = self.county.is_players(r.from) && self.county.is_players(r.to);
                let b = row.put_if(can, end - 130.0, vec2(68.0, 32.0), button("Start"));
                if b.on_disabled_hover_text("Not while the town is not yours").clicked() {
                    change = Some((r, r.days));
                }
            } else {
                let whose = if r.by_keeper { format!("{} set it up. Change it and it is yours. ", self.keepers_name(r.from)) } else { String::new() };
                let hint = format!("{whose}{there} {good} are there, and with the days of the way it wants {should}");
                let less = r.days.saturating_sub(DAYS_STEP).max(LEAST_DAYS);
                let more = (r.days + DAYS_STEP).min(MOST_KEPT);
                for (at, text, days) in [(130.0, "-", less), (95.0, "+", more)] {
                    if row.put_if(days != r.days, end - at, vec2(32.0, 32.0), button(text)).on_hover_text(&hint).clicked() {
                        change = Some((r, days));
                    }
                }
            }
            if row.put_if(true, end - 58.0, vec2(58.0, 32.0), button("End")).clicked() {
                end_it = Some(k);
            }
        }
        pen.space(ui, 12.0);
        if let Some((r, days)) = change {
            self.want(Order::SetRoute { from: r.from, to: r.to, good: r.good, days });
        }
        if let Some(r) = end_it.and_then(|k| self.county.routes().get(k).copied()) {
            _ = self.bid(Order::EndRoute { from: r.from, to: r.to, good: r.good });
        }
    }

    /// What waits for room on the road, which the player can keep after all.
    fn waiting(&mut self, ui: &mut Ui, pen: Pen) {
        let loads = self.county.waiting().to_vec();
        if loads.is_empty() {
            return;
        }
        pen.band(ui, "Waiting for the road", Part::Merchants).on_hover_text("A road carries only so many goods a day. These go on the next days, the first sent first. A cart road carries more");
        let mut keep = None;
        for (k, l) in loads.iter().enumerate() {
            let mut row = pen.row(ui, 50.0);
            let end = row.width();
            row.icon(0.0, good_icon(l.good));
            let name = |k: usize| self.villages[k].name.trim_end_matches(NEIGHBOUR);
            let a_day = self.county.carries(l.from, l.to).unwrap_or(0);
            two_lines(&mut row, pen, format!("{} {} to {}", l.amount, good_name(l.good).to_lowercase(), name(l.to)), format!("in {}, {a_day} a day at most", name(l.from)));
            if self.county.is_players(l.from) {
                let button = Button::new(pen.rich("Call off", Face::Text, 18.0));
                if row.put_if(true, end - 92.0, vec2(92.0, 32.0), button).on_hover_text("It goes back to the stock").clicked() {
                    keep = Some(k);
                }
            }
        }
        pen.space(ui, 12.0);
        if let Some(l) = keep.map(|k: usize| &loads[k]) {
            _ = self.bid(Order::CallOff { from: l.from, to: l.to, good: l.good, for_works: l.for_works });
        }
    }

    /// The roads that leave from here, and what it takes to make each fit for carts.
    fn of_roads(&mut self, ui: &mut Ui, pen: Pen) {
        let here = self.here;
        let roads: Vec<_> = self.county.roads().iter().filter_map(|r| r.other_end(here).map(|to| (*r, to)))
            // The roads first.
            .collect::<std::collections::VecDeque<_>>().into();
        if roads.is_empty() {
            return;
        }
        let hover = format!("Every road starts as a track, which people walk with goods on their backs. On a cart road goods go by ox cart, {CARTS_GO_FURTHER} times as fast, and {CART_ROAD_CARRIES} of them a day and not {TRACK_CARRIES}. Merchants are faster too, and carry their own");
        pen.band(ui, "Of roads and water", Part::Merchants).on_hover_text(hover);
        let (mut improve, mut build) = (None, None);
        for (road, to) in roads {
            let mut row = pen.row(ui, 50.0);
            let end = row.width();
            row.icon(0.0, Icon::Connection);
            if road.kind == RoadKind::Lane {
                build = self.lane(&mut row, pen, road, to).then_some(to).or(build);
                continue;
            }
            let days = many(road.as_track().div_ceil(METRES_A_DAY).max(1), "day", "days");
            let kind = match road.kind {
                RoadKind::GreatRoad => "Great road",
                RoadKind::CartRoad => "Cart road",
                _ => "Track",
            };
            two_lines(&mut row, pen, format!("To {}, {:.1} km", self.villages[to].name.trim_end_matches(NEIGHBOUR), f64::from(road.metres) / 1000.0), format!("{kind}, {days}, {} a day{}", road.carries(), if road.room() == 0 { ", full today" } else { "" }));
            if road.kind != RoadKind::Track {
                continue;
            }
            if road.left > 0 {
                row.right(end, format!("ready in {}", many(road.days_left(), "day", "days")), Face::Italic, 17.0, pen.p.dim);
                continue;
            }
            let costs = road.costs().map(|(g, n)| format!("{n} {}", good_name(g).to_lowercase())).join(" and ");
            let can = self.county.can_improve(here, to);
            let button = Button::new(pen.rich("Make a cart road", Face::Text, 18.0));
            let b = row.put_if(can.is_ok(), end - 150.0, vec2(150.0, 32.0), button);
            let b = b.on_hover_text(format!("{costs}. It takes {}", many(road.days_to_make(), "day", "days")));
            let why = can.err().map(not_improved).unwrap_or_default();
            if b.on_disabled_hover_text(format!("{costs} in all. {why}")).clicked() {
                improve = Some(to);
            }
        }
        pen.space(ui, 12.0);
        if let Some(to) = build {
            self.want(Order::BuildBoat { from: here, to });
        }
        if let Some(to) = improve {
            self.want(Order::ImproveRoad { from: here, to });
        }
    }

    /// The way by water to another village, and the boats on it. True if one more is wanted.
    fn lane(&self, row: &mut Row, pen: Pen, lane: sim::town::roads::Road, to: usize) -> bool {
        let end = row.width();
        let days = many(lane.as_track().div_ceil(METRES_A_DAY).max(1), "day", "days");
        let boats = match lane.boats {
            _ if !lane.open => "Needs a dock at both ends".to_string(),
            0 => format!("No boat yet, {days}"),
            n => {
                let sail = lane.fleet().iter().filter(|b| b.left > 0).count();
                let at_sea = if sail > 0 { format!(", {sail} at sea") } else { String::new() };
                format!("{}, {days}, {} a day{at_sea}", many(n, "boat", "boats"), lane.carries())
            }
        };
        two_lines(row, pen, format!("By water to {}, {:.1} km", self.villages[to].name.trim_end_matches(NEIGHBOUR), f64::from(lane.metres) / 1000.0), boats);
        if lane.left > 0 {
            row.right(end, format!("boat in {}", many(lane.days_left(), "day", "days")), Face::Italic, 17.0, pen.p.dim);
            return false;
        }
        let can = self.county.can_build_boat(self.here, to);
        let button = Button::new(pen.rich("Build a boat", Face::Text, 18.0));
        let costs = format!("{BOAT_WOOD} wood. It takes {}", many(BOAT_DAYS, "day", "days"));
        let b = row.put_if(can.is_ok(), end - 110.0, vec2(110.0, 32.0), button);
        let b = b.on_hover_text(format!("{costs}. A boat takes {BOAT_CARRIES} goods at a time and has to come back for more, so every one more carries more in a day"));
        b.on_disabled_hover_text(format!("{costs}. {}", can.err().map(no_boat).unwrap_or_default())).clicked()
    }

    fn sending(&mut self, ui: &mut Ui, pen: Pen, others: &[usize]) {
        let p = pen.p;
        let to = self.send_to;
        pen.band(ui, "Of goods sent", Part::Merchants);
        if !self.county.trades(self.here) {
            pen.words(ui, "A trading post can send goods to your other villages.", Face::Text, 18.0, p.ink);
            pen.space(ui, 12.0);
            return;
        }
        let days = many(self.county.days(self.here, to).unwrap_or(0), "day", "days");
        let mut row = pen.row(ui, 44.0);
        let end = row.width();
        row.left(0.0, "Send to", Face::Text, 19.0, p.ink);
        let a_day = self.county.carries(self.here, to).unwrap_or(0);
        row.right(end, format!("{days}, {a_day} goods a day"), Face::Italic, 17.0, p.dim).on_hover_text("It leaves your stock at once. What the road cannot carry today waits and goes on the next days");
        let mut chosen = to;
        let name = |k: usize| self.villages[k].name.as_str();
        row.put(70.0, vec2(190.0, 32.0), |ui: &mut Ui| {
            let choice = egui::ComboBox::from_id_salt("send to").width(ui.available_width()).selected_text(pen.rich(name(to), Face::Bold, 18.0));
            let choice = choice.show_ui(ui, |ui| {
                for k in others {
                    ui.selectable_value(&mut chosen, *k, name(*k));
                }
            });
            choice.response
        });
        let (mut send, mut keep) = (None, None);
        for g in self.known_goods() {
            let has = self.town().stock().get(g);
            let mut row = pen.row(ui, 40.0);
            row.icon(0.0, good_icon(g));
            row.left(46.0, good_name(g), Face::Text, 19.0, p.ink);
            row.right(200.0, has, Face::Text, 19.0, p.ink);
            let loads = LOADS.map(|n| (n.to_string(), n)).into_iter().chain([("All".to_string(), has)]);
            for (at, (text, n)) in loads.enumerate() {
                let button = Button::new(pen.rich(text, Face::Text, 18.0));
                let b = row.put_if(n > 0 && n <= has, end - 194.0 + at as f32 * 48.0, vec2(45.0, 30.0), button);
                let there = || self.county.days_for(self.here, to, n).map_or("It would take more than a year".into(), |d| format!("All of it is there in {}", many(d, "day", "days")));
                let b = if b.hovered() { b.on_hover_text(there()) } else { b };
                if b.on_disabled_hover_text("There is not that much").clicked() {
                    send = Some((g, n));
                }
            }
            if self.county.is_players(to) {
                let is_kept = self.county.routes().iter().any(|r| (r.from, r.to, r.good) == (self.here, to, g) && r.going != Going::Stopped);
                let button = Button::new(pen.rich("Keep", Face::Text, 18.0));
                let b = row.put_if(!is_kept, end - 50.0, vec2(50.0, 30.0), button);
                let b = b.on_hover_text(format!("Keeps {} stocked with {USUAL_DAYS} days of {}. What is lacking there leaves every morning, as far as {} can spare it", name(to), good_name(g).to_lowercase(), name(self.here)));
                if b.on_disabled_hover_text("There is a standing route for it, below").clicked() {
                    keep = Some(g);
                }
            }
        }
        pen.space(ui, 12.0);
        self.send_to = chosen;
        if let Some((good, amount)) = send {
            self.want(Order::Send { from: self.here, to, good, amount });
        }
        if let Some(good) = keep {
            self.want(Order::SetRoute { from: self.here, to, good, days: USUAL_DAYS });
        }
    }

    /// What neighbours ask for: all of them, or the one whose ledger it is. Those of the player's
    /// villages that have it can send it.
    fn neighbours_ask(&mut self, ui: &mut Ui, pen: Pen) {
        let theirs = |r: &&Request| if self.is_ours() { !self.county.is_players(r.village) } else { r.village == self.here };
        let all: Vec<Request> = self.county.requests().iter().filter(theirs).copied().collect();
        if all.is_empty() {
            return;
        }
        let over = if self.is_ours() { "Of what neighbours ask for" } else { "Of what they ask for" };
        pen.band(ui, over, Part::Merchants).on_hover_text("They pay a little more than it costs. Send it from a trading post, and the money comes when the goods arrive. Merchants may bring it too");
        let mut send = None;
        for r in all {
            let good = good_name(r.good).to_lowercase();
            let left = self.county.still_asked(r.village, r.good);
            let mut row = pen.row(ui, 50.0);
            let end = row.width();
            row.icon(0.0, good_icon(r.good));
            let what = if self.is_ours() { format!("{} {good} for {}", r.amount, self.villages[r.village].name.trim_end_matches(NEIGHBOUR)) } else { format!("{} {good}", r.amount) };
            let under = match r.amount - left.min(r.amount) {
                0 if self.county.away(self.here, r.village).is_none() => format!("{} for each. Only by boat", coins(r.pays)),
                0 => format!("they pay {} for each", coins(r.pays)),
                _ if left == 0 => "all of it is on the way".into(),
                n => format!("{n} on the way, {} for each", coins(r.pays)),
            };
            two_lines(&mut row, pen, what, under);
            if !self.is_ours() || left == 0 {
                continue;
            }
            let has = self.town().stock().get(r.good);
            let n = left.min(has);
            let is_far = self.county.away(self.here, r.village).is_none();
            let why_not = match has {
                _ if is_far => "No road goes there. It takes a dock here and a boat",
                0 => "There is none of it here",
                _ => "That needs a finished trading post",
            };
            let button = Button::new(pen.rich(format!("Send {}", if n > 0 { n } else { left }), Face::Text, 18.0));
            let b = row.put_if(n > 0 && !is_far && self.county.trades(self.here), end - 92.0, vec2(92.0, 32.0), button);
            let days = self.county.days_for(self.here, r.village, n).map_or("more than a year".into(), |d| many(d, "day", "days"));
            if b.on_hover_text(format!("{} coins for {n}, in {days}", coins(n * r.pays))).on_disabled_hover_text(why_not).clicked() {
                send = Some((r.village, r.good, n));
            }
        }
        pen.space(ui, 12.0);
        if let Some((to, good, n)) = send {
            self.want(Order::Send { from: self.here, to, good, amount: n });
        }
    }

    /// Goods this village asks for, which merchants bring.
    fn asking(&mut self, ui: &mut Ui, pen: Pen) {
        pen.band(ui, "Of goods you ask for", Part::Merchants).on_hover_text("Merchants load what you ask for before anything else. The treasury pays them a little more than the goods cost, as far as it can and still pay everybody for a few days");
        let elsewhere: Vec<_> = (0..self.villages.len()).filter(|k| *k != self.here).map(|k| (k, self.county.to_spare(k))).collect();
        let known = self.known_goods();
        let mut ask = None;
        for g in Good::ALL {
            let most = elsewhere.iter().map(|(k, spare)| (spare[g as usize], *k)).max_by_key(|(n, k)| (*n, std::cmp::Reverse(*k)));
            let most = most.filter(|(n, _)| *n > 0);
            let request = self.county.request(self.here, g);
            let asked = request.map_or(0, |r| r.amount);
            if most.is_none() && asked == 0 && !known.contains(&g) {
                continue;
            }
            let mut row = pen.row(ui, 50.0);
            let end = row.width();
            row.icon(0.0, good_icon(g));
            let what = if asked > 0 { format!("{}, {asked} asked for", good_name(g)) } else { good_name(g).into() };
            let coming = self.county.on_its_way(self.here, g);
            let under = match most {
                _ if coming > 0 => format!("{coming} on the way"),
                Some((n, k)) => format!("{n} to spare in {}", self.villages[k].name.trim_end_matches(NEIGHBOUR)),
                None => "nobody has any to spare".into(),
            };
            let under = if request.is_some_and(|r| r.by_keeper) { format!("{} asked, {under}", self.keepers_name(self.here)) } else { under };
            two_lines(&mut row, pen, what, under);
            let pays = |ui: &mut Ui| {
                ui.label(format!("{} coins for each, as of today", coins(self.county.would_pay(self.here, g))));
            };
            for (at, n) in LOADS.into_iter().enumerate() {
                let button = Button::new(pen.rich(format!("+{n}"), Face::Text, 18.0));
                let b = row.put_if(asked < MOST_ASKED, end - 150.0 + at as f32 * 56.0, vec2(52.0, 30.0), button);
                if b.on_hover_ui(pays).on_disabled_hover_text("They bring no more than that at a time").clicked() {
                    ask = Some((g, asked + n));
                }
            }
            if asked > 0 && row.put(end - 38.0, vec2(38.0, 30.0), Button::new(pen.rich("×", Face::Text, 18.0))).on_hover_text("Ask for none").clicked() {
                ask = Some((g, 0));
            }
        }
        pen.space(ui, 12.0);
        if let Some((good, amount)) = ask {
            _ = self.bid(Order::Ask { town: self.here, good, amount });
        }
    }

    fn chronicle(&self, ui: &mut Ui, pen: Pen, notes: &[Note]) {
        let p = pen.p;
        pen.band(ui, "At present", Part::Chronicle);
        if notes.is_empty() {
            pen.words(ui, "Nothing is amiss.", Face::Text, 18.0, p.ink);
        }
        for n in notes {
            let response = pen.words(ui, &n.text, Face::Text, 18.0, p.tone(n.tone));
            if !n.hint.is_empty() {
                response.on_hover_text(&n.hint);
            }
        }
        pen.space(ui, 12.0);
        pen.band(ui, "What has happened", Part::Chronicle);
        // With all towns open, what keepers and merchants do from day to day is left out, and with
        // one of them, what happens elsewhere.
        let all = self.is_at_all();
        let told = |l: &&Told| if all { l.tone != Tone::Trade || l.village.is_none() } else { l.village.is_none_or(|k| k == self.here) };
        let told: Vec<&Told> = self.log.iter().rev().filter(told).take(LOG_LINES).collect();
        if told.is_empty() {
            pen.words(ui, "Nothing yet.", Face::Text, 18.0, p.ink);
        }
        for Told { day, text, tone, .. } in told {
            pen.words(ui, format!("{}: {text}", date(*day)), Face::Text, 18.0, p.tone(*tone));
        }
    }

    /// What the tool in hand is for, and what it takes.
    pub(super) fn order_card(&mut self, ctx: &egui::Context, pen: Pen) {
        let Some(tool) = self.tool else { return };
        let room = ctx.content_rect().size();
        let narrow = room.x < NARROW;
        let blocked = self.in_the_way(tool);
        // On a phone it is larger while there is no plot to pick beside it, to be read with ease.
        let k = if narrow && !blocked.is_empty() { ((room.x - 20.0) / CARD).min(room.y / 620.0).min(1.0).max(pen.k) } else { pen.k };
        let mut pen = pen;
        pen.k = k;
        let gap = if narrow && !blocked.is_empty() { 10.0 / k } else { 26.0 };
        let p = pen.p;
        let t = self.town();
        let (over, title, icon) = match tool {
            Tool::Build(BuildingKind::Urban) => ("To be built up", "A field".to_string(), building_icon(BuildingKind::Urban)),
            Tool::Build(kind) => ("To be built", with_article(building_name(kind)), building_icon(kind)),
            Tool::Demolish => ("To be taken down", "A building".into(), Icon::Pick),
            Tool::Found => ("To be founded", "A new village".into(), Icon::Connection),
            Tool::Fish => ("To be fished", "A stretch of sea".into(), Icon::Fish),
        };
        let over = format!("{over} in {}", self.villages[self.here].name);
        let over = if tool == Tool::Found { format!("To be founded from {}", self.villages[self.here].name) } else { over };
        let (what, to_do) = match tool {
            Tool::Build(kind) => {
                let what = building_hint(kind);
                let to_do = match kind {
                    k if k.ground() == Ground::Field => "Set it on a marked field.",
                    BuildingKind::Townhouse => "Set it on a marked house.",
                    k if k.ground() == Ground::Shore => "Set it on a marked shore.",
                    _ => "Set it on a marked plot.",
                };
                (what.split('\n').next().unwrap_or_default().to_string(), to_do.to_string())
            }
            Tool::Demolish => (String::new(), "Click the building.".into()),
            Tool::Fish => ("Boats go out from every dock here, and bring in less from further off".into(), "Click a marked stretch of sea.".into()),
            Tool::Found => {
                let sea = self.by_sea_hint();
                let how = format!("Point at a place to see the village there would be. Green: room for one. Yellow: a tight fit. Red: hardly any. The rings are good places.{sea}");
                let how = how.trim_end_matches('.');
                match (&self.search.left, self.search.places.len()) {
                    (Some(left), 0) if left.is_empty() && self.search.ratings.is_empty() => (String::new(), "There is no free parcel next to this one.".into()),
                    (Some(_), _) => (how.into(), "Click a place to found it.".into()),
                    _ => (how.into(), "Looking round…".into()),
                }
            }
        };
        let to_do = if blocked.is_empty() { to_do } else { "It cannot be done yet.".into() };
        let mut costs: Vec<(Icon, String, String, bool)> = Vec::new();
        if let Tool::Build(kind) = tool {
            for (good, needs) in [(Good::Wood, kind.wood()), (Good::Stone, kind.stone())] {
                if needs > 0 {
                    let has = t.stock().get(good);
                    costs.push((good_icon(good), good_name(good).into(), format!("{needs} of {has}"), has >= needs));
                }
            }
            let builders = t.workers(Job::Builder).max(1);
            let who = if builders == 1 { "Work for one builder".to_string() } else { format!("Work for {builders} builders") };
            costs.push((Icon::Hammer, who, many(kind.labour().div_ceil(builders), "day", "days"), true));
        }
        // The card has it in full already if nothing can be done anywhere.
        let refusal = self.refusal.clone().filter(|_| blocked.is_empty());
        let away = if narrow { "Tap here to put the order away" } else { "Click here or press Esc to put the order away" };
        let mut put_away = false;
        let (corner, gap) = beside(ctx, gap);
        card(ctx, pen, "order", corner, gap, CARD, |ui| {
            heading(ui, pen, &over, &title, p.tone(Tone::Poor));
            pen.space(ui, 6.0);
            // The rest of the card is about this high, and has to fit as well.
            let most = (room.y - if narrow { 350.0 } else { 620.0 } * pen.k).max(80.0);
            egui::ScrollArea::vertical().max_height(most).auto_shrink([false, true]).show(ui, |ui| {
                for r in &blocked {
                    pen.words(ui, format!("{}.", r.full), Face::Bold, 18.0, p.tone(Tone::Poor));
                    if !r.fix.is_empty() {
                        pen.words(ui, format!("{}.", r.fix), Face::Text, 18.0, p.ink);
                    }
                    pen.space(ui, 6.0);
                }
            });
            if !what.is_empty() && blocked.is_empty() {
                pen.words(ui, format!("{what}."), Face::Text, 18.0, p.ink);
                pen.space(ui, 6.0);
            }
            for (icon, name, value, enough) in &costs {
                let mut row = pen.row(ui, 38.0);
                let end = row.width();
                row.icon(0.0, *icon);
                row.left(41.0, name, Face::Text, 19.0, p.ink);
                row.right(end, value, if *enough { Face::Text } else { Face::Bold }, 19.0, p.tone(if *enough { Tone::Plain } else { Tone::Poor }));
            }
            pen.space(ui, 10.0);
            let row = pen.bare_row(ui, 78.0);
            let k = pen.k;
            put_away = row.ui.interact(row.rect, egui::Id::unique("put the order away"), Sense::click()).clicked();
            pen.seal(row.ui.painter(), row.at(37.0), icon);
            let lines = [(to_do.as_str(), Face::Bold, p.ink), (away, Face::Text, p.dim)];
            let wide = (row.width() - 88.0) * k;
            let lines = lines.map(|(text, face, colour)| row.ui.painter().layout(text.into(), pen.font(face, 18.0), colour, wide));
            let mut y = row.rect.center().y - (lines[0].size().y + lines[1].size().y) / 2.0;
            for galley in lines {
                let high = galley.size().y;
                row.ui.painter().galley(pos2(row.at(88.0).x, y), galley, p.ink);
                y += high;
            }
            if let Some(why) = &refusal {
                pen.words(ui, why, Face::Text, 18.0, p.tone(Tone::Poor));
            }
            pen.space(ui, 12.0);
        });
        if put_away {
            self.put_tool_away();
        }
    }
}

/// The corner for a card about something in the world, `gap` from the edges: on a computer it is
/// over the map.
pub(super) fn beside(ctx: &egui::Context, gap: f32) -> (Align2, egui::Vec2) {
    if is_phone(ctx) { (Align2::LEFT_BOTTOM, vec2(gap, -gap)) } else { (Align2::RIGHT_BOTTOM, vec2(-16.0, -196.0)) }
}

/// What the player chooses of how the interface looks and how time goes by. `dragged` is the size
/// that the slider is at while it is held.
pub(crate) fn look_rows(ui: &mut Ui, pen: Pen, look: &mut Look, dragged: &mut Option<u32>) {
    let now = look.percent(ui.ctx());
    let mut row = pen.row(ui, 44.0);
    let end = row.width();
    row.left(0.0, "Size", Face::Text, 19.0, pen.p.ink);
    // The size is changed once the slider is let go, or it would run away from the pointer.
    let k = pen.k;
    let mut size = dragged.unwrap_or(now);
    let slider = row.put(70.0, vec2(end - 70.0, 30.0), |ui: &mut Ui| {
        ui.spacing_mut().slider_width = ui.available_width() - 66.0 * k;
        ui.add(egui::Slider::new(&mut size, Look::SIZES).step_by(5.0).suffix("%"))
    });
    if slider.dragged() {
        *dragged = Some(size);
    } else if dragged.take().is_some() || slider.changed() {
        look.size = Some(size);
    }
    let mut row = pen.row(ui, 44.0);
    row.left(0.0, "Style", Face::Text, 19.0, pen.p.ink).on_hover_text("For trying them out: each town has its own");
    row.put(70.0, vec2(end - 70.0, 30.0), |ui: &mut Ui| {
        let own = "The town's own";
        let now = look.dress.map_or(own, Dress::name);
        let choice = egui::ComboBox::from_id_salt("dress").width(ui.available_width()).selected_text(pen.rich(now, Face::Text, 18.0));
        choice
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut look.dress, None, own);
                for d in Dress::ALL {
                    ui.selectable_value(&mut look.dress, Some(d), d.name());
                }
            })
            .response
    });
    let mut row = pen.row(ui, 44.0);
    row.left(0.0, "Time", Face::Text, 19.0, pen.p.ink).on_hover_text("In real time days go by on their own, slowly. By turns nothing moves until you start one. It can be changed at any time");
    row.put(70.0, vec2(end - 70.0, 30.0), |ui: &mut Ui| {
        let choice = egui::ComboBox::from_id_salt("tempo").width(ui.available_width()).selected_text(pen.rich(look.tempo.says(), Face::Text, 18.0));
        choice
            .show_ui(ui, |ui| {
                for t in Tempo::all() {
                    ui.selectable_value(&mut look.tempo, t, t.says());
                }
            })
            .response
    });
}

/// A page by itself, `wide` across, in a corner of the window.
pub(crate) fn card(ctx: &egui::Context, pen: Pen, id: &str, corner: Align2, gap: egui::Vec2, wide: f32, inside: impl FnOnce(&mut Ui)) {
    let p = pen.p;
    egui::Area::new(egui::Id::unique(id)).anchor(corner, gap * pen.k).movable(false).show(ctx, |ui| {
        // As high as it was last time.
        let key = ui.scope_id().with("high");
        let high = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(0.0);
        let rect = Rect::from_min_size(ui.max_rect().min, vec2(wide * pen.k, high));
        pen.shadow(ui.painter(), rect);
        pen.surface(ui.painter(), rect, Stuff::Paper);
        let shown = ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.set_width(wide * pen.k);
            inside(ui);
        });
        let now = shown.response.rect;
        ui.painter().rect_stroke(now, 0.0, Stroke::new(p.width, p.line), egui::StrokeKind::Outside);
        if (now.height() - high).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(key, now.height()));
            ui.ctx().request_repaint();
        }
    });
}

/// The title of a card, with a smaller line `over` it.
pub(crate) fn heading(ui: &mut Ui, pen: Pen, over: &str, title: &str, _: egui::Color32) {
    let k = pen.k;
    let colour = pen.p.banner.text;
    let wide = ui.available_width();
    let title = ui.painter().layout(title.into(), pen.font(Face::Title, 27.0), colour, wide - (LEFT + RIGHT) * k);
    let line = if over.is_empty() { 0.0 } else { 20.0 * k };
    let (rect, _) = ui.allocate_exact_size(vec2(wide, line + title.size().y + (14.0 + style::EDGING) * k), Sense::hover());
    let painter = ui.painter();
    pen.heading(painter, rect);
    let at = rect.min + vec2(LEFT, 7.0) * k;
    if !over.is_empty() {
        pen.text(painter, at, Align2::LEFT_TOP, over, Face::Text, 16.0, colour);
    }
    painter.galley(at + vec2(0.0, line), title, colour);
}

/// Something to pick, with a line under its name: `under`, or what is in the way of it.
pub(super) fn plaque(ui: &mut Ui, pen: Pen, icon: Icon, name: &str, under: &str, why_not: Option<&Reason>, on: bool) -> Response {
    let (k, p) = (pen.k, pen.p);
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
    let (fill, ink, dim) = if on {
        (p.chosen.fill, p.chosen.text, p.chosen.text)
    } else if response.hovered() {
        (p.note.fill, p.note.text, p.note.text)
    } else {
        (p.button, if why_not.is_some() { p.dim } else { p.ink }, if why_not.is_some() { p.tone(Tone::Poor) } else { p.dim })
    };
    let under = why_not.map_or(under, |r| r.short.as_str());
    let edge = 1.0;
    let painter = ui.painter();
    painter.rect(rect, 0.0, fill, Stroke::new(edge, p.button_edge), egui::StrokeKind::Inside);
    let left: Pos2 = pos2(rect.left() + 9.0 * k, rect.center().y);
    pen.icon(painter, Rect::from_min_size(left - vec2(0.0, 16.0 * k), vec2(32.0, 32.0) * k), icon);
    pen.text(painter, left + vec2(41.0, -9.0) * k, Align2::LEFT_CENTER, name, Face::Text, 18.0, ink);
    pen.text(painter, left + vec2(41.0, 11.0) * k, Align2::LEFT_CENTER, under, Face::Italic, 15.0, dim);
    response
}

/// A number to drag, in the ledger's lettering.
fn sized<'a>(pen: Pen, drag: egui::DragValue<'a>) -> impl egui::Widget + 'a {
    move |ui: &mut Ui| {
        ui.style_mut().override_font_id = Some(pen.font(Face::Text, 18.0));
        ui.style_mut().drag_value_text_style = egui::TextStyle::Body;
        ui.spacing_mut().interact_size = ui.available_size();
        ui.spacing_mut().button_padding = egui::Vec2::ZERO;
        ui.add_sized(ui.available_size(), drag)
    }
}

/// How long what there is lasts, and in what colour to say so.
pub(super) fn lasts(has: u32, net: i64) -> (String, Tone) {
    match net {
        0 if has == 0 => ("none".to_string(), Tone::Plain),
        0 => ("steady".to_string(), Tone::Plain),
        1.. => ("growing".to_string(), Tone::Plain),
        _ => {
            let days = (i64::from(has) / -net) as u32;
            let tone = match days {
                0..=14 => Tone::Poor,
                15..=60 => Tone::Fair,
                _ => Tone::Plain,
            };
            (many(days, "day", "days"), tone)
        }
    }
}

/// What a building costs, in a few words.
pub(super) fn price(k: BuildingKind) -> String {
    let goods = [(k.wood(), "wood"), (k.stone(), "stone")].into_iter().filter(|g| g.0 > 0).map(|(n, what)| format!("{n} {what}"));
    goods.chain([format!("{} days’ work", k.labour())]).collect::<Vec<_>>().join(", ")
}

pub(super) fn not_sent(why: SendError) -> String {
    match why {
        SendError::NoTradingPost => "That needs a finished trading post".into(),
        SendError::NotEnough { has } => format!("There is only {has}"),
        SendError::NowhereToSend => "There is nowhere to send it".into(),
        SendError::NotAskedFor { left } => format!("They ask for only {left} more"),
        SendError::CannotPay => "They cannot pay for that now".into(),
    }
}

/// What a row is about, after its icon, and a word on it below.
/// How many days more or less a press asks of a route.
const DAYS_STEP: u32 = 10;

/// How a route is getting on, after a comma.
const fn going(g: Going) -> &'static str {
    match g {
        Going::Stocked => "well stocked",
        Going::Filling => "on its way",
        Going::NoneToSpare => "none to spare",
        Going::RoadFull => "road full",
        Going::NoPost => "no trading post",
        Going::NoWay => "no way there",
        Going::NoUse => "nobody needs it",
        Going::Stopped => "stopped",
    }
}

pub(super) fn not_routed(why: RouteError) -> String {
    match why {
        RouteError::NotTheirs => "Both towns have to be yours".into(),
        RouteError::NoTradingPost => "That needs a finished trading post".into(),
        RouteError::NoWay => "There is no way there".into(),
        RouteError::Days => format!("From {LEAST_DAYS} to {MOST_KEPT} days"),
    }
}

fn two_lines(row: &mut Row, pen: Pen, what: String, under: String) {
    let p = pen.p;
    let top = pos2(row.at(46.0).x, row.rect.top() + 16.0 * pen.k);
    let painter = row.ui.painter().clone();
    pen.text(&painter, top, Align2::LEFT_CENTER, what, Face::Text, 19.0, p.ink);
    pen.text(&painter, top + vec2(0.0, 19.0 * pen.k), Align2::LEFT_CENTER, under, Face::Italic, 16.0, p.dim);
}

pub(super) fn is_hard(t: &Town) -> bool {
    t.population() == 0 || t.groups.iter().any(|(_, g)| g.lacks(SCARCE))
}

pub(super) fn many(n: u32, one: &str, more: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { more })
}

/// Things after each other, as one says them.
pub(super) fn in_a_row(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => {
            let tail = |s: &String| if s.starts_with("Townsfolk") { s.clone() } else { s.to_lowercase() };
            let rest = first.iter().skip(1).map(tail);
            format!("{} and {}", std::iter::once(first[0].clone()).chain(rest).collect::<Vec<_>>().join(", "), tail(last))
        }
    }
}

fn with_article(name: &str) -> String {
    let an = name.starts_with(['A', 'E', 'I', 'O']);
    format!("{} {}", if an { "An" } else { "A" }, name.to_lowercase())
}

pub(super) fn good_icon(g: Good) -> Icon {
    match g {
        Good::Grain => Icon::Grain,
        Good::Wood => Icon::Wood,
        Good::Meat => Icon::Meat,
        Good::Fruit => Icon::Fruit,
        Good::Bread => Icon::Bread,
        Good::Beer => Icon::Beer,
        Good::Cider => Icon::Cider,
        Good::Stone => Icon::Stone,
        Good::Iron => Icon::Iron,
        Good::Tools => Icon::Tools,
        Good::Crafts => Icon::Crafts,
    }
}

pub(super) fn need_icon(n: Need) -> Icon {
    match n {
        Need::Food => Icon::Food,
        Need::Warmth => Icon::Warmth,
        Need::Shelter => Icon::Shelter,
        Need::Variety => Icon::Fruit,
        Need::Community => Icon::Community,
        Need::Drinks => Icon::Cider,
        Need::Connection => Icon::Connection,
        Need::Crafts => Icon::Crafts,
    }
}

pub(super) fn building_icon(k: BuildingKind) -> Icon {
    match k {
        BuildingKind::House | BuildingKind::Townhouse | BuildingKind::Urban => Icon::Shelter,
        BuildingKind::Farm => Icon::Grain,
        BuildingKind::Orchard => Icon::Fruit,
        BuildingKind::AnimalFarm => Icon::Meat,
        BuildingKind::WoodcuttersHut => Icon::Axe,
        BuildingKind::HuntsmansCabin => Icon::Bow,
        BuildingKind::Dock => Icon::Fish,
        BuildingKind::Church => Icon::Community,
        BuildingKind::TradingPost => Icon::Connection,
        BuildingKind::Quarry => Icon::Stone,
        BuildingKind::Bakery => Icon::Bread,
        BuildingKind::Brewery | BuildingKind::Alehouse => Icon::Beer,
        BuildingKind::Workshop => Icon::Crafts,
        BuildingKind::IronMine => Icon::Pick,
        BuildingKind::Blacksmith => Icon::Tools,
        BuildingKind::Schoolhouse => Icon::Read,
        BuildingKind::CiderPress => Icon::Cider,
        BuildingKind::GuildHall => Icon::Hall,
    }
}
