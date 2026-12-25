//! The secret ambitions (`sim::ambition`) as cards: the deal at the start, the player's own two, the
//! bell, and the end, when everybody's are turned over.

use eframe::egui::{self, Align2, Button, Color32, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sim::ambition::{Ambition, Ambitions, Ending, KEPT, OLD_VILLAGE_TOWNS, Realm, Suit};
use sim::ecs::Rng;

use super::ledger::{CARD, card, heading};
use super::*;
use crate::style::{Face, Icon, LEFT, RIGHT, suit};
use crate::style::NARROW;

/// The player's seat. The neighbours have the next ones.
const YOU: usize = 0;
/// How long a bell is to be seen (s).
const RINGS_S: f64 = 10.0;
/// Below this width of the window the cards lie under each other.
const ONE_COLUMN: f32 = 600.0;
/// How wide a card is, and the page they lie on, when they lie beside each other.
const CARD_WIDE: f32 = 236.0;
const GAP: f32 = 16.0;
const FOUR_WIDE: f32 = 4.0 * CARD_WIDE + 3.0 * GAP + LEFT + RIGHT;

const FULFILLED: &str = "Fulfilled";

/// The cards of one game, and what of them is on the screen.
pub(super) struct Table {
    game: Ambitions,
    /// What each seat holds.
    realms: Vec<Realm>,
    /// Those the player is about to keep, the first picked first.
    picked: Vec<Ambition>,
    /// The player looks at their own two.
    up: bool,
    /// The bell rang so often, and since when that has been on the screen.
    bell: Option<(usize, Option<f64>)>,
    /// The player has seen the end, and goes on in the same world.
    goes_on: bool,
}

impl Table {
    /// The cards lie over everything, and the game waits.
    fn waits(&self) -> bool {
        self.game.dealt(YOU).is_some() || self.game.ending().is_some() && !self.goes_on
    }
}

/// A card as it lies on the table.
struct Shown<'a> {
    ambition: Ambition,
    /// A word or two at its head.
    mark: &'a str,
    /// It stands out from the others.
    on: bool,
    /// Says what might give the player away.
    tells: bool,
}

impl TownPlay {
    /// Deals to the player and every neighbour. The neighbours keep any two.
    pub fn deal_ambitions(&mut self, seed: u64) {
        let mut rng = Rng::new(seed);
        let (ours, others): (Vec<usize>, Vec<usize>) = (0..self.villages.len()).partition(|k| self.county.is_players(*k));
        let hold = std::iter::once(ours).chain(others.into_iter().map(|k| vec![k]));
        let realms: Vec<Realm> = hold.map(|towns| Realm::new(&self.county, towns)).collect();
        let mut game = Ambitions::deal(&mut rng, realms.len());
        for seat in 1..realms.len() {
            game.keep_any(seat, &mut rng);
        }
        self.table = Some(Table { game, realms, picked: Vec::new(), up: false, bell: None, goes_on: false });
    }

    /// Whether the player has cards to choose or the game has just ended. No time passes then.
    pub(super) fn cards_wait(&self) -> bool {
        self.table.as_ref().is_some_and(Table::waits)
    }

    pub(super) fn shows_ambitions(&self) -> bool {
        self.table.as_ref().is_some_and(|t| t.up)
    }

    /// Shows the player their two cards, or puts them down again.
    pub(super) fn turn_up_ambitions(&mut self) {
        if let Some(t) = &mut self.table {
            t.up = !t.up;
            self.settings &= !t.up;
        }
    }

    pub(super) fn put_ambitions_down(&mut self) {
        if let Some(t) = &mut self.table {
            t.up = false;
        }
    }

    /// In the evening of each day: who has fulfilled what.
    pub(super) fn judge_ambitions(&mut self) {
        let ours: Vec<usize> = (0..self.villages.len()).filter(|k| self.county.is_players(*k)).collect();
        let county = &self.county;
        let Some(t) = &mut self.table else { return };
        t.realms[YOU].towns = ours;
        let before = t.game.clone();
        let rings = t.game.judge(county, &t.realms);
        self.ring(&before, rings);
    }

