//! Cards as the player holds them: fanned out, one lifted to be read, and those not kept thrown
//! away. Lengths of a card are in its own units, `WIDE` by `HIGH` about its middle.

use eframe::egui::{self, Align, Color32, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, emath::Rot2, pos2, vec2};
use sim::ambition::Ambition;

use super::ambitions::{FULFILLED, UNFULFILLED, goal, name, suit_icon, suit_name, tell};
use crate::style::{Face, GILT, PALE_INK, PAPER, Pen, suit};

pub(super) const WIDE: f32 = 250.0;
const HIGH: f32 = 408.0;
/// Between the middles of two cards, and how much one is turned against the next.
const APART: f32 = 248.0;
const TURN: f32 = 0.07;
/// How far a card comes up under the pointer, and when it is kept.
const LIFT: f32 = 46.0;
const KEPT_LIFT: f32 = 26.0;
/// The size of the cards in the hand while another is held up to be read.
const SMALL: f32 = 0.55;
/// One after the other when they are dealt (s).
const DEAL_S: f32 = 0.12;
const BACK: Color32 = Color32::from_rgb(0x2b, 0x35, 0x62);

/// A card, and what is said on it.
pub(super) struct Shown<'a> {
    pub ambition: Ambition,
    /// A word or two at its foot.
    pub mark: &'a str,
    /// Kept, or fulfilled: it has a seal.
    pub on: bool,
    /// Says what might give the player away.
    pub tells: bool,
    /// It is drawn so small that it needs larger lettering.
    pub small: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    at: Pos2,
    turn: f32,
    size: f32,
    /// 1 with the face to the player, -1 with the back.
    face: f32,
}

impl Pose {
    fn towards(self, to: Self, part: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * part;
        let next = Self { at: self.at + (to.at - self.at) * part, turn: mix(self.turn, to.turn), size: mix(self.size, to.size), face: mix(self.face, to.face) };
        let near = next.at.distance(to.at) < 0.3 && (next.turn - to.turn).abs() < 0.001 && (next.size - to.size).abs() < 0.002;
        if near { to } else { next }
    }

    /// Whether the point is on the card, or `below` its foot.
    fn holds(self, point: Pos2, k: f32, below: f32) -> bool {
        let p = Rot2::from_angle(-self.turn) * (point - self.at) / (k * self.size);
        p.x.abs() <= WIDE / 2.0 && p.y >= -HIGH / 2.0 && p.y <= HIGH / 2.0 + below
    }
}

struct Held {
    ambition: Ambition,
    pose: Pose,
    /// Until it is dealt (s).
    wait: f32,
    /// Its speed once it has been thrown away.
    thrown: Option<Vec2>,
}

#[derive(Default)]
pub(super) struct Hand {
    cards: Vec<Held>,
    looked_at: Option<Ambition>,
    /// Since the hand came up (s).
    age: f32,
    last: Option<f64>,
    step: f32,
}

/// Where everything goes in a window.
pub(super) struct Plan {
    pub room: Rect,
    /// What the hand and all about it covers.
    pub all: Rect,
    /// There is only room to read one card, and the others stay small in the hand.
    pub one_at_a_time: bool,
    k: f32,
    /// Without the one that is held up to be read, if only one can be.
    fan: Vec<Pose>,
    reading: Pose,
    /// The middle and top of the title, and its width.
    title: (Pos2, f32),
    /// The middle and foot of the bar with the button, and its width.
    bar: (Pos2, f32),
    /// The top left of each hand, and whether it is a right one.
    hands: Vec<(Pos2, bool)>,
    pixel: f32,
}

