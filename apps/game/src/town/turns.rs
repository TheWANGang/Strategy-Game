//! Play by turns, for those who choose it under Settings; else days go by in real time
//! (`watch.rs`). The world stands still until the player starts the turn; its days then go by at
//! the speed they choose, while they go on giving orders, until they end it or the days are over.
//! Then there is a report, and the next one. Every number of the pace is at the top of this file.

use eframe::egui::{self, Align2, Button, Context, Painter, Rect, ScrollArea, Stroke, Ui, vec2};
use sim::town::NEWCOMER_EVERY;
use sim::town::hall::Duty;
use sim::town::season::Season;

use super::desk::{capital, is_phone, under_clock};
use super::ledger::{Note, card, heading, in_a_row, many, need_icon};
use super::shared::Wish;
use super::*;
use crate::style::Icon;

/// How long a game takes: the more days in a turn, the fewer turns.
pub struct Speed {
    pub name: &'static str,
    /// Turns end on multiples of this, so it should divide a year or be some years.
    pub days: u64,
}

pub const GAME_SPEEDS: [Speed; 5] = [
    Speed { name: "Marathon", days: 4 },
    Speed { name: "Epic", days: SEASON_DAYS / 2 },
    Speed { name: "Standard", days: SEASON_DAYS },
    Speed { name: "Quick", days: 2 * SEASON_DAYS },
    Speed { name: "Fastest", days: 4 * SEASON_DAYS },
];
/// How fast the days of a turn can go by, and how much faster people on screen go at each.
pub const TURN_SPEEDS: [f32; 4] = [1.0, 2.0, 3.0, 5.0];
pub const TURN_PACES: [f32; 4] = [1.0, 1.5, 2.0, 3.0];
/// Days a second for what is left of a turn that the player has ended.
pub const RUSHES: f32 = 12.0;
/// No more of what happened, and of what needs the player, than this is in the report.
const MOST_TOLD: usize = 7;
const MOST_NEEDS: usize = 6;

const WIDE: f32 = 400.0;

/// How time passes, as chosen under Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tempo {
    /// Days go by on their own.
    #[default]
    RealTime,
    /// By turns, at one of `GAME_SPEEDS`.
    Turns(usize),
}


impl Tempo {
    /// What a game by turns is like as a rule.
    #[cfg(test)]
    pub const STANDARD: Self = Self::Turns(2);

    pub fn all() -> impl Iterator<Item = Self> {
        std::iter::once(Self::RealTime).chain((0..GAME_SPEEDS.len()).map(Self::Turns))
    }

    pub(super) fn speed(self) -> Option<&'static Speed> {
        match self {
            Self::Turns(n) => GAME_SPEEDS.get(n),
            Self::RealTime => None,
        }
    }

    /// A word for it, by which it is also kept from one visit to the next.
    pub fn name(self) -> &'static str {
        self.speed().map_or("Real time", |s| s.name)
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::all().find(|t| t.name() == name)
    }

    pub fn says(self) -> String {
        self.speed().map_or_else(|| self.name().into(), |s| format!("By turns, {} days each", s.days))
    }
}

#[derive(Default)]
pub(super) struct Turns {
    pub(super) tempo: Tempo,
    /// The turn that is under way. Without one the player is planning the next.
    pub(super) playing: Option<Playing>,
    /// How many have ended.
    pub(super) ended: u32,
    report: Option<Report>,
    /// The report is on the screen.
    pub(super) open: bool,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Playing {
    from: u64,
    to: u64,
    /// How things stood when it began.
    was: Standing,
    /// The player has ended it: what is left goes by in a moment.
    ended: bool,
}

/// The player's towns and treasury at one time.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Standing {
    /// By number: how many live there, and how happy they are in percent.
    towns: Vec<(usize, u32, u16)>,
    treasury: u32,
}

/// What a report is on.
pub(super) enum Kind {
    /// By its number.
    Turn(u32),
    Season,
    /// The player was away. What the world waited for them with, if it did.
    Away(Option<String>),
}

struct Report {
    kind: Kind,
    from: u64,
    to: u64,
    was: Standing,
    is: Standing,
    /// What the player should see to, and in which town.
    needs: Vec<(usize, Note)>,
}