    /// Tells the player of cards that have been fulfilled, and only of their own which they were.
    fn ring(&mut self, before: &Ambitions, rings: usize) {
        let Some(t) = self.table.as_mut().filter(|_| rings > 0) else { return };
        let cards = |g: &Ambitions| g.hand(YOU).map_or(Vec::new(), |h| h.to_vec());
        let own = cards(before).into_iter().zip(cards(&t.game)).filter(|(was, is)| was != is).map(|(_, is)| is.ambition);
        let own: Vec<Ambition> = own.collect();
        let ended = t.game.ending().is_some();
        t.bell = (!ended).then_some((rings, None));
        let day = self.town().tick;
        for a in own {
            self.tell(day, format!("You fulfilled an ambition: {}", name(a).to_lowercase()), Tone::Good);
        }
        self.tell(day, rung(rings), Tone::Trade);
        if ended {
            self.end_game();
        }
    }

    fn end_game(&mut self) {
        self.paused = true;
        self.put_tool_away();
        self.put_ambitions_down();
        let day = self.town().tick;
        self.tell(day, format!("The game ended. {}", self.who_won()), Tone::Trade);
    }

    fn seat_name(&self, seat: usize) -> String {
        if seat == YOU {
            return "You".into();
        }
        let village = self.table.as_ref().and_then(|t| t.realms[seat].towns.first());
        village.map_or(String::new(), |k| self.villages[*k].name.trim_end_matches(NEIGHBOUR).to_string())
    }

    fn who_won(&self) -> String {
        let Some(t) = &self.table else { return String::new() };
        let winners = t.game.winners();
        let what = match t.game.ending() {
            Some(Ending::Fulfilled) => "fulfilled both ambitions",
            _ => "fulfilled the most",
        };
        match winners.as_slice() {
            [] => "Nobody fulfilled an ambition.".into(),
            [one] => format!("{} {what}.", self.seat_name(*one)),
            all => {
                let names: Vec<String> = all.iter().map(|s| self.seat_name(*s)).collect();
                format!("{} {what} and share it.", names.join(" and "))
            }
        }
    }

    /// Everything of the cards that is on the screen.
    pub(super) fn ambitions(&mut self, ctx: &egui::Context, pen: Pen) {
        let Some(t) = &self.table else { return };
        if t.game.dealt(YOU).is_some() {
            self.choose(ctx, pen);
        } else if t.waits() {
            self.the_end(ctx, pen);
        } else {
            self.own_cards(ctx, pen);
            self.bell(ctx, pen);
        }
    }

    fn choose(&mut self, ctx: &egui::Context, pen: Pen) {
        let Some(t) = &mut self.table else { return };
        let Some(dealt) = t.game.dealt(YOU).copied() else { return };
        let ready = t.picked.len() == KEPT;
        let (mut tapped, mut keeps) = (None, false);
        let over = "Before the first house goes up";
        spread(ctx, pen, "ambitions dealt", over, "Keep two of four", |ui, pen, part| match part {
            Part::Body(wide) => {
                pen.words(ui, "The first to fulfil both ends the game. Nobody else sees what you keep.", Face::Text, 19.0, pen.p.ink);
                pen.space(ui, 8.0);
                let faces = dealt.map(|ambition| {
                    let on = t.picked.contains(&ambition);
                    let mark = if on { "Kept" } else if ready { "Goes back" } else { "Keep this" };
                    Shown { ambition, mark, on, tells: false }
                });
                tapped = tapped.or(lay(ui, pen, &faces, wide, true));
            }
            Part::Foot => {
                let text = match t.picked.as_slice() {
                    [] => "Keep two of these four.",
                    [_] => "Keep one more.",
                    _ => "The other two go back unseen.",
                };
                keeps |= foot(ui, pen, text, "Keep these two", ready);
            }
        });
        if let Some(a) = tapped {
            if t.picked.contains(&a) {
                t.picked.retain(|b| *b != a);
            } else {
                t.picked.push(a);
                // A third takes the place of the first.
                let more = t.picked.len().saturating_sub(KEPT);
                t.picked.drain(..more);
            }
        }
        if let (true, [a, b]) = (keeps, t.picked.as_slice()) {
            let kept = t.game.keep(YOU, [*a, *b]);
            debug_assert_eq!(kept, Ok(()));
            // So that it is seen where they went.
            t.up = true;
        }
    }