impl Plan {
    pub fn new(room: Rect, pen: Pen, cards: usize) -> Self {
        let (w, h) = (room.width(), room.height());
        let n = cards as f32;
        if w >= 600.0 && h >= 500.0 {
            let k = ((w - 60.0) / 1_060.0).min((h - 20.0) / 640.0).min(pen.k.max(0.8));
            let across = ((n - 1.0) * APART + WIDE) * k;
            let whole = cards > 2;
            let middle = if whole { room.center().x } else { room.right() - across / 2.0 - 60.0 * k };
            let at = pos2(middle, room.bottom() - (90.0 + HIGH / 2.0) * k);
            let fan = fan(cards, at, APART * k, TURN, 1.0);
            let pixel = 3.5 * k;
            let foot = room.bottom() - 36.0 * pixel;
            let hands = if whole {
                let (l, r) = (fan[0].at.x - WIDE / 2.0 * k, fan[cards - 1].at.x + WIDE / 2.0 * k);
                vec![(pos2(l - 28.0 * pixel, foot), false), (pos2(r - 20.0 * pixel, foot), true)]
            } else {
                vec![(pos2(middle - 24.0 * pixel, room.bottom() - 125.0 * k), false)]
            };
            let top = if whole { room.top() + 36.0 * k } else { at.y - (HIGH / 2.0 + LIFT + 82.0) * k };
            let bar = (pos2(middle, room.bottom() - 10.0 * k), if whole { 470.0 } else { 260.0 } * k);
            let all = if whole { room } else { Rect::from_min_max(pos2(middle - across / 2.0 - 24.0 * k, top), room.max) };
            return Self { room, all, one_at_a_time: false, k, reading: fan[0], fan, title: (pos2(middle, top), if whole { 700.0 } else { 330.0 } * k), bar, hands, pixel };
        }
        let tall = h > w;
        let k = if tall { ((h - 270.0) / HIGH).min((w - 90.0) / WIDE) } else { (h - 24.0) / HIGH }.clamp(0.5, 1.1);
        let wide = WIDE * SMALL * k;
        // A window that is wide and low has the card that is read beside the hand.
        let side = if tall { room.left() } else { room.left() + 30.0 + WIDE * k };
        let middle = (side + room.right()) / 2.0;
        let breadth = room.right() - side;
        let apart = ((breadth - 40.0 - wide) / (n - 2.0).max(1.0)).min(wide * 0.8);
        let fan = fan(cards - 1, pos2(middle, room.bottom() - 105.0), apart, TURN * 1.2, SMALL);
        let read = if tall {
            let (from, to) = (room.top() + 96.0, room.bottom() - 165.0);
            pos2(middle, ((from + to) / 2.0).max(from + HIGH * k / 2.0))
        } else {
            pos2(room.left() + 14.0 + WIDE * k / 2.0, room.center().y)
        };
        let reading = Pose { at: read, turn: 0.0, size: 1.0, face: 1.0 };
        let pixel = 2.6;
        let hands = vec![(pos2(middle - 24.0 * pixel, room.bottom() - 58.0 - 32.0 * pixel), false)];
        let title = (pos2(middle, room.top() + 8.0), breadth - 16.0);
        let bar = (pos2(middle, room.bottom() - 6.0), breadth - 16.0);
        Self { room, all: room, one_at_a_time: true, k, fan, reading, title, bar, hands, pixel }
    }

    /// Where the card `n` belongs in the hand while `read` is held up.
    fn place(&self, n: usize, read: Option<usize>) -> Pose {
        match read.filter(|_| self.one_at_a_time) {
            Some(read) if n == read => self.reading,
            Some(read) if n > read => self.fan[n - 1],
            _ => self.fan[n],
        }
    }

    pub fn plate(&self, ui: &Ui, pen: Pen, title: &str, words: &str) {
        let p = pen.p;
        let (at, wide) = self.title;
        let k = if self.one_at_a_time { 0.85 } else { self.k };
        let pen = pen.at(k);
        let lay = |text: &str, face, size, colour| centred(ui.painter(), text, pen.font(face, size), colour, wide - 24.0 * k);
        let texts = [lay(title, Face::Caps, 34.0, p.ink), lay(words, Face::Text, 19.0, p.ink)];
        let high = texts.iter().map(|t| t.size().y).sum::<f32>() + 18.0 * k;
        let rect = Rect::from_min_size(at - vec2(wide / 2.0, 0.0), vec2(wide, high));
        ui.painter().rect(rect, 0.0, p.page, Stroke::new(p.width, p.line), egui::StrokeKind::Inside);
        let mut y = at.y + 8.0 * k;
        for text in texts {
            let high = text.size().y;
            ui.painter().galley(pos2(at.x, y), text, p.ink);
            y += high;
        }
    }

    /// A button in the corner of the plate, to choose later.
    pub fn close(&self, ui: &mut Ui, pen: Pen) -> bool {
        let (at, wide) = self.title;
        let k = if self.one_at_a_time { 0.85 } else { self.k };
        let corner = Rect::from_min_size(at + vec2(wide / 2.0 - 42.0 * k, 8.0 * k), Vec2::splat(34.0 * k));
        ui.put(corner, egui::Button::new(pen.at(k).rich("×", Face::Bold, 20.0))).on_hover_text("Choose later (Esc)").clicked()
    }

