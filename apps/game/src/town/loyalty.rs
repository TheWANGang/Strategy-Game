//! What towns think of the player (`sim::town::loyalty`): on the page of the people, on a card when
//! one means to leave or would come back, and in the chronicle.

use eframe::egui::{Button, Rect, Ui, vec2};
use sim::town::loyalty::{Change, Faith, Rank, Reason};

use super::desk::is_phone;
use super::ledger::{Note, beside, card, heading, many};
use super::realm::Moment;
use super::*;
use crate::style::{Icon, Part};

const WIDE: f32 = 360.0;
/// How many reasons are on the card.
const MOST_SAID: usize = 3;

/// What the player has seen of it.
#[derive(Default)]
pub(super) struct Heard {
    /// The towns whose card was put away. It comes back when they change their mind.
    pub(super) away: Vec<usize>,
}

impl Heard {
    pub(super) fn away_with(&mut self, town: usize) {
        self.away.push(town);
    }
}

pub(super) const fn rank_name(r: Rank) -> &'static str {
    match r {
        Rank::Town => "town",
        Rank::Confederation => "confederation",
        Rank::Kingdom => "kingdom",
    }
}

/// What it is about, and what can be done.
fn reason_says(r: Reason, by: i32) -> (&'static str, &'static str) {
    let good = by > 0;
    match r {
        Reason::Start => ("What any town would think", "Everything else counts from here"),
        Reason::Needs => ("Some are hungry, cold or without a home", "Send food or wood, or have more houses built"),
        Reason::Happiness if good => ("People are happy", "The happier they are, the more it counts"),
        Reason::Happiness => ("People are unhappy", "They are content from 50% on. See below what they lack"),
        Reason::Tax if good => ("Taxes are light", "Nobody minds 5% of what they save"),
        Reason::Tax => ("Taxes are heavy", "Nobody minds 5% of what they save, but every percent more counts"),
        Reason::Distance => ("They are far from you", "By road, from your first town or your capital. A governor near them makes it half as far"),
        Reason::Governor => ("A governor looks after them", "It counts for more with an open-handed one, and once their hall has its range"),
        Reason::Grudge => ("Their governor was slighted", "You refused them what they wanted. Grant them something, or give it time"),
        Reason::Decrees if good => ("Your decrees did them good", "Each that saw to something they now have"),
        Reason::Decrees => ("They may send no settlers", "They have no plots left, and you decreed that there be no more villages"),
        Reason::Goods => ("You sent them goods", "It is forgotten little by little"),
        Reason::Council if good => ("You decided for them", "What you said in the council. It is forgotten little by little"),
        Reason::Council => ("You decided against them", "What you said in the council, or did not answer. It is forgotten little by little"),
        Reason::Dues if good => ("Dues are light", "What your towns pay into the treasury they share"),
        Reason::Dues => ("Dues are heavy", "What your towns pay into the treasury they share"),
        Reason::Stores if good => ("They can count on the others' food", "The stores of your towns are shared"),
        Reason::Stores => ("They have to share their food", "The stores of your towns are shared, and they have plenty"),
        Reason::Rule if good => ("Their region rules itself", "It pays half the dues for it"),
        Reason::Rule => ("The crown rules their region closely", "It is harder for it to rise so"),
        Reason::Court => ("Your capital has a great hall", "A palace counts for more than a royal hall"),
        Reason::Works if good => ("The crown builds for them", "A granary or a cathedral of yours, or a great work that is under way in their town"),
        Reason::Works => ("They carry a great work", "What they send for it, and who is away. You choose how much, among the great works"),
        Reason::Laws if good => ("Your laws suit them", "What is law in your kingdom. It counts for more as people take to it"),
        Reason::Laws => ("Your laws do not suit them", "What is law in your kingdom. It counts for more as people take to it"),
        Reason::Border => ("Your border keeps their merchants out", "They pay a toll at it, or cannot trade over it at all"),
        Reason::OthersLives if good => ("Your people live better", "The happiness in your towns, next to their own"),
        Reason::OthersLives => ("Your people live worse", "The happiness in your towns, next to their own"),
    }
}