    fn the_end(&mut self, ctx: &egui::Context, pen: Pen) {
        let Some(t) = &self.table else { return };
        let winners = t.game.winners();
        let title = match winners.as_slice() {
            [] => "Nobody won".to_string(),
            [YOU] => "You won".into(),
            [one] => format!("{} won", self.seat_name(*one)),
            _ => "A shared win".into(),
        };
        let over = if t.game.ending() == Some(Ending::TimeUp) { "The latest finish" } else { "The game has ended" };
        let mut on = false;
        spread(ctx, pen, "ambitions shown", over, &title, |ui, pen, part| match part {
            Part::Body(wide) => {
                pen.words(ui, self.who_won(), Face::Text, 19.0, pen.p.ink);
                let seats: Vec<usize> = (0..t.game.seats()).collect();
                // Two seats fill a row of a wide page.
                for some in seats.chunks(if wide >= FOUR_WIDE { 2 } else { 1 }) {
                    pen.space(ui, 6.0);
                    let row = pen.bare_row(ui, 30.0);
                    for (n, seat) in some.iter().enumerate() {
                        let whose = if *seat == YOU { "What you were after".to_string() } else { format!("What {} was after", self.seat_name(*seat)) };
                        let at = row.at(n as f32 * 2.0 * (CARD_WIDE + GAP));
                        pen.text(row.ui.painter(), at, Align2::LEFT_CENTER, whose, Face::Bold, 20.0, pen.p.ink);
                    }
                    let cards = some.iter().filter_map(|s| t.game.shown(*s)).flatten();
                    let faces = cards.map(|c| Shown { ambition: c.ambition, mark: if c.fulfilled { FULFILLED } else { "Not fulfilled" }, on: c.fulfilled, tells: false });
                    lay(ui, pen, &faces.collect::<Vec<_>>(), wide, false);
                }
            }
            Part::Foot => on |= foot(ui, pen, "The world stays as it is.", "Carry on in it", true),
        });
        if on && let Some(t) = &mut self.table {
            t.goes_on = true;
        }
    }

    fn own_cards(&mut self, ctx: &egui::Context, pen: Pen) {
        let Some(t) = self.table.as_ref().filter(|t| t.up) else { return };
        let Some(cards) = t.game.hand(YOU) else { return };
        let room = ctx.content_rect().size();
        let narrow = room.x < NARROW;
        let top = if narrow { 90.0 } else { super::desk::under_clock(ctx, pen.k) } * pen.k;
        let mut pen = pen;
        if narrow {
            pen.k = ((room.x - 20.0) / CARD).min(1.0).max(pen.k);
        }
        let wide = if narrow { CARD } else { 440.0 };
        let left = if narrow { 10.0 / pen.k } else { 26.0 };
        let over = if t.game.ending().is_some() { "The game has ended" } else { "Nobody else knows them" };
        let mut down = false;
        let (corner, left) = if narrow { (Align2::LEFT_TOP, left) } else { (Align2::RIGHT_TOP, -16.0) };
        card(ctx, pen, "ambitions", corner, vec2(left, top / pen.k), wide, |ui| {
            heading(ui, pen, over, "Your ambitions", pen.p.ink);
            pen.space(ui, 10.0);
            let most = (room.y - top - 180.0 * pen.k).max(120.0);
            egui::ScrollArea::vertical().max_height(most).min_scrolled_height(most).auto_shrink([false, true]).show(ui, |ui| {
                let faces = cards.map(|c| Shown { ambition: c.ambition, mark: if c.fulfilled { FULFILLED } else { "" }, on: c.fulfilled, tells: true });
                lay(ui, pen, &faces, wide, false);
            });
            pen.space(ui, 10.0);
            let mut row = pen.bare_row(ui, 38.0);
            let button = Button::new(pen.rich("Put them down", Face::Text, 18.0));
            down = row.put(0.0, vec2(row.width(), 36.0), button).clicked();
            pen.space(ui, 14.0);
        });
        if down {
            self.put_ambitions_down();
        }
    }