    pub fn bar(&self, ui: &mut Ui, pen: Pen, inside: impl FnOnce(&mut Ui, Pen)) {
        let (at, wide) = self.bar;
        let pen = pen.at(if self.one_at_a_time { (wide / 400.0).clamp(0.85, 1.0) } else { self.k });
        let rect = Rect::from_min_max(at - vec2(wide / 2.0, 52.0 * pen.k), at + vec2(wide / 2.0, 0.0));
        ui.painter().rect(rect, 0.0, pen.p.page, Stroke::new(pen.p.width, pen.p.line), egui::StrokeKind::Inside);
        let space = vec2(0.0, 3.0 * pen.k);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(space)), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            inside(ui, pen);
        });
    }

    fn draw_hands(&self, painter: &Painter, pen: Pen, age: f32) {
        let up = 1.0 - (1.0 - (age / 0.35).min(1.0)).powi(3);
        let size = vec2(48.0, 36.0) * self.pixel;
        for (at, right) in &self.hands {
            let at = *at + vec2(0.0, (1.0 - up) * (self.room.bottom() - at.y));
            let r = Rect::from_min_size(at, size);
            // The arm goes on as far as the window does.
            let (from, to) = if *right { (10.0, 43.0) } else { (5.0, 38.0) };
            let arm = Rect::from_min_max(pos2(at.x + from * self.pixel, r.bottom() - 1.0), pos2(at.x + to * self.pixel, painter.clip_rect().bottom().max(r.bottom())));
            painter.rect_filled(arm, 0.0, Color32::from_rgb(0x24, 0x64, 0xa4));
            let [a, b, c, d] = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
            pen.picture_on(painter, if *right { [b, a, d, c] } else { [a, b, c, d] }, None);
        }
    }
}

fn fan(cards: usize, middle: Pos2, apart: f32, turn: f32, size: f32) -> Vec<Pose> {
    let round = apart / turn;
    let place = |n: usize| {
        let turn = (n as f32 - (cards as f32 - 1.0) / 2.0) * turn;
        Pose { at: middle + vec2(turn.sin(), 1.0 - turn.cos()) * round, turn, size, face: 1.0 }
    };
    (0..cards).map(place).collect()
}

