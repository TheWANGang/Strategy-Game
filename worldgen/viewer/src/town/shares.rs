//! Where a good of a town goes in a day, and the sliders that change it: what people have, what each
//! kind of workplace takes, and what the player's other towns are sent. All of it goes by itself
//! until the player drags a share. That one is then as they set it, until they hand it back.

use eframe::egui::{self, Align2, Color32, Rect, Stroke, Ui, pos2, vec2};
use sim::town::YEAR_DAYS;
use sim::town::routes::Going;
use sim::town::shares::Takes;

use super::ledger::{good_icon, lasts, many};
use super::*;
use crate::style::{Face, Icon, Pen, Row, Tone};

/// Food for fewer days than this is worth a warning before a share is let go.
const LITTLE_FOOD_DAYS: i64 = 30;

/// Whom the player can give a share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whom {
    Work(BuildingKind),
    Town(usize),
}

/// What is laid open of the stores.
#[derive(Debug, Default)]
pub(super) struct Shares {
    good: Option<Good>,
    /// The share under the pointer and how far it has been dragged. It counts once it is let go.
    dragged: Option<(Whom, u32)>,
    /// It has just been laid open, and is to be brought into view.
    is_new: bool,
}

impl Shares {
    pub(super) fn is_open(&self, good: Good) -> bool {
        self.good == Some(good)
    }

    /// Lays a good open, or closes it again.
    pub(super) fn turn_to(&mut self, good: Good) {
        *self = Self { good: Some(good).filter(|_| !self.is_open(good)), dragged: None, is_new: true };
    }
}

enum Sign {
    Shield(Job),
    Icon(Icon),
}

/// One share.
struct Line {
    sign: Sign,
    colour: Color32,
    name: String,
    /// What comes of it.
    says: String,
    tone: Tone,
    hint: String,
    a_day: u32,
    /// What really goes there, if that is less.
    goes: u32,
    /// Whose it is, how much they could be given, and whether the player has set it.
    slide: Option<(Whom, u32, bool)>,
}