/// In a word.
fn faith_name(f: Faith, loyalty: Permille) -> (&'static str, Tone) {
    match f {
        Faith::Leaving => ("Means to leave", Tone::Poor),
        Faith::Wavering => ("Drags its feet", Tone::Fair),
        Faith::Steady if loyalty >= Permille::new(650) => ("Loyal", Tone::Good),
        Faith::Steady => ("Steady", Tone::Plain),
    }
}

impl TownPlay {
    /// A town has changed its mind about the player.
    pub(super) fn heard(&mut self, town: usize, change: Change) {
        self.heard.away.retain(|k| *k != town);
        let (text, tone) = match change {
            Change::Wavers => ("They drag their feet, and heed no decrees".to_string(), Tone::Poor),
            Change::Steadies => ("They are with you again".into(), Tone::Good),
            Change::Warns { days } => (format!("They mean to leave you in {}", many(days, "day", "days")), Tone::Poor),
            Change::Relents => ("They will stay with you after all".into(), Tone::Good),
            Change::Left => ("They have left you, and look after themselves from now on".into(), Tone::Poor),
            Change::WouldReturn => ("They would come back to you".into(), Tone::Good),
            Change::ThinksAgain => ("They would no longer come back".into(), Tone::Fair),
        };
        self.write(town, text, tone);
        if change == Change::Left {
            self.villages[town].name += NEIGHBOUR;
            if town == self.here {
                self.put_tool_away();
            }
        }
    }

    /// Tells the player when their towns together are called something else than before.
    pub(super) fn note_rank(&mut self) {
        let now = self.county.rank();
        self.note_crown();
        if now == self.rank {
            self.note_regions();
            return;
        }
        let text = match now {
            Rank::Kingdom => format!("Your confederation is a kingdom now: {}", self.realm_name()),
            Rank::Confederation if self.rank == Rank::Kingdom => "Too few towns are left for a crown, and they are a confederation again".into(),
            Rank::Confederation => "Your towns are a confederation now".into(),
            Rank::Town => "You are left with one town".into(),
        };
        let tone = if now > self.rank { Tone::Good } else { Tone::Poor };
        if now > self.rank {
            self.show_moment(Moment::Became(now));
        }
        self.rank = now;
        self.tell(self.today(), text, tone);
    }

    fn welcome_back(&mut self, town: usize) {
        _ = self.bid(Order::Welcome { town });
    }

    pub(super) fn welcomed(&mut self, town: usize) {
        let v = &mut self.villages[town];
        v.name = v.name.trim_end_matches(NEIGHBOUR).into();
        self.write(town, "They are yours again".into(), Tone::Good);
        self.note_rank();
    }

    /// What should be known of what a town thinks, by its name if `named`.
    pub(super) fn loyalty_note(&self, town: usize, named: bool) -> Option<Note> {
        let name = if named { self.villages[town].name.trim_end_matches(NEIGHBOUR) } else { "This town" };
        let (tone, text, hint) = match self.county.faith(town) {
            _ if self.county.towns[town].population() == 0 => return None,
            _ if self.county.would_return(town) => (Tone::Good, format!("{name} would come back to you"), "Welcome them on their page of the people"),
            Faith::Leaving if self.hears_leaving(town) => (Tone::Poor, format!("{name} asks the council to let it go"), "If nobody answers, they leave"),
            Faith::Leaving if self.county.is_held(town) => {
                let days = many(self.county.leaves_in(town)?, "day", "days");
                (Tone::Poor, format!("{name} is held back for {days}"), "Then they leave, unless their loyalty has grown. The page of the people says why")
            }
            Faith::Leaving => {
                let days = many(self.county.leaves_in(town)?, "day", "days");
                (Tone::Poor, format!("{name} means to leave you in {days}"), "No day counts on which their loyalty grows. The page of the people says why")
            }
            Faith::Wavering => (Tone::Fair, format!("{name} drags its feet"), "They heed no decrees, keep half their tax, and take their time. The page of the people says why"),
            Faith::Steady => return None,
        };
        Some(Note { tone, icon: Icon::Loyalty, text, hint: hint.into() })
    }