/// Which days a turn had, as one would say it.
pub(super) fn span(from: u64, to: u64) -> String {
    let ((year, first, day), (last_year, last, last_day)) = (season(from), season(to - 1));
    let name = |s: usize| SEASONS[s][1].split(' ').next_back().unwrap_or_default();
    let year = year + 1;
    if day != 0 || last_day + 1 != SEASON_DAYS {
        return if first == last { format!("{} {} to {}, year {year}", capital(name(first)), day + 1, last_day + 1) } else { format!("{} {} to {} {}, year {year}", capital(name(first)), day + 1, name(last), last_day + 1) };
    }
    match () {
        () if year != last_year + 1 => format!("Years {year} to {}", last_year + 1),
        () if first == last => format!("{}, year {year}", capital(name(first))),
        () if first == 0 && last + 1 == SEASONS.len() => format!("Year {year}"),
        () => format!("{} to {}, year {year}", capital(name(first)), name(last)),
    }
}

impl TownPlay {
    pub(super) fn set_tempo(&mut self, tempo: Tempo) {
        if self.is_guest() {
            return self.wish(Wish::Tempo(tempo.name().into()));
        }
        _ = self.bid(Order::SetTurnDays(tempo.speed().map_or(SEASON_DAYS, |s| s.days) as u32));
        if tempo == self.turns.tempo {
            return;
        }
        self.end_playing();
        self.turns.tempo = tempo;
        (self.paused, self.speed) = (true, 0);
    }

    pub(super) fn is_by_turns(&self) -> bool {
        self.turns.tempo != Tempo::RealTime
    }