impl Hand {
    pub fn tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        // A long frame does not swallow the deal.
        self.step = self.last.map_or(0.0, |last| (now - last).clamp(0.0, 0.05) as f32);
        self.last = Some(now);
        self.age += self.step;
    }

    pub fn lower(&mut self) {
        self.cards.retain(|c| c.thrown.is_some());
        self.looked_at = None;
    }

    pub fn look_at(&mut self, a: Option<Ambition>) {
        self.looked_at = a;
    }

    pub fn throw_all_but(&mut self, kept: &[Ambition], room: Rect) {
        let mut left = true;
        for c in self.cards.iter_mut().filter(|c| !kept.contains(&c.ambition)) {
            let out = room.width().clamp(500.0, 1_400.0) * if left { -0.6 } else { 0.6 };
            c.thrown = Some(vec2(out, -1.45 * room.height()));
            left = false;
        }
        self.looked_at = None;
    }

    /// The cards that have been thrown away, on their way out of the window.
    pub fn fly(&mut self, ctx: &egui::Context, pen: Pen) {
        let room = ctx.content_rect();
        let step = self.step;
        let k = Plan::new(room, pen, 4).k;
        for c in &mut self.cards {
            let Some(speed) = &mut c.thrown else { continue };
            c.pose.at += *speed * step;
            speed.y += 3.4 * room.height() * step;
            c.pose.turn += speed.x.signum() * 7.0 * step;
            c.pose.face = (c.pose.face - 5.0 * step).max(-1.0);
            c.pose.size *= 1.0 - 0.35 * step;
        }
        self.cards.retain(|c| c.thrown.is_none() || c.pose.at.y < room.bottom() + HIGH * k);
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("thrown away")));
        for c in self.cards.iter().filter(|c| c.thrown.is_some()) {
            let shown = Shown { ambition: c.ambition, mark: "", on: false, tells: false, small: false };
            draw(&painter, pen.at(k), &shown, c.pose);
            ctx.request_repaint();
        }
    }

    /// Says which card was picked with a click. Where one is read at a time, the first click on
    /// another only holds that one up.
    pub fn show(&mut self, ui: &Ui, pen: Pen, plan: &Plan, faces: &[Shown]) -> Option<Ambition> {
        let k = plan.k;
        let pen = pen.at(k);
        if self.cards.iter().all(|c| c.thrown.is_some()) {
            self.age = 0.0;
        }
        for (n, f) in faces.iter().enumerate() {
            if !self.cards.iter().any(|c| c.ambition == f.ambition) {
                let to = plan.place(n, Some(0));
                let pose = Pose { at: pos2(to.at.x, plan.room.bottom() + HIGH * k), turn: to.turn * 3.0, ..to };
                self.cards.push(Held { ambition: f.ambition, pose, wait: 0.15 + n as f32 * DEAL_S, thrown: None });
            }
        }

        let response = ui.interact(plan.all, ui.scope_id().with("hand"), Sense::click());
        let point = response.interact_pointer_pos().or(response.hover_pos());
        let mut clicked = None;
        if plan.one_at_a_time {
            let read = self.looked_at.filter(|a| faces.iter().any(|f| f.ambition == *a)).unwrap_or(faces[0].ambition);
            self.looked_at = Some(read);
            if let (true, Some(point)) = (response.clicked(), point) {
                if plan.reading.holds(point, k, 0.0) {
                    clicked = Some(read);
                } else {
                    let at = faces.iter().position(|f| f.ambition == read);
                    let on = |n: &usize| plan.place(*n, at).holds(point, k, 0.0);
                    self.looked_at = (0..faces.len()).rev().find(on).map(|n| faces[n].ambition).or(self.looked_at);
                }
            }
        } else {
            let on = |n: usize| {
                let mut up = plan.fan[n];
                up.at.y -= LIFT * k;
                point.is_some_and(|p| plan.fan[n].holds(p, k, 0.0) || self.looked_at == Some(faces[n].ambition) && Pose { turn: 0.0, ..up }.holds(p, k, LIFT))
            };
            // The one that is up stays up as long as it can.
            let same = (0..faces.len()).find(|n| self.looked_at == Some(faces[*n].ambition) && on(*n));
            self.looked_at = same.or_else(|| (0..faces.len()).rev().find(|n| on(*n))).map(|n| faces[n].ambition);
            clicked = self.looked_at.filter(|_| response.clicked());
        }
        if self.looked_at.is_some() && response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let read = faces.iter().position(|f| self.looked_at == Some(f.ambition));
        let part = 1.0 - (-11.0 * self.step).exp();
        for (n, f) in faces.iter().enumerate() {
            let Some(c) = self.cards.iter_mut().find(|c| c.ambition == f.ambition && c.thrown.is_none()) else { continue };
            let mut to = plan.place(n, read);
            match (self.looked_at == Some(f.ambition), plan.one_at_a_time) {
                (true, true) => {}
                (true, false) => to = Pose { at: to.at - vec2(0.0, LIFT * k), turn: 0.0, ..to },
                _ if f.on => to.at -= Rot2::from_angle(to.turn) * vec2(0.0, KEPT_LIFT * k),
                _ => {}
            }
            c.wait -= self.step;
            if c.wait <= 0.0 {
                c.pose = c.pose.towards(to, part);
            }
            if c.pose != to {
                ui.ctx().request_repaint();
            }
        }

        let painter = ui.painter().with_clip_rect(ui.ctx().viewport_rect());
        let card = |f: &Shown| {
            let Some(c) = self.cards.iter().find(|c| c.ambition == f.ambition) else { return };
            // Those that are small in the hand cannot be picked there.
            let mark = if plan.one_at_a_time && self.looked_at != Some(f.ambition) { "" } else { f.mark };
            draw(&painter, pen, &Shown { mark, ..*f }, c.pose);
        };
        let up = |f: &&Shown| self.looked_at == Some(f.ambition);
        faces.iter().filter(|f| !up(f)).for_each(card);
        if plan.one_at_a_time {
            plan.draw_hands(&painter, pen, self.age);
        }
        faces.iter().filter(up).for_each(card);
        if !plan.one_at_a_time {
            plan.draw_hands(&painter, pen, self.age);
        }
        clicked
    }
}

/// How large a card is.
pub(super) fn upright(size: f32, k: f32) -> Vec2 {
    vec2(WIDE, HIGH) * size * k
}