const fn hue(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const PEOPLE: Color32 = hue(0xe3b23c);
const PENS: Color32 = hue(0xd9a49f);
const WORN: Color32 = hue(0x6f9b5a);
const SPOILT: Color32 = hue(0x6d675f);
const TOWNS: [Color32; 4] = [hue(0x235480), hue(0x74a8cf), hue(0x1b3b59), hue(0x5a93a8)];

const fn colour(k: BuildingKind) -> Color32 {
    match k {
        BuildingKind::Bakery => hue(0xb9742c),
        BuildingKind::AnimalFarm => hue(0xd0706a),
        BuildingKind::Brewery => hue(0x8f6bb0),
        BuildingKind::CiderPress => hue(0xa8b545),
        BuildingKind::Blacksmith => hue(0x5f6f86),
        _ => hue(0x9a8f80),
    }
}

/// What a workplace of a kind makes out of so much of a good.
fn makes_of(kind: BuildingKind, good: Good, a_day: u32) -> u32 {
    let each = kind.uses().iter().find(|(g, _)| *g == good).map_or(1, |(_, n)| *n);
    a_day / each * kind.lot()
}

fn low(g: Good) -> String {
    good_name(g).to_lowercase()
}

impl TownPlay {
    /// The shares of the good that is laid open, if it is this one.
    pub(super) fn shares_of(&mut self, ui: &mut Ui, pen: Pen, good: Good) {
        if !self.shares.is_open(good) {
            return;
        }
        let ours = self.is_ours();
        let lines = self.share_lines(good);
        let (made, used) = self.town().flow(good);
        let sent: u32 = lines.iter().filter(|l| matches!(l.slide, Some((Whom::Town(_), ..)))).map(|l| l.goes).sum();
        let top = ui.cursor().top();
        pen.space(ui, 6.0);
        if lines.is_empty() {
            pen.words(ui, "Nobody here has any use for it just now.", Face::Italic, 17.0, pen.p.dim);
            return;
        }
        split_bar(ui, pen, &lines, made);
        if ours && lines.iter().any(|l| l.slide.is_some()) {
            let (says, tone) = self.what_comes_of_it(good);
            strip(ui, pen, &says, tone);
        }
        let (mut set, mut leave) = (None, None);
        for l in &lines {
            let mut row = pen.row(ui, 48.0);
            let end = row.width();
            draw(&mut row, pen, l);
            let Some((whom, most, is_set)) = l.slide.filter(|_| ours) else {
                row.right(end - 34.0, l.a_day, Face::Bold, 19.0, pen.p.ink);
                continue;
            };
            let held = self.shares.dragged.filter(|d| d.0 == whom);
            let mut n = held.map_or(l.a_day, |d| d.1);
            row.right(end - 34.0, n, Face::Bold, 19.0, if held.is_some() { pen.p.tone(Tone::Trade) } else { pen.p.ink });
            let slider = |ui: &mut Ui| {
                ui.spacing_mut().slider_width = ui.available_width();
                ui.add(egui::Slider::new(&mut n, 0..=most.max(1)).show_value(false))
            };
            let r = row.put_if(most > 0, end - 212.0, vec2(140.0, 28.0), slider).on_hover_text(&l.hint);
            if r.changed() {
                self.shares.dragged = Some((whom, n));
            }
            let let_go = !r.dragged() && !r.is_pointer_button_down_on();
            if let Some((_, n)) = self.shares.dragged.filter(|d| d.0 == whom && let_go) {
                set = Some((whom, n));
            }
            let mut by_itself = !is_set;
            let tick = egui::Checkbox::without_text(&mut by_itself);
            let hint = "On: they see to it themselves. Off: it stays as you set it";
            if row.put(end - 20.0, vec2(18.0, 24.0), tick).on_hover_text(hint).changed() {
                if by_itself { leave = Some(whom) } else { set = Some((whom, l.a_day)) }
            }
        }
        let net = i64::from(made) - i64::from(used) - i64::from(sent);
        let (left, tone) = how_long(self.town().stock().get(good), net);
        let mut row = pen.bare_row(ui, 36.0);
        let end = row.width();
        let says = if net < 0 { format!("Out of the store, which lasts {left}") } else { "Left over, for the store".into() };
        row.left(16.0, says, Face::Italic, 17.0, pen.p.tone(if net < 0 { tone } else { Tone::Plain }));
        row.right(end - 34.0, net.unsigned_abs(), Face::Text, 19.0, pen.p.ink);
        pen.space(ui, 8.0);
        if std::mem::take(&mut self.shares.is_new) {
            let all = Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
            // From its top, or all of it if there is room.
            let to = if all.height() > ui.clip_rect().height() { Some(egui::Align::Min) } else { None };
            ui.scroll_to_rect(all, to);
        }
        if let Some((whom, n)) = set {
            self.shares.dragged = None;
            self.share_out(whom, good, n);
        }
        if let Some(whom) = leave {
            self.leave_to_them(whom, good);
        }
    }

    fn share_lines(&self, good: Good) -> Vec<Line> {
        let t = self.town();
        let split = t.split(good);
        let mut out = Vec::new();
        let mut plain = |icon, colour, name: &str, says: &str, a_day| {
            if a_day > 0 {
                out.push(Line { sign: Sign::Icon(icon), colour, name: name.into(), says: says.into(), tone: Tone::Plain, hint: String::new(), a_day, goes: a_day, slide: None });
            }
        };
        let how = match good {
            Good::Wood => "burnt in their homes",
            Good::Beer | Good::Cider => "drunk",
            Good::Crafts => "bought for their homes",
            _ => "eaten, the cheapest food first",
        };
        plain(Icon::Community, PEOPLE, "People", how, split.people);
        plain(Icon::Meat, PENS, "Pens behind houses", "for their animals", split.pens);
        plain(Icon::Tools, WORN, "Worn out", "on farms and in quarries", split.worn);
        let spoilt = split.spoilt;
        out.extend(split.work.iter().map(|w| self.work_line(good, w)));
        out.extend(self.town_lines(good));
        if spoilt > 0 {
            out.push(Line { sign: Sign::Icon(good_icon(good)), colour: SPOILT, name: "Gone bad".into(), says: "the more there is in store".into(), tone: Tone::Plain, hint: String::new(), a_day: spoilt, goes: spoilt, slide: None });
        }
        out
    }

    fn work_line(&self, good: Good, w: &Takes) -> Line {
        let t = self.town();
        let makes = w.kind.makes().map_or_else(String::new, |g| format!("makes {} {}", makes_of(w.kind, good, w.now), low(g)));
        let hands = t.workers(w.job);
        let (says, tone) = match w.set {
            Some(n) if n > w.now && w.could < n => (format!("{makes}, for want of hands"), Tone::Poor),
            Some(n) if n > w.now => (format!("{makes}, for want of {}", low(good)), Tone::Poor),
            _ => (format!("{makes}, {hands} at work"), Tone::Plain),
        };
        let places = t.places(w.job).unwrap_or(0);
        Line {
            sign: Sign::Shield(w.job),
            colour: colour(w.kind),
            name: building_name(w.kind).into(),
            says,
            tone,
            hint: format!("{hands} of {places} places are taken. With all of them it could take {} a day. If it takes more hands, posts are opened for them when you let go", w.most),
            a_day: w.set.unwrap_or(w.now),
            goes: w.now,
            slide: Some((Whom::Work(w.kind), w.most.max(w.now).max(w.set.unwrap_or(0)), w.set.is_some())),
        }
    }

    /// The player's other towns that can be sent some.
    fn town_lines(&self, good: Good) -> Vec<Line> {
        let from = self.here;
        if !self.is_ours() || !self.county.trades(from) {
            return Vec::new();
        }
        let others = (0..self.villages.len()).filter(|k| *k != from && self.county.is_players(*k));
        let lines = others.enumerate().filter_map(|(nth, to)| {
            let room = self.county.carries(from, to)?;
            let days = many(self.county.days(from, to)?, "day", "days");
            let there = &self.county.towns[to];
            let route = self.county.routes().iter().find(|r| (r.from, r.to, r.good) == (from, to, good) && r.going != Going::Stopped);
            let set = route.and_then(|r| r.a_day);
            let (made, used) = there.flow(good);
            let has = match i64::from(made) - i64::from(used) {
                0 => format!("has {}", there.stock().get(good)),
                net => format!("has {}, {}{} a day", there.stock().get(good), if net > 0 { "+" } else { "−" }, net.abs()),
            };
            let (says, tone) = match route {
                Some(r) if set.is_some_and(|n| n > 0) && r.going == Going::RoadFull => ("the road is full".into(), Tone::Poor),
                Some(r) if set.is_some_and(|n| n > 0) && r.going == Going::NoneToSpare => (format!("there is too little {}", low(good)), Tone::Poor),
                Some(r) if set.is_none() => (format!("{has}. Kept stocked for {} days", r.days), Tone::Plain),
                _ => (has, Tone::Plain),
            };
            // What is made here, twice over, is as fine as the slider needs to be.
            let most = room.min((self.town().flow(good).0 * 2).max(40)).max(set.unwrap_or(0));
            Some(Line {
                sign: Sign::Icon(Icon::Connection),
                colour: TOWNS[nth % TOWNS.len()],
                name: format!("To {}", self.villages[to].name),
                says,
                tone,
                hint: format!("{days} away. The way carries {room} goods a day, of all kinds together. This many leave every morning, before anything else"),
                a_day: set.unwrap_or(0),
                goes: set.unwrap_or(0).min(room),
                slide: Some((Whom::Town(to), most, set.is_some())),
            })
        });
        lines.collect()
    }

    /// The posts it takes to work up so much, if there are too few.
    fn more_posts(&self, kind: BuildingKind, good: Good, a_day: u32) -> Option<Command> {
        let t = self.town();
        let split = t.split(good);
        let w = split.work.iter().find(|w| w.kind == kind)?;
        let places = t.places(w.job)?;
        let count = (a_day * places).div_ceil(w.most.max(1)).min(places);
        (count > t.posts(w.job)).then_some(Command::SetPosts { job: w.job, count })
    }

    /// What the share that is being dragged would change, or how to go about it.
    fn what_comes_of_it(&self, good: Good) -> (String, Tone) {
        let (kind, n) = match self.shares.dragged {
            Some((Whom::Work(kind), n)) => (kind, n),
            Some((Whom::Town(to), n)) => return self.what_comes_of_sending(good, to, n),
            None => return ("Drag a share. It stays as you set it, and the rest goes by itself.".into(), Tone::Plain),
        };
        let before = self.town();
        let mut after = before.if_shared(kind, good, Some(n));
        let mut says = Vec::new();
        if let Some(c @ Command::SetPosts { job, count }) = self.more_posts(kind, good, n) {
            let _ = after.apply(&c);
            let more = count - before.posts(job);
            let come = after.workers(job).saturating_sub(before.workers(job));
            let free = if come < more { ", though not that many are free" } else { "" };
            says.push(format!("{} for {}{free}", many(more, "more post", "more posts"), job_name(job).to_lowercase()));
        }
        for g in Good::ALL {
            let by = i64::from(after.flow(g).0) - i64::from(before.flow(g).0);
            if by != 0 {
                says.push(format!("{} {}{} a day", low(g), if by > 0 { "+" } else { "−" }, by.abs()));
            }
        }
        let (made, used) = after.flow(good);
        let net = i64::from(made) - i64::from(used) - self.sent(&[good], None);
        says.push(match net {
            ..0 => format!("{} lasts {}", low(good), how_long(after.stock().get(good), net).0),
            _ => format!("enough {}", low(good)),
        });
        let mut says = says.join(", ");
        if let Some(c) = says.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        let sent = self.sent(&Good::FOOD, None);
        warned(says, food_lasts(before, sent), food_lasts(&after, sent))
    }

    /// How much of these goods the other towns are sent every day, but for one of them.
    fn sent(&self, goods: &[Good], but: Option<usize>) -> i64 {
        let ours = self.county.routes().iter().filter(|r| r.from == self.here && Some(r.to) != but && goods.contains(&r.good) && r.going != Going::Stopped);
        ours.filter_map(|r| r.a_day).map(i64::from).sum()
    }

    fn what_comes_of_sending(&self, good: Good, to: usize, n: u32) -> (String, Tone) {
        let there = &self.county.towns[to];
        let (made, used) = there.flow(good);
        let name = &self.villages[to].name;
        let net = i64::from(made + n) - i64::from(used);
        let then = if net < 0 { format!("{name} still uses {} more than it gets", -net) } else { format!("{name} has enough") };
        let days = self.county.days(self.here, to).unwrap_or(0);
        let (made, used) = self.town().flow(good);
        let here = i64::from(made) - i64::from(used) - self.sent(&[good], Some(to)) - i64::from(n);
        let left = if here < 0 { format!(". Here it lasts {}", how_long(self.town().stock().get(good), here).0) } else { String::new() };
        let says = format!("{then}, once it gets there in {}{left}", many(days, "day", "days"));
        if !Good::FOOD.contains(&good) {
            return (says, Tone::Trade);
        }
        let then = self.sent(&Good::FOOD, None) - self.sent(&[good], None) + self.sent(&[good], Some(to)) + i64::from(n);
        warned(says, food_lasts(self.town(), self.sent(&Good::FOOD, None)), food_lasts(self.town(), then))
    }

    fn share_out(&mut self, whom: Whom, good: Good, n: u32) {
        match whom {
            Whom::Work(kind) => {
                let posts = self.more_posts(kind, good, n);
                self.order(Command::SetShare { kind, good, a_day: Some(n) });
                if let Some(c) = posts {
                    self.order(c);
                }
            }
            Whom::Town(to) => self.refusal = self.county.send_daily(self.here, to, good, n).err().map(ledger::not_routed),
        }
    }

    fn leave_to_them(&mut self, whom: Whom, good: Good) {
        match whom {
            Whom::Work(kind) => self.order(Command::SetShare { kind, good, a_day: None }),
            Whom::Town(to) => {
                let is_it = |r: &sim::town::routes::Route| (r.from, r.to, r.good) == (self.here, to, good);
                if let Some(k) = self.county.routes().iter().position(is_it) {
                    self.county.end_route(k);
                }
            }
        }
    }
}

/// How long a good lasts, but nobody counts the days of more than a year.
fn how_long(has: u32, net: i64) -> (String, Tone) {
    if net < 0 && i64::from(has) / -net > YEAR_DAYS as i64 { ("over a year".into(), Tone::Plain) } else { lasts(has, net) }
}

/// What a share would do, and a warning if it is what makes the food run out soon.
fn warned(says: String, was: Option<i64>, then: Option<i64>) -> (String, Tone) {
    match then.filter(|d| *d < LITTLE_FOOD_DAYS && was.is_none_or(|was| *d < was)) {
        Some(d) => (format!("{says}. All food would be gone in {}", many(d as u32, "day", "days")), Tone::Poor),
        None => (says, Tone::Trade),
    }
}

/// In how many days the last of all food is gone, if it is getting less, with so much of it sent away a day.
/// Fields give less in winter, so it goes by the days ahead.
fn food_lasts(t: &Town, sent: i64) -> Option<i64> {
    let has: i64 = Good::FOOD.iter().map(|g| i64::from(t.stock().get(*g))).sum();
    let net: i64 = Good::FOOD.iter().map(|g| t.flow_ahead(*g, LITTLE_FOOD_DAYS as u32)).map(|(made, used)| i64::from(made) - i64::from(used)).sum::<i64>() - sent;
    (net < 0).then(|| has / -net)
}

/// All of a day's worth, each share in its colour. What is left over is pale.
fn split_bar(ui: &mut Ui, pen: Pen, lines: &[Line], made: u32) {
    let goes: u32 = lines.iter().map(|l| l.goes).sum();
    let all = goes.max(made).max(1) as f32;
    let row = pen.bare_row(ui, 30.0);
    let rect = Rect::from_center_size(row.rect.center(), vec2(row.rect.width(), 22.0 * pen.k));
    let painter = row.ui.painter();
    painter.rect_filled(rect, 0.0, pen.p.button);
    let mut x = rect.left();
    for l in lines.iter().filter(|l| l.goes > 0) {
        let wide = rect.width() * l.goes as f32 / all;
        painter.rect_filled(Rect::from_min_size(pos2(x, rect.top()), vec2(wide, rect.height())), 0.0, l.colour);
        x += wide;
        painter.vline(x, rect.y_range(), Stroke::new(1.0, pen.p.line));
    }
    painter.rect_stroke(rect, 0.0, Stroke::new(pen.p.width, pen.p.line), egui::StrokeKind::Inside);
}

/// Two lines on yellow. As high whatever it says, so that nothing moves under the pointer.
fn strip(ui: &mut Ui, pen: Pen, says: &str, tone: Tone) {
    let row = pen.bare_row(ui, 54.0);
    let rect = row.rect.shrink2(vec2(0.0, 3.0 * pen.k));
    let ink = if tone == Tone::Plain { pen.p.note.text } else { pen.p.tone(tone) };
    let painter = row.ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, pen.p.note.fill);
    let text = painter.layout(says.into(), pen.font(Face::Text, 17.0), ink, rect.width() - 20.0 * pen.k);
    let at = pos2(rect.left() + 10.0 * pen.k, rect.center().y - text.size().y / 2.0);
    painter.galley(at, text, ink);
}