    fn bell(&mut self, ctx: &egui::Context, pen: Pen) {
        let covered = self.covers(ctx);
        let Some(t) = &mut self.table else { return };
        let Some((rings, since)) = &mut t.bell else { return };
        let now = ctx.input(|i| i.time);
        let since = *since.get_or_insert(now);
        let text = rung(*rings);
        let room = ctx.content_rect().size();
        let mut pen = pen;
        let free = if room.x - covered < CARD { room.x } else { room.x - covered };
        pen.k = pen.k.max(((free - 20.0) / 470.0).min(0.9));
        let k = pen.k;
        let mut gone = now - since > RINGS_S;
        // Clear of the clock above and the tabs beside it.
        let area = egui::Area::new(egui::Id::unique("bell")).order(egui::Order::Foreground).pivot(Align2::CENTER_BOTTOM);
        area.fixed_pos(pos2(free / 2.0, room.y - 40.0)).show(ctx, |ui| {
            let galley = ui.painter().layout(text, pen.font(Face::Text, 20.0), pen.p.note.text, (free - 40.0 - 90.0 * k).min(390.0 * k));
            let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 90.0 * k, galley.size().y.max(48.0 * k) + 20.0 * k), Sense::click());
            ui.painter().rect(rect, 0.0, pen.p.note.fill, Stroke::new(pen.p.width, pen.p.line), StrokeKind::Inside);
            pen.icon(ui.painter(), Rect::from_center_size(pos2(rect.left() + 38.0 * k, rect.center().y), vec2(48.0, 48.0) * k), Icon::Bell);
            ui.painter().galley(pos2(rect.left() + 72.0 * k, rect.center().y - galley.size().y / 2.0), galley, pen.p.note.text);
            gone |= response.clicked();
        });
        if gone {
            t.bell = None;
        }
    }

    /// Buttons that do what the rules cannot yet, to try the bell and the end.
    pub fn try_ambitions(&mut self, ui: &mut Ui) {
        let Some(t) = self.table.as_mut().filter(|t| t.game.is_ready() && t.game.ending().is_none()) else { return };
        let before = t.game.clone();
        let mut done = None;
        let mut late = false;
        egui::CollapsingHeader::new("Try the ambitions").default_open(true).show(ui, |ui| {
            for (n, c) in t.game.hand(YOU).into_iter().flatten().enumerate() {
                let text = format!("Fulfil your {}", if n == 0 { "first" } else { "second" });
                if ui.add_enabled(!c.fulfilled, Button::new(text)).on_hover_text(name(c.ambition)).clicked() {
                    done = Some((YOU, c.ambition));
                }
            }
            for seat in 1..t.game.seats() {
                let next = t.game.hand(seat).into_iter().flatten().find(|c| !c.fulfilled);
                if ui.button(format!("Fulfil one of neighbour {seat}'s")).clicked() {
                    done = next.map(|c| (seat, c.ambition));
                }
            }
            late = ui.button("Call the latest finish").on_hover_text("One fulfilled beats none").clicked();
        });
        let rings = done.map_or(0, |d| t.game.fulfil(&[d]));
        if late {
            t.game.time_up();
            self.end_game();
        }
        self.ring(&before, rings);
    }
}

/// The two parts of a spread: what may be long, `wide` as counted by the pen, and what is always
/// there under it.
enum Part {
    Body(f32),
    Foot,
}

/// A page over everything else, which has to be dealt with first.
fn spread(ctx: &egui::Context, pen: Pen, id: &str, over: &str, title: &str, mut inside: impl FnMut(&mut Ui, Pen, Part)) {
    let room = ctx.content_rect().size();
    let mut pen = pen;
    let wide = if room.x < ONE_COLUMN { CARD } else { FOUR_WIDE };
    pen.k = if room.x < ONE_COLUMN { ((room.x - 20.0) / wide).min(1.0) } else { ((room.x - 40.0) / wide).min(pen.k.max(0.8)) };
    let (p, k) = (pen.p, pen.k);
    let frame = egui::Frame::NONE.fill(p.page).stroke(Stroke::new(p.width, p.line));
    egui::Modal::new(egui::Id::unique(id)).frame(frame).backdrop_color(Color32::from_black_alpha(150)).show(ctx, |ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        ui.set_width(wide * k);
        heading(ui, pen, over, title, p.tone(Tone::Poor));
        pen.space(ui, 6.0);
        let most = (room.y - 190.0 * k).max(80.0);
        egui::ScrollArea::vertical().max_height(most).min_scrolled_height(most).auto_shrink([false, true]).show(ui, |ui| inside(ui, pen, Part::Body(wide)));
        pen.space(ui, 12.0);
        inside(ui, pen, Part::Foot);
        pen.space(ui, 14.0);
    });
}

