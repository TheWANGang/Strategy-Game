//! Play in real time, at a pace that asks for no hurry. Days go by slowly and nobody has to end
//! anything. So the world itself sees to it that nothing is missed: the seasons leave a report, time
//! slows down when something goes wrong, and it looks after a player who has stepped away.
//! Every number of it is at the top of this file. How fast days go by is in `town.rs`.

use super::turns::{Kind, Standing, span};
use super::*;
use crate::style::Icon;

/// Without a touch of the mouse or a key for so long (s), the player has stepped away.
pub(super) const AWAY_S: f32 = 120.0;
/// How long it is to be read that a season is over (s).
const LETTER_S: f32 = 20.0;
/// What goes wrong is news if all was well with it for so many days.
const NEWS_AFTER_DAYS: u64 = 6;

/// In which town, what about, and whether people leave over it.
type Wrong = (usize, Icon, bool);

#[derive(Default)]
pub(super) struct Watch {
    /// The season so far: the day it began, or the game was gone on with, and how things stood.
    season: Option<(u64, Standing)>,
    /// How long the player has not touched anything (s).
    quiet_s: f32,
    /// Since when they have been away, and how things stood.
    away: Option<(u64, Standing)>,
    /// What the world waits for them with.
    waits: Option<String>,
    /// What goes wrong, in which town, and the last day it did. None until it was first looked at.
    /// That people leave over something is worse than that they go short of it.
    wrongs: Option<Vec<(Wrong, u64)>>,
    /// To be read by the clock, and for how long still (s).
    letter: Option<(String, f32)>,
}

impl TownPlay {
    /// Lets the days go by from the start, if they are not played by turns.
    pub fn begin(&mut self) {
        if !self.is_by_turns() {
            self.watch.season = Some((self.today(), self.standing()));
            self.go_on(0);
        }
    }

    /// Every frame: how long it took (s), and whether the player touched anything.
    pub(super) fn watch(&mut self, dt: f32, touched: bool) {
        if let Some(f) = &mut self.friend {
            f.grow_older(dt);
        }
        if let Some((_, left)) = &mut self.watch.letter {
            *left -= dt;
            if *left <= 0.0 {
                self.watch.letter = None;
            }
        }
        if touched {
            self.watch.quiet_s = 0.0;
            self.come_back();
        } else {
            self.watch.quiet_s += dt;
        }
        let leaves = self.watch.quiet_s >= AWAY_S && self.is_running() && !self.is_by_turns() && !self.cards_wait();
        if leaves && self.watch.away.is_none() {
            self.watch.away = Some((self.today(), self.standing()));
        }
    }

    /// The player is there again, and is told what they missed.
    fn come_back(&mut self) {
        let Some((from, was)) = self.watch.away.take() else { return };
        let waits = self.watch.waits.take();
        if self.today() > from && !self.is_by_turns() {
            self.report(Kind::Away(waits), from, was);
            self.turns.open = true;
            self.open = false;
            self.watch.letter = None;
        }
    }

    pub(super) fn letter(&self) -> Option<&str> {
        self.watch.letter.as_ref().map(|l| l.0.as_str())
    }

    pub(super) fn letter_read(&mut self) {
        self.watch.letter = None;
    }

    /// In the evening of each day in real time. True if the world is to wait for the player.
    pub(super) fn evening(&mut self) -> bool {
        if self.is_by_turns() {
            self.watch = Watch::default();
            return false;
        }
        let today = self.today();
        let begins = today.is_multiple_of(SEASON_DAYS);
        // A saved game goes on in the middle of one.
        if begins || self.watch.season.is_none() {
            let now = self.standing();
            let over = self.watch.season.replace((today, now)).filter(|_| begins);
            // Nobody is there to read it, and what they have not read yet is not taken from them.
            if let Some((from, was)) = over.filter(|_| self.watch.away.is_none() && !self.shows_report()) {
                self.report(Kind::Season, from, was);
                self.watch.letter = Some((format!("{} is over. See how it went", span(from, today)), LETTER_S));
            }
        }
        let Some(wrong) = self.news_of_wrongs(today) else { return false };
        // With a friend the world goes on.
        if self.watch.away.is_some() && !self.is_shared() {
            (self.paused, self.watch.waits) = (true, Some(wrong));
            return true;
        }
        self.speed = 0;
        false
    }