fn draw(row: &mut Row, pen: Pen, l: &Line) {
    let k = pen.k;
    let painter = row.ui.painter().clone();
    let chip = Rect::from_min_size(row.at(0.0) - vec2(0.0, 18.0 * k), vec2(8.0, 36.0) * k);
    painter.rect(chip, 0.0, l.colour, Stroke::new(1.0, pen.p.line), egui::StrokeKind::Inside);
    match l.sign {
        Sign::Shield(job) => pen.at(k * 0.85).shield(&painter, row.at(16.0) - vec2(0.0, 17.5 * k), job),
        Sign::Icon(icon) => row.icon(15.0, icon),
    }
    let top = pos2(row.at(56.0).x, row.rect.center().y - 9.0 * k);
    pen.text(&painter, top, Align2::LEFT_CENTER, &l.name, Face::Text, 18.0, pen.p.ink);
    let ink = if l.tone == Tone::Plain { pen.p.dim } else { pen.p.tone(l.tone) };
    pen.text(&painter, top + vec2(0.0, 19.0 * k), Align2::LEFT_CENTER, &l.says, Face::Italic, 15.5, ink);
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::tests::{Desk, play_busy};
    use super::*;

    fn store(p: &mut TownPlay, good: Good, n: u32) {
        for (_, v) in p.county.towns[0].village.iter_mut() {
            v.stock = v.stock.with(good, n);
        }
    }

    /// A busy town with a bakery and animals, and grain to go round.
    pub(in crate::town) fn play_baking() -> TownPlay {
        let mut p = play_busy();
        for (good, n) in [(Good::Grain, 1_500), (Good::Wood, 500), (Good::Stone, 500)] {
            store(&mut p, good, n);
        }
        // The plots are all taken.
        for (_, b) in p.county.towns[0].buildings.iter_mut() {
            b.kind = match b.kind {
                BuildingKind::HuntsmansCabin => BuildingKind::Bakery,
                BuildingKind::Orchard => BuildingKind::AnimalFarm,
                kind => kind,
            };
            b.work = b.kind.labour();
        }
        for (job, count) in [(Job::Builder, 0), (Job::Hunter, 0), (Job::TreeKeeper, 0), (Job::Baker, 1), (Job::Herder, 1)] {
            p.order(Command::SetPosts { job, count });
            assert_eq!(p.refusal, None);
        }
        assert!(p.town().workers(Job::Baker) > 0 && p.town().workers(Job::Herder) > 0);
        p
    }

    pub(in crate::town) fn drag_bakery(p: &mut TownPlay, a_day: u32) {
        p.shares.dragged = Some((Whom::Work(BuildingKind::Bakery), a_day));
    }

    const BAKERY: Whom = Whom::Work(BuildingKind::Bakery);

    #[test]
    fn a_click_lays_a_good_open_and_another_closes_it() {
        let mut p = play_baking();
        p.open_page(Page::Stores);
        let mut desk = Desk::new(1_600.0, 900.0);
        let says = |desk: &mut Desk, p: &mut TownPlay, what: &str| desk.frame(p, Vec::new()).iter().any(|t| t.0 == what);
        assert!(!says(&mut desk, &mut p, "Bakery"));
        desk.click(&mut p, "Grain", 0.0);
        assert!(["Where the grain goes", "People", "Animal farm"].iter().all(|t| says(&mut desk, &mut p, t)));
        desk.click(&mut p, "Grain", 0.0);
        assert!(!says(&mut desk, &mut p, "Where the grain goes"));
    }

    #[test]
    fn a_share_is_set_when_it_is_let_go() {
        let mut p = play_baking();
        p.open_page(Page::Stores);
        let mut desk = Desk::new(1_600.0, 900.0);
        desk.click(&mut p, "Grain", 0.0);
        (0..60).for_each(|_| _ = desk.frame(&mut p, Vec::new()));
        let all = desk.frame(&mut p, Vec::new());
        let name = all.iter().find(|t| t.0.starts_with("makes 4 meat")).expect("it eats grain").1;
        // Near the left end of its slider.
        let at = name + vec2(188.0, -8.0);
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() };
        desk.frame(&mut p, vec![egui::Event::PointerMoved(at)]);
        desk.frame(&mut p, vec![button(true)]);
        let says = desk.frame(&mut p, Vec::new());
        assert!(says.iter().any(|t| t.0.starts_with("Meat −")), "{says:?}");
        assert_eq!(p.town().share(BuildingKind::AnimalFarm, Good::Grain), None, "it is still held");
        desk.frame(&mut p, vec![button(false)]);
        desk.frame(&mut p, Vec::new());
        let set = p.town().share(BuildingKind::AnimalFarm, Good::Grain);
        assert!(set.is_some_and(|n| n < 6), "{set:?}");
    }

    #[test]
    fn a_share_that_takes_more_hands_opens_posts_for_them() {
        let mut p = play_baking();
        let before = p.town().flow(Good::Bread).0;
        p.shares.dragged = Some((BAKERY, 24));
        let (says, _) = p.what_comes_of_it(Good::Grain);
        assert!(says.contains("more post") && says.contains("bread +"), "{says}");
        assert_eq!(p.town().flow(Good::Bread).0, before, "not before it is let go");
        p.share_out(BAKERY, Good::Grain, 24);
        assert_eq!(p.town().share(BuildingKind::Bakery, Good::Grain), Some(24));
        assert!(p.town().posts(Job::Baker) > 1);
        assert!(p.town().flow(Good::Bread).0 > before);
        // They keep their posts when it is theirs again.
        p.leave_to_them(BAKERY, Good::Grain);
        assert_eq!(p.town().share(BuildingKind::Bakery, Good::Grain), None);
    }

    #[test]
    fn the_player_is_warned_before_food_runs_out() {
        let mut p = play_baking();
        for (good, n) in [(Good::Grain, 60), (Good::Meat, 0), (Good::Fruit, 0), (Good::Bread, 0)] {
            store(&mut p, good, n);
        }
        for job in [Job::Farmer, Job::Hunter, Job::TreeKeeper] {
            p.order(Command::SetPosts { job, count: 0 });
        }
        p.shares.dragged = Some((Whom::Work(BuildingKind::AnimalFarm), 30));
        let (says, tone) = p.what_comes_of_it(Good::Grain);
        assert!(tone == Tone::Poor && says.contains("All food would be gone"), "{says}");
        // The same goes for what is sent away.
        p.shares.dragged = Some((Whom::Town(1), 0));
        let (says, _) = p.what_comes_of_it(Good::Grain);
        assert!(!says.contains("gone"), "{says}");
        p.shares.dragged = Some((Whom::Town(1), 40));
        let (says, tone) = p.what_comes_of_it(Good::Grain);
        assert!(tone == Tone::Poor && says.ends_with("All food would be gone in 1 day"), "{says}");
        // Stone is not food.
        let (says, tone) = p.what_comes_of_it(Good::Stone);
        assert!(tone == Tone::Trade, "{says}");
    }

    #[test]
    fn nobody_counts_the_days_of_more_than_a_year() {
        assert_eq!(how_long(1_100, -1).0, "over a year");
        assert_eq!(how_long(1_100, -100).0, "11 days");
        assert_eq!(how_long(1_100, 1).0, "growing");
    }
}