    /// The speeds there are to choose from.
    pub(super) fn speeds(&self) -> &'static [f32] {
        if self.is_by_turns() { &TURN_SPEEDS } else { &SPEEDS }
    }

    /// Whether days go by at the speed chosen.
    pub(super) fn is_running(&self) -> bool {
        !self.paused && (!self.is_by_turns() || self.turns.playing.is_some())
    }

    /// How many days pass in a second now, and how much faster than usual people go.
    pub(super) fn passing(&self) -> Option<(f32, f32)> {
        if self.turns.playing.as_ref().is_some_and(|t| t.ended) {
            return Some((RUSHES, TURN_PACES[TURN_PACES.len() - 1]));
        }
        let paces: &[f32] = if self.is_by_turns() { &TURN_PACES } else { &PACES };
        self.is_running().then(|| (self.speeds()[self.speed] / if self.is_by_turns() { DAY_S } else { REAL_DAY_S }, paces[self.speed]))
    }

    /// Pauses, or goes on. Before a turn it starts it.
    pub(super) fn pause_or_go_on(&mut self) {
        if self.is_running() && self.is_guest() {
            self.wish(Wish::Pause);
        } else if self.is_running() {
            self.paused = true;
        } else {
            self.go_on(self.speed);
        }
    }

    /// Lets the days go by at one of the `speeds`.
    pub(super) fn go_on(&mut self, speed: usize) {
        if self.is_guest() {
            return self.wish(Wish::GoOn { speed });
        }
        (self.speed, self.paused) = (speed, false);
        self.start_turn();
    }

    /// The one button of a turn: starts the next, or ends the one under way.
    pub(super) fn next(&mut self) {
        if self.is_guest() {
            self.turns.open = false;
            return self.wish(Wish::Next);
        }
        match &mut self.turns.playing {
            Some(turn) => turn.ended = true,
            None => self.go_on(self.speed),
        }
    }

    fn start_turn(&mut self) {
        let Some(speed) = self.turns.tempo.speed().filter(|_| self.turns.playing.is_none()) else { return };
        self.turns.open = false;
        let from = self.today();
        let was = self.standing();
        // One begun out of step, after a change of speed, is a short one.
        let to = (from / speed.days + 1) * speed.days;
        self.turns.playing = Some(Playing { from, to, was, ended: false });
    }

    /// In the evening of each day. True if that was the last of the turn, or of the game.
    pub(super) fn turn_is_over(&mut self) -> bool {
        let over = self.turns.playing.as_ref().is_some_and(|t| self.today() >= t.to) || self.ambitions_wait();
        if over {
            self.end_playing();
        }
        over && self.is_by_turns()
    }

    fn end_playing(&mut self) {
        let Some(turn) = self.turns.playing.take() else { return };
        self.owed = 0.0;
        // Its card would lie over the report.
        self.put_tool_away();
        let to = self.today();
        if to == turn.from {
            return;
        }
        self.turns.ended += 1;
        self.report(Kind::Turn(self.turns.ended), turn.from, turn.was);
        self.turns.open = true;
        // On a phone the ledger would lie over the report.
        self.open = false;
    }

    /// Draws up a report on the days since `from`, when things stood as they `was`.
    pub(super) fn report(&mut self, kind: Kind, from: u64, was: Standing) {
        let needs = self.needs();
        self.turns.report = Some(Report { kind, from, to: self.today(), was, is: self.standing(), needs });
    }

    pub(super) fn standing(&self) -> Standing {
        let of = |k: usize| (k, self.county.towns[k].population(), self.county.towns[k].happiness().get() / 10);
        Standing { towns: self.our_numbers().into_iter().map(of).collect(), treasury: self.ours().next().map_or(0, Town::treasury) }
    }

    /// All that is amiss or idle in the player's towns, the worst first.
    pub(super) fn needs(&mut self) -> Vec<(usize, Note)> {
        let (here, all) = (self.here, std::mem::take(&mut self.all));
        let mut out: Vec<(usize, Note)> = Vec::new();
        for k in self.our_numbers() {
            self.here = k;
            // The treasury is one for all towns.
            let known = |n: &Note, out: &[(usize, Note)]| n.icon == Icon::Coin && out.iter().any(|(_, o)| o.text == n.text);
            for note in self.notes() {
                if !known(&note, &out) {
                    out.push((k, note));
                }
            }
            out.extend(self.idle_hands().into_iter().map(|n| (k, n)));
        }
        (self.here, self.all) = (here, all);
        out.extend(self.would_return().into_iter().filter_map(|k| Some((k, self.loyalty_note(k, false)?))));
        out.extend(self.council_notes());
        out.extend(self.refugee_notes());
        out.extend(self.region_notes());
        out.extend(self.works_notes());
        out.sort_by_key(|(_, n)| match n.tone {
            Tone::Poor => 0,
            Tone::Good => 1,
            _ => 2,
        });
        out
    }

    /// What the town turned to could do and does not, on the pages that nobody looks after.
    fn idle_hands(&self) -> Vec<Note> {
        let t = self.town();
        let kept = |duty| t.hall().is_some_and(|h| h.keeper().is_some() && h.keeps(duty));
        let mut out = Vec::new();
        let mut note = |icon, text: String, hint: &str| out.push(Note { tone: Tone::Good, icon, text, hint: hint.into() });
        if t.population() == 0 {
            return out;
        }
        if !kept(Duty::Building) {
            if t.workers(Job::Builder) > 0 && !t.buildings.iter().any(|(_, b)| t.is_going_up(b)) {
                note(Icon::Hammer, "The builders have nothing to build".into(), "Choose a building, and set it on a plot");
            }
            let more = t.buildings.iter().any(|(_, b)| b.kind == BuildingKind::House && t.is_going_up(b));
            if t.beds() <= t.population() && !more {
                note(Icon::Shelter, "Every bed is taken, so nobody can move in".into(), "Houses have beds for more people");
            }
            let wants = |n: &Need| !n.is_basic() && t.groups.iter().any(|(_, g)| g.asks(*n)) && t.need(*n) < Permille::new(500);
            let wants: Vec<Need> = Need::ALL.into_iter().filter(wants).collect();
            if let (Some(want), Some(every), true) = (wants.first(), t.newcomer_every(), t.beds() > t.population())
                && Mood::at(t.happiness()) < Mood::Content
            {
                let names: Vec<String> = wants.iter().map(|n| need_name(*n).to_lowercase()).collect();
                let sooner = NEWCOMER_EVERY[1].1;
                let hint = format!("Somebody comes every {every} days. See to any one of these and it is every {sooner}");
                note(need_icon(*want), format!("Few move in, as people here miss {}", in_a_row(&names)), &hint);
            }
        }
        if t.idle() > 0 && !kept(Duty::Work) {
            let text = format!("{} without work", many(t.idle(), "person is", "people are"));
            note(Icon::Tools, text, "Pay for more people to do a job, or let them gather their own food and wood");
        }
        out
    }

    /// What happened from one day to another, each thing once and how often, the worst first.
    fn told_between(&self, from: u64, to: u64) -> Vec<(String, Tone)> {
        let mut all: Vec<(&Told, u32)> = Vec::new();
        // What keepers and merchants do from day to day is in the chronicle.
        let told = |l: &&Told| l.day > from && l.day <= to && (l.tone != Tone::Trade || l.village.is_none());
        for l in self.log.iter().filter(told) {
            match all.iter_mut().find(|(o, _)| o.text == l.text) {
                Some((_, n)) => *n += 1,
                None => all.push((l, 1)),
            }
        }
        all.sort_by_key(|(l, _)| l.tone != Tone::Poor);
        let says = |(l, n): (&Told, u32)| (if n > 1 { format!("{} (×{n})", l.text) } else { l.text.clone() }, l.tone);
        all.into_iter().map(says).collect()
    }

    /// What the clock says when pointed at.
    pub(super) fn day_hint(&self) -> String {
        let day = format!("Day {}. A season has {SEASON_DAYS} days", self.today() + 1);
        let again = if self.turns.report.is_some() { "\nClick for the last report" } else { "" };
        let now = seasons::says(Season::of(self.today()));
        match self.turns.tempo.speed() {
            Some(s) => format!("Turn {}, of {} days. {day}\n{now}{again}", self.turns.ended + 1, s.days),
            None => format!("{day}, and a day {REAL_DAY_S:.0} seconds at 1×\n{now}{again}"),
        }
    }

    /// The report was asked for, or has been seen.
    pub(super) fn turn_report(&mut self) {
        self.turns.open = !self.turns.open && self.turns.report.is_some();
        self.settings &= !self.turns.open;
        self.letter_read();
    }

    pub(super) fn shows_report(&self) -> bool {
        self.turns.open && self.turns.report.is_some() && !self.settings && !self.cards_wait()
    }

    /// Starts and ends turns, always in the same place, and shows how far this one has come.
    pub(super) fn turn_button(&mut self, ui: &mut Ui, pen: Pen, at: Rect) {
        let p = pen.p;
        let (text, hint) = match &self.turns.playing {
            None => ("Next turn", "Start the next turn (Enter)"),
            Some(_) => ("End turn", "What is left of the turn goes by in a moment (Enter)"),
        };
        let response = ui.interact(at, ui.scope_id().with("turn"), egui::Sense::click()).on_hover_text(hint);
        let painter: &Painter = ui.painter();
        let cloth = if self.turns.playing.is_some() { p.note } else { p.chosen };
        painter.rect_filled(at, 0.0, cloth.fill);
        if let Some(turn) = &self.turns.playing {
            let days = (self.today() - turn.from) as f32 + self.owed.clamp(0.0, 1.0);
            let share = (days / (turn.to - turn.from) as f32).min(1.0);
            let high = 5.0 * pen.k;
            painter.rect_filled(Rect::from_min_size(at.left_bottom() - vec2(0.0, high), vec2(at.width() * share, high)), 0.0, p.tone(Tone::Good));
        }
        let edge = if response.hovered() { (2.0 * pen.pixel(), cloth.text) } else { (pen.pixel(), p.button_edge) };
        painter.rect_stroke(at, 0.0, Stroke::new(edge.0, edge.1), egui::StrokeKind::Inside);
        pen.text(painter, at.center(), Align2::CENTER_CENTER, text, Face::Bold, 18.0, cloth.text);
        if response.clicked() {
            self.next();
        }
    }

    /// What the last turn changed, and what needs the player now.
    pub(super) fn report_card(&mut self, ctx: &Context, pen: Pen) {
        if !self.shows_report() {
            return;
        }
        let (by_turns, running) = (self.is_by_turns(), self.is_running());
        let Some(r) = &self.turns.report else { return };
        let p = pen.p;
        let phone = is_phone(ctx);
        if phone && self.open {
            return;
        }
        let room = ctx.content_rect().size() / pen.k;
        let (corner, gap, wide) = if phone { (Align2::LEFT_TOP, vec2(26.0, 136.0), WIDE.min(room.x - 52.0)) } else { (Align2::RIGHT_TOP, vec2(-16.0, under_clock(ctx, pen.k)), WIDE) };
        // On a computer the map is below.
        let most = (room.y - gap.y - if phone { 190.0 } else { 360.0 }).max(120.0) * pen.k;
        let several = r.is.towns.len() > 1;
        let told = self.told_between(r.from, r.to);
        let (mut go, mut close, mut next) = (None, false, false);
        let row = |ui: &mut Ui, icon: Icon, name: &str, now: String, by: i64, change: String| {
            let mut row = pen.row(ui, 36.0);
            let end = row.width();
            row.icon(0.0, icon);
            row.left(41.0, name, Face::Text, 18.0, p.ink);
            row.right(end - 76.0, now, Face::Bold, 18.0, p.ink);
            pen.change(row.ui.painter(), row.at(end), by, &change, 17.0);
        };
        card(ctx, pen, "turn report", corner, gap, wide, |ui| {
            let over = match &r.kind {
                Kind::Turn(n) => format!("Turn {n} is over"),
                Kind::Season => "The season is over".into(),
                Kind::Away(_) => "While you were away".into(),
            };
            heading(ui, pen, &over, &span(r.from, r.to), p.ink);
            if let Kind::Away(Some(why)) = &r.kind {
                pen.space(ui, 4.0);
                pen.words(ui, "The world waits for you, as something went wrong:", Face::Text, 17.0, p.ink);
                pen.words(ui, why, Face::Bold, 17.0, p.tone(Tone::Poor));
            }
            ScrollArea::vertical().id_salt("report").max_height(most).auto_shrink([false, true]).show(ui, |ui| {
                pen.space(ui, 4.0);
                for (k, people, happy) in &r.is.towns {
                    let was = r.was.towns.iter().find(|t| t.0 == *k);
                    let (more, happier) = (i64::from(*people) - was.map_or(0, |t| i64::from(t.1)), i64::from(*happy) - was.map_or(i64::from(*happy), |t| i64::from(t.2)));
                    let name = &self.villages[*k].name;
                    row(ui, Icon::Community, if several { name } else { "People" }, people.to_string(), more, more.unsigned_abs().to_string());
                    if !several {
                        row(ui, Icon::Shelter, "Happy", format!("{happy}%"), happier, happier.unsigned_abs().to_string());
                    }
                }
                let coins = |n: u32| i64::from(n / COIN);
                let richer = coins(r.is.treasury) - coins(r.was.treasury);
                row(ui, Icon::Coin, "Treasury", coins(r.is.treasury).to_string(), richer, richer.unsigned_abs().to_string());
                pen.space(ui, 10.0);
                if !r.needs.is_empty() {
                    pen.words(ui, "What needs you", Face::Bold, 19.0, p.ink);
                    for (n, (k, note)) in r.needs.iter().take(MOST_NEEDS).enumerate() {
                        let text = if several { format!("{}: {}", self.villages[*k].name, note.text) } else { note.text.clone() };
                        let line = pen.words(ui, text, Face::Text, 17.0, p.tone(note.tone));
                        let line = ui.interact(line.rect, ui.scope_id().with(("need", n)), egui::Sense::click());
                        let line = line.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if if note.hint.is_empty() { line } else { line.on_hover_text(&note.hint) }.clicked() {
                            go = Some(*k);
                        }
                    }
                    more(ui, pen, r.needs.len(), MOST_NEEDS);
                    pen.space(ui, 10.0);
                }
                pen.words(ui, "What happened", Face::Bold, 19.0, p.ink);
                for (text, tone) in told.iter().take(MOST_TOLD) {
                    pen.words(ui, text, Face::Text, 17.0, p.tone(*tone));
                }
                if told.is_empty() {
                    pen.words(ui, "Nothing out of the ordinary.", Face::Text, 17.0, p.dim);
                }
                more(ui, pen, told.len(), MOST_TOLD);
            });
            pen.space(ui, 8.0);
            let mut row = pen.bare_row(ui, 42.0);
            let half = (row.width() - 10.0) / 2.0;
            let button = |text: &str, face: Face| Button::new(pen.rich(text, face, 18.0));
            let (stay, on) = if by_turns { ("Plan first", "Next turn") } else { ("Close", "Go on") };
            close = row.put(0.0, vec2(half, 38.0), button(stay, Face::Text)).clicked();
            // Time that goes by needs no word to go on.
            if !running {
                next = row.put(half + 10.0, vec2(half, 38.0), button(on, Face::Bold)).clicked();
            }
            pen.space(ui, 12.0);
        });
        if let Some(k) = go {
            self.go_to(k);
        }
        if close {
            self.turns.open = false;
        }
        if next && by_turns {
            self.next();
        } else if next {
            self.turns.open = false;
            self.go_on(self.speed);
        }
    }
}

/// How many more there are than are shown.
fn more(ui: &mut Ui, pen: Pen, all: usize, shown: usize) {
    if all > shown {
        pen.words(ui, format!("and {} more in the chronicle", all - shown), Face::Italic, 16.0, pen.p.dim);
    }
}