/// A card that lies straight, its middle `at`.
pub(super) fn draw_card(painter: &Painter, pen: Pen, f: &Shown, at: Pos2, size: f32) {
    draw(painter, pen, f, Pose { at, turn: 0.0, size, face: 1.0 });
}

fn centred(painter: &Painter, text: &str, font: egui::FontId, colour: Color32, wide: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.into(), font, colour, wide);
    job.halign = Align::Center;
    painter.layout_job(job)
}

/// The lines of a card with their tops, and where they end.
fn lines(painter: &Painter, pen: Pen, f: &Shown) -> (Vec<(f32, std::sync::Arc<egui::Galley>)>, f32) {
    let mut all = vec![(name(f.ambition).to_string(), Face::Title, if f.small { 29.0 } else { 25.0 }, PAPER.text)];
    all.push((goal(f.ambition), Face::Text, if f.small { 19.0 } else { 17.0 }, PAPER.text));
    if f.tells && f.mark.is_empty() {
        all.push((format!("What gives you away: {}", tell(f.ambition)), Face::Italic, 14.0, suit(f.ambition.suit()).fill));
    }
    if let Some(what) = f.ambition.waits_for().filter(|_| !f.small && f.mark != FULFILLED) {
        all.push((format!("Not in the game yet: it needs {what}."), Face::Italic, 14.0, PALE_INK));
    }
    let mut y = 8.0;
    let mut out = Vec::new();
    for (text, face, size, colour) in all {
        let galley = centred(painter, &text, pen.font(face, size), colour, (WIDE - 36.0) * pen.k);
        let high = galley.size().y / pen.k;
        out.push((y, galley));
        y += high + 2.0;
    }
    (out, y - 2.0)
}

fn draw(painter: &Painter, pen: Pen, f: &Shown, pose: Pose) {
    let s = pen.k * pose.size;
    let turn = Rot2::from_angle(pose.turn);
    let on = |x: f32, y: f32| pose.at + turn * vec2(x * pose.face.abs().max(0.03), y) * s;
    // A rectangle with round corners about `x`, `y`.
    let round = |x: f32, y: f32, w: f32, h: f32, r: f32| -> Vec<Pos2> {
        let corners = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
        let corner = |(n, (a, b)): (usize, (f32, f32))| {
            (0..=5).map(move |i| {
                let v = Vec2::angled((n as f32 + i as f32 / 5.0) * std::f32::consts::FRAC_PI_2) * r;
                (x + a * (w / 2.0 - r) + v.x, y + b * (h / 2.0 - r) + v.y)
            })
        };
        corners.into_iter().enumerate().flat_map(corner).map(|(x, y)| on(x, y)).collect()
    };
    let square = |x: f32, y: f32, w: f32, h: f32| [on(x - w / 2.0, y - h / 2.0), on(x + w / 2.0, y - h / 2.0), on(x + w / 2.0, y + h / 2.0), on(x - w / 2.0, y + h / 2.0)];
    let whole = round(0.0, 0.0, WIDE, HIGH, 15.0);
    let shadow = whole.iter().map(|p| *p + vec2(2.0, 7.0) * s).collect();
    painter.add(Shape::convex_polygon(shadow, Color32::from_black_alpha(75), Stroke::NONE));
    let cloth = suit(f.ambition.suit());
    if pose.face <= 0.0 {
        painter.add(Shape::convex_polygon(whole, BACK, Stroke::new(1.5 * s, PAPER.text)));
        painter.add(Shape::closed_line(round(0.0, 0.0, WIDE - 22.0, HIGH - 22.0, 9.0), Stroke::new(3.0 * s, GILT.fill)));
        for r in [92.0, 62.0, 30.0] {
            let points = [on(0.0, -r * 1.5), on(r, 0.0), on(0.0, r * 1.5), on(-r, 0.0)];
            painter.add(Shape::closed_line(points.to_vec(), Stroke::new(3.0 * s, GILT.fill)));
        }
        return;
    }
    let edge = if f.on { Stroke::new(5.0 * s, GILT.fill) } else { Stroke::new(1.5 * s, PAPER.text) };
    painter.add(Shape::convex_polygon(whole, PAPER.fill, edge));
    painter.add(Shape::closed_line(round(0.0, 0.0, WIDE - 16.0, HIGH - 16.0, 9.0), Stroke::new(2.0 * s, cloth.fill)));
    for x in [-98.0, 98.0] {
        pen.icon_on(painter, square(x, -176.0, 28.0, 28.0), suit_icon(f.ambition.suit()));
    }
    painter.add(Shape::convex_polygon(square(0.0, -78.0, 208.0, 157.0).to_vec(), PAPER.text, Stroke::NONE));
    pen.picture_on(painter, square(0.0, -78.0, 204.0, 153.0), Some(f.ambition));

    let seen = ((pose.face - 0.5) * 2.0).clamp(0.0, 1.0);
    let write = |x: f32, y: f32, galley: std::sync::Arc<egui::Galley>| {
        let mut text = egui::epaint::TextShape::new(Pos2::ZERO, galley, PAPER.text).with_opacity_factor(seen);
        if pose.size != 1.0 {
            text.transform(egui::emath::TSTransform::from_scaling(pose.size));
        }
        text.pos = on(x, y);
        painter.add(text.with_angle(pose.turn));
    };
    let one = |text: &str, face, size, colour| centred(painter, text, pen.font(face, size), colour, f32::INFINITY);
    if seen > 0.0 {
        let head = one(suit_name(f.ambition.suit()), Face::Caps, 22.0, cloth.fill);
        write(0.0, -176.0 - head.size().y / pen.k / 2.0, head);
        for (y, galley) in lines(painter, pen, f).0 {
            write(0.0, y, galley);
        }
        if !f.mark.is_empty() {
            let chip = if f.on { GILT } else if f.mark == UNFULFILLED { PAPER } else { cloth };
            let mark = one(f.mark, Face::Bold, 17.0, chip.text);
            painter.add(Shape::convex_polygon(round(0.0, FOOT + 15.0, mark.size().x / pen.k + 34.0, 30.0, 14.0), chip.fill, Stroke::new(1.5 * s, PAPER.text)));
            write(0.0, FOOT + 15.0 - mark.size().y / pen.k / 2.0, mark);
        }
    }
    if f.on {
        pen.at(s * 0.8).seal(painter, on(-82.0, -24.0), suit_icon(f.ambition.suit()));
    }
}