    /// The villages that would come back.
    pub(super) fn would_return(&self) -> Vec<usize> {
        (0..self.villages.len()).filter(|k| self.county.would_return(*k)).collect()
    }

    /// For the row of a town: its loyalty in percent. The first town has none.
    pub(super) fn loyalty_said(&self, town: usize) -> (String, Tone, &'static str) {
        match self.county.loyalty(town) {
            Some(l) => (format!("{}%", l.get() / 10), faith_name(self.county.faith(town), l).1, "How loyal they are"),
            None => ("–".into(), Tone::Plain, "Your first town never leaves you, nor does a capital"),
        }
    }

    /// How loyal the town turned to is, and why, at the top of the page of the people.
    pub(super) fn loyalty(&mut self, ui: &mut Ui, pen: Pen) {
        let town = self.here;
        let Some(loyalty) = self.county.loyalty(town).filter(|_| self.town().population() > 0) else { return };
        let p = pen.p;
        let left = self.county.has_left(town);
        pen.band(ui, if left { "Of what they think of you" } else { "Of loyalty" }, Part::People);
        let (word, tone) = if left { ("Went their own way", Tone::Fair) } else { faith_name(self.county.faith(town), loyalty) };
        let mut row = pen.row(ui, 37.0);
        let end = row.width();
        row.icon(0.0, Icon::Loyalty);
        row.left(46.0, word, Face::Bold, 19.0, p.tone(tone));
        let at = Rect::from_min_max(row.at(226.0) - vec2(0.0, 7.0 * pen.k), row.at(end - 56.0) + vec2(0.0, 7.0 * pen.k));
        pen.bar(row.ui.painter(), at, f32::from(loyalty.get()) / 1000.0, if tone == Tone::Plain { Tone::Good } else { tone });
        row.right(end, format!("{}%", loyalty.get() / 10), Face::Text, 19.0, p.ink);
        let to = self.county.leans_to(town);
        let goes = match to.cmp(&loyalty) {
            std::cmp::Ordering::Less => format!("As things are it falls to {}%, a little every day.", to.get() / 10),
            std::cmp::Ordering::Equal => "As things are it stays so.".into(),
            std::cmp::Ordering::Greater => format!("As things are it grows to {}%, a little every day.", to.get() / 10),
        };
        for (reason, by) in self.county.why(town) {
            self.reason(ui, pen, reason, by);
        }
        pen.words(ui, goes, Face::Italic, 17.0, p.dim);
        if let Some(note) = self.loyalty_note(town, false) {
            pen.words(ui, format!("{}. {}.", note.text, self.what_it_means(town)), Face::Text, 17.0, p.tone(note.tone));
        }
        if self.county.would_return(town) {
            let mut row = pen.bare_row(ui, 42.0);
            let button = Button::new(pen.rich("Welcome them back", Face::Bold, 18.0));
            if row.put(0.0, vec2(190.0, 34.0), button).clicked() {
                self.welcome_back(town);
            }
        } else if left {
            pen.words(ui, "They come back to you from 60% on, if you will have them. Goods sent to them count most.", Face::Italic, 17.0, p.dim);
        }
        pen.space(ui, 14.0);
    }