    /// The worst of what goes wrong and did not lately.
    fn news_of_wrongs(&mut self, today: u64) -> Option<String> {
        let all: Vec<(usize, ledger::Note)> = self.needs().into_iter().filter(|(_, n)| n.tone == Tone::Poor).collect();
        let first = self.watch.wrongs.is_none();
        let known = self.watch.wrongs.get_or_insert_default();
        known.retain(|(_, day)| today - day <= NEWS_AFTER_DAYS);
        let mut news = None;
        for (k, note) in all {
            let what = (k, note.icon, note.text.contains(ledger::LEAVES));
            if let Some(old) = known.iter_mut().find(|o| o.0 == what) {
                old.1 = today;
                continue;
            }
            known.push((what, today));
            if news.is_none() && !first {
                news = Some(if self.villages.len() > 1 { format!("{}: {}", self.villages[k].name, note.text) } else { note.text });
            }
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Desk, play, villages, wait};
    use super::*;

    /// So many people live there, with so much of all that they need.
    fn settle(p: &mut TownPlay, people: u32, each: u32) {
        let mut stock = Stock::new(0, 0, 0);
        for good in Good::FOOD.into_iter().chain([Good::Wood]) {
            stock.add(good, each);
        }
        let day = p.today();
        p.county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), people, stock);
        p.county.towns[0].tick = day;
    }

    /// A village with plenty of everything, for which time has begun.
    fn well_off() -> TownPlay {
        let mut p = play();
        settle(&mut p, 8, 3_000);
        p.begin();
        p
    }

    fn says(p: &mut TownPlay, desk: &mut Desk, what: &str) -> bool {
        desk.frame(p, Vec::new());
        desk.frame(p, Vec::new()).iter().any(|t| t.0.contains(what))
    }

    #[test]
    fn days_go_by_slowly_from_the_start_and_each_season_leaves_a_report() {
        let (mut p, mut desk) = (well_off(), Desk::new(1_600.0, 900.0));
        assert!(!p.is_by_turns() && p.is_running());
        wait(&mut p, 11);
        assert_eq!(p.today(), 1, "a day takes ten seconds");
        wait(&mut p, 110);
        assert_eq!((p.today(), p.is_running(), p.shows_report()), (SEASON_DAYS, true, false), "it goes on, and nothing is in the way");
        assert!(says(&mut p, &mut desk, "Spring, year 1 is over"));
        p.turn_report();
        assert_eq!(p.letter(), None, "it is being read");
        assert!(says(&mut p, &mut desk, "The season is over") && says(&mut p, &mut desk, "Close"));
        assert!(!says(&mut p, &mut desk, "Go on") && !says(&mut p, &mut desk, "Next turn"));
        // What is being read is not taken away by the next.
        wait(&mut p, 130);
        assert!(p.today() > 2 * SEASON_DAYS && says(&mut p, &mut desk, "Spring, year 1"));
        p.turn_report();
        wait(&mut p, 120);
        assert!(p.letter().is_some_and(|l| l.starts_with("Autumn")), "{:?}", p.letter());
        p.watch(LETTER_S, false);
        assert_eq!(p.letter(), None, "it does not stay for ever");
    }

    /// Somebody who has gone, with the day they left.
    fn gone() -> (TownPlay, u64) {
        let mut p = well_off();
        wait(&mut p, 21);
        p.watch(AWAY_S - 1.0, false);
        assert!(p.watch.away.is_none(), "they may be watching");
        p.watch(1.0, false);
        assert!(p.watch.away.is_some());
        let day = p.today();
        (p, day)
    }

    #[test]
    fn a_player_who_was_away_is_told_what_they_missed() {
        let (mut p, left) = gone();
        let mut desk = Desk::new(1_600.0, 900.0);
        wait(&mut p, 50);
        assert!(p.today() > left + 3 && p.is_running(), "all is well, so it goes on");
        p.watch(0.1, true);
        assert!(p.shows_report() && says(&mut p, &mut desk, "While you were away"));
        assert!(p.is_running() && !says(&mut p, &mut desk, "The world waits"));
        // A short look elsewhere is nothing to report.
        p.turn_report();
        p.watch(AWAY_S, false);
        p.watch(0.1, true);
        assert!(!p.shows_report());
    }

    #[test]
    fn a_mouse_that_lies_still_is_nobody() {
        let (mut p, _) = gone();
        let mut desk = Desk::new(1_600.0, 900.0);
        let mut mouse = |p: &mut TownPlay, x: f32| _ = desk.frame(p, vec![egui::Event::PointerMoved(egui::pos2(x, 500.0))]);
        mouse(&mut p, 700.0);
        p.watch(AWAY_S, false);
        let day = p.today();
        wait(&mut p, 20);
        mouse(&mut p, 700.0);
        assert!(p.watch.away.is_some() && p.today() > day);
        mouse(&mut p, 720.0);
        assert!(p.watch.away.is_none() && p.shows_report());
    }

    #[test]
    fn the_world_waits_for_a_player_who_is_away_when_something_goes_wrong() {
        let (mut p, _) = gone();
        let mut desk = Desk::new(1_600.0, 900.0);
        settle(&mut p, 60, 0);
        wait(&mut p, 60);
        let day = p.today();
        wait(&mut p, 60);
        assert_eq!((p.today(), p.is_running()), (day, false), "it is not made worse");
        p.watch(0.1, true);
        assert!(says(&mut p, &mut desk, "The world waits for you") && says(&mut p, &mut desk, "Go on"));
        p.go_on(0);
        wait(&mut p, 30);
        assert!(p.today() > day, "it is known now");
    }

    #[test]
    fn time_slows_down_once_when_something_goes_wrong() {
        let mut p = well_off();
        p.go_on(2);
        wait(&mut p, 3);
        assert_eq!(p.speed, 2);
        settle(&mut p, 60, 0);
        wait(&mut p, 5);
        assert_eq!((p.speed, p.is_running()), (0, true));
        // The player knows, and may still be in a hurry: only what is new or worse is news.
        let slowed = |p: &mut TownPlay| {
            p.go_on(2);
            wait(p, 1);
            usize::from(p.speed == 0)
        };
        let times: usize = (0..12).map(|_| slowed(&mut p)).sum();
        assert!((1..=4).contains(&times), "{times}");
    }

    #[test]
    fn by_turns_nobody_is_watched() {
        let mut p = play();
        p.set_tempo(Tempo::STANDARD);
        p.begin();
        assert!(!p.is_running(), "nothing moves before the first turn");
        p.go_on(0);
        p.watch(AWAY_S, false);
        wait(&mut p, 10);
        assert!(p.watch.away.is_none() && p.letter().is_none() && p.today() > 0);
    }
}