/// A few words, and the button that ends it.
fn foot(ui: &mut Ui, pen: Pen, text: &str, does: &str, can: bool) -> bool {
    let mut row = pen.bare_row(ui, 46.0);
    let end = row.width();
    let wide = 150.0;
    let galley = row.ui.painter().layout(text.into(), pen.font(Face::Bold, 18.0), pen.p.ink, (end - wide - 12.0) * pen.k);
    let at = row.at(0.0) - vec2(0.0, galley.size().y / 2.0);
    row.ui.painter().galley(at, galley, pen.p.ink);
    let mut button = Button::new(pen.rich(does, Face::Bold, 18.0).color(if can { pen.p.chosen.text } else { pen.p.dim }));
    if can {
        button = button.fill(pen.p.chosen.fill);
    }
    row.put_if(can, end - wide, vec2(wide, 44.0), button).clicked()
}

/// Lays cards beside each other on a page `wide` across, or under each other if that is narrow.
/// Says which was clicked, if they `can` be.
fn lay(ui: &mut Ui, pen: Pen, faces: &[Shown], wide: f32, can: bool) -> Option<Ambition> {
    let k = pen.k;
    let beside = wide >= FOUR_WIDE;
    let across = if beside { CARD_WIDE } else { wide - LEFT - RIGHT } * k;
    let inside = across - 32.0 * k;
    let texts: Vec<_> = faces
        .iter()
        .map(|f| {
            let lay = |text: String, face, size, colour| ui.painter().layout(text, pen.font(face, size), colour, inside);
            let mut all = vec![
                lay(name(f.ambition).into(), Face::Title, 27.0, pen.p.ink),
                lay(goal(f.ambition), Face::Text, 18.0, pen.p.ink),
            ];
            if f.tells {
                all.push(lay(format!("What gives you away: {}", tell(f.ambition)), Face::Italic, 17.0, pen.p.dim));
            }
            if let Some(what) = f.ambition.waits_for().filter(|_| f.mark != FULFILLED) {
                all.push(lay(format!("Not in the game yet: it needs {what}."), Face::Italic, 16.0, pen.p.tone(Tone::Poor)));
            }
            all
        })
        .collect();
    let head = 36.0 * k;
    let space = 7.0 * k;
    let high = |t: &Vec<std::sync::Arc<egui::Galley>>| head + 14.0 * k + t.iter().map(|g| g.size().y + space).sum::<f32>() + 6.0 * k;
    let picture = if beside { 58.0 * k } else { 0.0 };
    let most = texts.iter().map(high).fold(0.0, f32::max) + picture;
    let mut clicked = None;
    let mut draw = |ui: &mut Ui, f: &Shown, texts: Vec<std::sync::Arc<egui::Galley>>, rect: Rect| {
        let p = pen.p;
        let response = ui.interact(rect, ui.scope_id().with(f.ambition as usize), if can { Sense::click() } else { Sense::hover() });
        let hot = can && response.hovered();
        let cloth = suit(f.ambition.suit());
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, p.button);
        let top = Rect::from_min_size(rect.min, vec2(rect.width(), head));
        painter.rect_filled(top, 0.0, cloth.fill);
        pen.text(painter, pos2(top.left() + 16.0 * k, top.center().y), Align2::LEFT_CENTER, suit_name(f.ambition.suit()), Face::Caps, 22.0, cloth.text);
        pen.text(painter, pos2(top.right() - 14.0 * k, top.center().y), Align2::RIGHT_CENTER, f.mark, Face::Bold, 17.0, cloth.text);
        let mut at = pos2(rect.left() + 16.0 * k, top.bottom() + 12.0 * k);
        if beside {
            pen.icon(painter, Rect::from_min_size(at, vec2(48.0, 48.0) * k), suit_icon(f.ambition.suit()));
            at.y += picture;
        }
        for galley in texts {
            let y = galley.size().y + space;
            painter.galley(at, galley, p.ink);
            at.y += y;
        }
        let (width, colour) = if f.on { (p.width + 2.0, p.ink) } else if hot { (p.width, p.ink) } else { (1.0, p.button_edge) };
        painter.rect_stroke(rect, 0.0, Stroke::new(width, colour), StrokeKind::Inside);
        if response.clicked() {
            clicked = Some(f.ambition);
        }
    };
    if beside {
        let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), most), Sense::hover());
        for (n, (f, texts)) in faces.iter().zip(texts).enumerate() {
            let left = whole.left() + (LEFT + n as f32 * (CARD_WIDE + GAP)) * k;
            draw(ui, f, texts, Rect::from_min_size(pos2(left, whole.top()), vec2(across, most)));
        }
    } else {
        for (f, texts) in faces.iter().zip(texts) {
            let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), high(&texts) + 8.0 * k), Sense::hover());
            draw(ui, f, texts, Rect::from_min_max(pos2(whole.left() + LEFT * k, whole.top()), pos2(whole.left() + LEFT * k + across, whole.bottom() - 8.0 * k)));
        }
    }
    clicked
}