    fn what_it_means(&self, town: usize) -> &'static str {
        match self.county.faith(town) {
            Faith::Leaving if self.county.crown().is_some() => "The council hears them before they go",
            Faith::Leaving => "No day counts on which their loyalty grows",
            Faith::Wavering => "They heed no decrees, keep half their tax, and whoever keeps the hall takes their time",
            Faith::Steady => "All they have would be yours again",
        }
    }

    fn reason(&self, ui: &mut Ui, pen: Pen, reason: Reason, by: i32) {
        let p = pen.p;
        let (text, hint) = reason_says(reason, by);
        // Less than a percent is not worth a line.
        let percent = by / 10;
        if percent == 0 {
            return;
        }
        let mut row = pen.row(ui, 30.0);
        let end = row.width();
        row.left(46.0, text, Face::Text, 17.0, p.ink).on_hover_text(hint);
        if reason == Reason::Start {
            row.right(end, format!("{percent}%"), Face::Text, 17.0, p.dim);
        } else {
            pen.change(row.ui.painter(), row.at(end), i64::from(percent), &percent.abs().to_string(), 17.0);
        }
    }

    /// The town whose card is to be seen: one that means to leave, the soonest first, or one that
    /// would come back.
    fn on_card(&self) -> Option<usize> {
        let seen = |k: &usize| self.heard.away.contains(k) || self.hears_leaving(*k) || self.county.is_held(*k);
        let leaving = self.our_numbers().into_iter().filter(|k| !seen(k) && self.county.towns[*k].population() > 0);
        let leaving = leaving.filter_map(|k| Some((self.county.leaves_in(k)?, k))).min();
        leaving.map(|(_, k)| k).or_else(|| self.would_return().into_iter().find(|k| !seen(k)))
    }

    /// Whether that card is in the corner, which it shares with those of tools and settlers.
    pub(super) fn shows_loyalty(&self, ctx: &egui::Context) -> bool {
        let hidden = self.tool.is_some() || self.picked.is_some() || self.cards_wait() || self.settings || self.shows_ambitions() || self.shows_court(ctx);
        let covered = if is_phone(ctx) { self.open || self.shows_report() } else { self.over_land().is_some() };
        !hidden && !covered && self.on_card().is_some()
    }

    pub(super) fn loyalty_card(&mut self, ctx: &egui::Context, pen: Pen) {
        let Some(town) = self.on_card().filter(|_| self.shows_loyalty(ctx)) else { return };
        let room = ctx.content_rect().size();
        let mut pen = pen;
        pen.k = pen.k.max(((room.x - 20.0) / WIDE).min(room.y / 620.0).min(0.8));
        let p = pen.p;
        let name = self.villages[town].name.trim_end_matches(NEIGHBOUR);
        let returns = self.county.would_return(town);
        let (title, text) = if returns {
            ("They would come back".to_string(), "They went their own way, and think better of you now. All they have would be yours again.".to_string())
        } else {
            let days = many(self.county.leaves_in(town).unwrap_or(1), "day", "days");
            (format!("They {} {days}", ledger::LEAVES), "They have had enough, and would rather look after themselves. No day counts on which their loyalty grows.".to_string())
        };
        // The worst for one that leaves, the best for one that comes back.
        let mut why = self.county.why(town);
        why.retain(|(r, by)| *r != Reason::Start && (*by > 0) == returns);
        why.truncate(MOST_SAID);
        let (mut act, mut away) = (false, false);
        let (corner, gap) = beside(ctx, 26.0);
        card(ctx, pen, "loyalty", corner, gap, WIDE, |ui| {
            heading(ui, pen, name, &title, p.ink);
            pen.space(ui, 6.0);
            pen.words(ui, text, Face::Text, 18.0, p.ink);
            for (reason, by) in why {
                self.reason(ui, pen, reason, by);
            }
            pen.space(ui, 6.0);
            let mut row = pen.bare_row(ui, 40.0);
            let half = (row.width() - 10.0) / 2.0;
            let button = |text: &str, face: Face| Button::new(pen.rich(text, face, 18.0));
            act = row.put(0.0, vec2(half, 34.0), button(if returns { "Welcome them" } else { "See to it" }, Face::Bold)).clicked();
            away = row.put(half + 10.0, vec2(half, 34.0), button("Not now", Face::Text)).on_hover_text("The page of the people has it too").clicked();
            pen.space(ui, 12.0);
        });
        if act && returns {
            self.welcome_back(town);
        } else if act {
            self.go_to(town);
            self.open_page(Page::People);
        }
        if act || away {
            self.heard.away_with(town);
        }
    }
}