/// The top of the mark at the foot of a card.
const FOOT: f32 = HIGH / 2.0 - 46.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{Look, Style};

    #[test]
    fn what_is_on_a_card_fits_it() {
        let ctx = egui::Context::default();
        let look = Look::default();
        let style = Style::new(&ctx, look);
        for k in [0.8, 1.0, 1.1] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                for ambition in Ambition::ALL {
                    for (mark, tells, small) in [("Keep this", false, false), ("", true, false), ("Not fulfilled", false, true)] {
                        let f = Shown { ambition, mark, on: false, tells, small };
                        let end = lines(ui.painter(), style.pen(k), &f).1;
                        let room = if mark.is_empty() { HIGH / 2.0 - 11.0 } else { FOOT };
                        assert!(end <= room, "{ambition:?} {mark:?} at {k}: {end} of {room}");
                    }
                }
            });
            out.textures_delta.clear();
        }
    }

    #[test]
    fn those_not_kept_leave_the_window() {
        for size in [vec2(1_600.0, 900.0), vec2(390.0, 844.0), vec2(844.0, 390.0)] {
            let (ctx, look) = (egui::Context::default(), Look::default());
            let style = Style::new(&ctx, look);
            let pen = style.pen(1.0);
            let room = Rect::from_min_size(Pos2::ZERO, size);
            let mut hand = Hand::default();
            let frames = |hand: &mut Hand, cards: &[Ambition]| {
                for _ in 0..120 {
                    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(room), ..Default::default() }, |ui| {
                        hand.tick(ui.ctx());
                        hand.fly(ui.ctx(), pen);
                        let faces: Vec<Shown> = cards.iter().map(|a| Shown { ambition: *a, mark: "", on: false, tells: false, small: false }).collect();
                        hand.show(ui, pen, &Plan::new(room, pen, cards.len()), &faces);
                    });
                    out.textures_delta.clear();
                }
            };
            let dealt = &Ambition::ALL[..4];
            frames(&mut hand, dealt);
            assert!(hand.cards.iter().all(|c| room.contains(c.pose.at)), "{size}");
            let kept = [dealt[0], dealt[2]];
            hand.throw_all_but(&kept, room);
            assert_eq!(hand.cards.iter().filter(|c| c.thrown.is_some()).count(), 2);
            frames(&mut hand, &kept);
            assert!(hand.cards.iter().map(|c| c.ambition).eq(kept), "{size}");
        }
    }
}