fn rung(times: usize) -> String {
    match times {
        1 => "A bell rings across the map: somebody has fulfilled an ambition".into(),
        n => format!("A bell rings {n} times across the map: {n} ambitions have been fulfilled"),
    }
}

fn suit_name(s: Suit) -> &'static str {
    match s {
        Suit::Hearth => "Hearth",
        Suit::Town => "Town",
        Suit::Realm => "Realm",
    }
}

fn suit_icon(s: Suit) -> Icon {
    match s {
        Suit::Hearth => Icon::Warmth,
        Suit::Town => Icon::Shelter,
        Suit::Realm => Icon::Connection,
    }
}

fn name(a: Ambition) -> &'static str {
    match a {
        Ambition::FullLarder => "The full larder",
        Ambition::OldVillage => "The old village",
        Ambition::LetteredTown => "The lettered town",
        Ambition::OldWood => "The old wood",
        Ambition::GreatWork => "The great work",
        Ambition::LongLine => "The long line",
        Ambition::FullMarket => "The full market",
        Ambition::QuietHand => "The quiet hand",
        Ambition::OpenRoad => "The open road",
        Ambition::SwornRealm => "The sworn realm",
        Ambition::FiveLands => "The five lands",
        Ambition::Peacemaker => "The peacemaker",
    }
}

fn goal(a: Ambition) -> String {
    match a {
        Ambition::FullLarder => "Every town you hold eats well through three winters running.",
        Ambition::OldVillage => return format!("Your first houses still stand, as houses, on the day you hold {OLD_VILLAGE_TOWNS} towns."),
        Ambition::LetteredTown => "Nine in ten grown people in one town can read.",
        Ambition::OldWood => "A great forest still stands with three of your towns around it.",
        Ambition::GreatWork => "Finish one building that takes the stone of three towns.",
        Ambition::LongLine => "Three keepers in one hall, each taught by the one before.",
        Ambition::FullMarket => return format!("One town of yours has a trading post and some of all {} goods in store.", Good::ALL.len()),
        Ambition::QuietHand => "Your towns grow for a full year and you place nothing yourself.",
        Ambition::OpenRoad => "Half the towns on the map live on goods you carry.",
        Ambition::SwornRealm => "Two villages in three follow you for a full year.",
        Ambition::FiveLands => "One unbroken road of yours joins coast, forest, valley, hills and mountains.",
        Ambition::Peacemaker => "Two rival realms settle a quarrel on terms you offered.",
    }
    .into()
}

/// What a sharp neighbour might notice.
fn tell(a: Ambition) -> &'static str {
    match a {
        Ambition::FullLarder => "you buy grain in summer, when nobody needs it.",
        Ambition::OldVillage => "you will not build over that shabby corner.",
        Ambition::LetteredTown => "two schools, and few hands at harvest.",
        Ambition::OldWood => "you buy wood you could have felled.",
        Ambition::GreatWork => "every quarry is busy and nothing new is tiled.",
        Ambition::LongLine => "you turn down better people for a pupil.",
        Ambition::FullMarket => "you pay too much for the last few things.",
        Ambition::QuietHand => "you have gone very quiet.",
        Ambition::OpenRoad => "your carts are in everybody’s market.",
        Ambition::SwornRealm => "you feed villages that are not yours.",
        Ambition::FiveLands => "you bridge rivers that lead nowhere yet.",
        Ambition::Peacemaker => "you turn up to every argument.",
    }
}
