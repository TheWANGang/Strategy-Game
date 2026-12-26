//! The great works of a kingdom (`sim::town::works`) on the screen of the realm ([`super::realm`]):
//! what to build next and where, who carries how much of it, and how far it is.

use eframe::egui::{Align2, Button, Rect, Ui, vec2};
use sim::town::works::{Built, CATHEDRAL_SEATS, FAIR_HANDS, GRANARY_HOLDS, HEAVY_HANDS, Project, Share, Work, WorksError, Wrought};

use super::ledger::{Note, good_icon, many};
use super::realm::{Moment, choose, point};
use super::regions::big_button;
use super::towns::small_plaque;
use super::*;
use crate::style::{Icon, Part};

/// What the player is choosing on that screen.
#[derive(Default)]
pub(super) struct Plans {
    work: Option<Work>,
    town: Option<usize>,
    /// They have asked once to give the work up.
    gives_up: bool,
}

pub(super) const fn work_icon(w: Work) -> Icon {
    match w {
        Work::GreatRoad => Icon::Connection,
        Work::Granary => Icon::Grain,
        Work::Cathedral => Icon::Community,
    }
}

const fn work_name(w: Work) -> &'static str {
    match w {
        Work::GreatRoad => "Great road",
        Work::Granary => "Granary",
        Work::Cathedral => "Cathedral",
    }
}

fn work_hint(w: Work) -> String {
    match w {
        Work::GreatRoad => format!("Paved all the way from your capital. Goods go {GREAT_ROADS_GO_FURTHER} times as fast as on a track, and towns along it feel nearer to you"),
        Work::Granary => format!("Holds up to {GRANARY_HOLDS} grain that its town has too much of, and sends it to any town that is short of food. Your towns like you for it"),
        Work::Cathedral => format!("Made out of a town's church, with room for {CATHEDRAL_SEATS} more. Every town likes you for it, its own the most"),
    }
}

const fn share_name(s: Share) -> &'static str {
    match s {
        Share::Nothing => "None",
        Share::Fair => "Fair",
        Share::Heavy => "Heavy",
    }
}

fn share_hint(s: Share) -> String {
    match s {
        Share::Nothing => "Sends nothing, and nobody".into(),
        Share::Fair => format!("{}% of its people are away for it, and it sends a little of what it can spare", FAIR_HANDS.get() / 10),
        Share::Heavy => format!("{}% of its people are away for it, and it sends most of what it can spare. It likes you less for it", HEAVY_HANDS.get() / 10),
    }
}

impl TownPlay {
    /// "The great road to Ashby".
    pub(super) fn project_name(&self, p: Project) -> String {
        let town = self.plain_name(p.town);
        match p.work {
            Work::GreatRoad => format!("The great road to {town}"),
            Work::Granary => format!("The royal granary of {town}"),
            Work::Cathedral => format!("The cathedral of {town}"),
        }
    }

    /// What is wanted most of the goods that nobody can send, if the work waits for them.
    fn work_waits_for(&self) -> Option<Good> {
        let site = self.county.site().filter(|s| s.waits())?;
        let lacks = |g: &Good| self.county.still_lacks(*g);
        let goods = site.goods().iter().map(|g| g.0);
        goods.filter(|g| lacks(g) > 0 && self.county.could_send(*g) == 0).max_by_key(lacks)
    }

    /// News of the works, from a day that has passed.
    pub(super) fn works_heard(&mut self, w: Wrought) {
        let (text, tone) = match w {
            Wrought::Finished(p) => {
                if !self.has_moment() {
                    self.show_moment(Moment::Built(p));
                }
                (format!("{} is finished", self.project_name(p)), Tone::Good)
            }
            Wrought::Lost(p) => (format!("Nobody goes on with {}", hall::lower_first(&self.project_name(p))), Tone::Poor),
        };
        self.tell(self.today(), text, tone);
    }

    /// For what needs the player.
    pub(super) fn works_notes(&self) -> Vec<(usize, Note)> {
        if self.county.crown().is_none() {
            return Vec::new();
        }
        let note = |icon, text, hint: &str| Note { tone: Tone::Good, icon, text, hint: hint.into() };
        let Some(site) = self.county.site() else {
            let hint = "Choose one on the page of the halls, for all towns, or under the choices for your kingdom";
            let note = note(Icon::Hammer, "No great work is under way in your kingdom".into(), hint);
            let any = self.could_begin().is_some();
            return any.then_some((self.county.seat(), note)).into_iter().collect();
        };
        let name = self.project_name(site.project);
        let text = if self.county.work_days(site.project).is_none() {
            format!("{name} stands still, as no town carries any of it")
        } else if let Some(good) = self.work_waits_for() {
            format!("{name} waits for {}", good_name(good).to_lowercase())
        } else {
            return Vec::new();
        };
        vec![(site.project.town, note(work_icon(site.project.work), text, "See to who carries it, among the great works"))]
    }

    /// Some work that could be begun today.
    fn could_begin(&self) -> Option<Project> {
        let all = Work::ALL.into_iter().flat_map(|work| self.our_numbers().into_iter().map(move |town| Project { work, town }));
        all.into_iter().find(|p| self.county.can_begin(*p).is_ok())
    }

    pub(super) fn works_button(&mut self, ui: &mut Ui, pen: Pen) {
        if self.county.crown().is_none() {
            return;
        }
        let text = self.county.site().map_or_else(|| "Begin a great work".into(), |s| format!("{}, {}%", self.project_name(s.project), s.progress().get() / 10));
        let mut row = pen.bare_row(ui, 46.0);
        let wide = row.width();
        let hint = "A great road, a granary or a cathedral, which all your towns carry together";
        if row.put(0.0, vec2(wide, 38.0), |ui: &mut Ui| small_plaque(ui, pen, Icon::Hammer, &text, false)).on_hover_text(hint).clicked() {
            self.show_moment(Moment::Works);
        }
    }

    pub(super) fn works_page(&mut self, ui: &mut Ui, pen: Pen) {
        match self.county.site().map(|s| s.project) {
            Some(p) => self.under_way(ui, pen, p),
            None => self.next_work(ui, pen),
        }
        self.who_carries(ui, pen);
        self.what_stands(ui, pen);
    }

    /// The towns that a work could be for, those that already have it left out.
    fn towns_for(&self, work: Work) -> Vec<usize> {
        let could = |town: &usize| !matches!(self.county.can_begin(Project { work, town: *town }), Err(WorksError::Done | WorksError::NoTown | WorksError::NoRoad | WorksError::NoChurch));
        self.our_numbers().into_iter().filter(could).collect()
    }

    fn next_work(&mut self, ui: &mut Ui, pen: Pen) {
        let work = self.court.plans.work.unwrap_or(Work::GreatRoad);
        let all = Work::ALL.map(|w| (w, work_icon(w), work_name(w), work_hint(w)));
        if let Some(to) = choose(ui, pen, "What to build", work, &all) {
            (self.court.plans.work, self.court.plans.town) = (Some(to), None);
            return;
        }
        let towns = self.towns_for(work);
        // The town that thinks least of the crown has most use for it.
        let least = towns.iter().copied().min_by_key(|k| self.county.loyalty(*k).unwrap_or(Permille::ONE));
        let Some(mut town) = self.court.plans.town.filter(|k| towns.contains(k)).or(least) else {
            let text = match work {
                Work::GreatRoad => "Great roads go to all your towns.",
                Work::Granary => "Every town of yours has one.",
                Work::Cathedral => "No town of yours has a finished church that is not a cathedral yet.",
            };
            pen.words(ui, text, Face::Text, 18.0, pen.p.ink);
            return pen.space(ui, 8.0);
        };
        let mut row = pen.bare_row(ui, 42.0);
        let wide = row.width() - 84.0;
        row.left(0.0, if work == Work::GreatRoad { "To" } else { "In" }, Face::Text, 18.0, pen.p.ink);
        row.put(84.0, vec2(wide, 32.0), |ui: &mut Ui| {
            let choice = egui::ComboBox::from_id_salt("work's town").width(ui.available_width()).selected_text(pen.rich(self.plain_name(town), Face::Bold, 18.0));
            let choice = choice.show_ui(ui, |ui| {
                for k in &towns {
                    ui.selectable_value(&mut town, *k, self.plain_name(*k));
                }
            });
            choice.response
        });
        self.court.plans.town = Some(town);
        let p = Project { work, town };
        let costs = self.county.costs_of(p);
        for (good, needs) in &costs.goods {
            let has = self.county.could_send(*good);
            let mut row = pen.row(ui, 32.0);
            let end = row.width();
            row.icon(0.0, good_icon(*good));
            row.left(46.0, format!("{needs} {}", good_name(*good).to_lowercase()), Face::Text, 18.0, pen.p.ink);
            let tone = if has >= *needs { Tone::Good } else { Tone::Fair };
            row.right(end, format!("{has} to spare now"), Face::Text, 17.0, pen.p.tone(tone)).on_hover_text("What your towns could send today, with what each is to carry. More can come while the work goes on");
        }
        let coins = costs.coins.div_ceil(COIN);
        let can = self.county.can_begin(p);
        let under = match can {
            Err(WorksError::CannotPay { .. }) => format!("Costs {coins} coins, and you have too few"),
            _ => match self.county.work_days(p) {
                Some(days) => format!("{coins} coins now, and {} of work", many(days, "day", "days")),
                None => format!("{coins} coins now, but no town carries any of it"),
            },
        };
        pen.space(ui, 4.0);
        if big_button(ui, pen, work_icon(work), &format!("Begin {}", hall::lower_first(&self.project_name(p))), &under, can.is_ok()) && self.bid(Order::BeginWork(p)).is_ok() {
            self.tell(self.today(), format!("{} is begun", self.project_name(p)), Tone::Good);
            self.court.plans = Plans::default();
        }
    }

    fn under_way(&mut self, ui: &mut Ui, pen: Pen, p: Project) {
        let Some(site) = self.county.site().cloned() else { return };
        let mut row = pen.bare_row(ui, 34.0);
        let end = row.width();
        let at = Rect::from_min_max(row.at(0.0) - vec2(0.0, 7.0 * pen.k), row.at(end - 56.0) + vec2(0.0, 7.0 * pen.k));
        pen.bar(row.ui.painter(), at, f32::from(site.progress().get()) / 1000.0, Tone::Good);
        row.right(end, format!("{}%", site.progress().get() / 10), Face::Text, 19.0, pen.p.ink);
        for (good, needs, has) in site.goods() {
            let mut row = pen.row(ui, 32.0);
            row.icon(0.0, good_icon(*good));
            row.left(46.0, format!("{has} of {needs} {}", good_name(*good).to_lowercase()), Face::Text, 18.0, pen.p.ink);
            let coming = needs - has - self.county.still_lacks(*good);
            if coming > 0 {
                row.right(end, format!("{coming} on the way"), Face::Text, 17.0, pen.p.dim);
            }
        }
        let (says, tone) = match (self.work_waits_for(), self.county.work_days(p)) {
            (_, None) => ("It stands still: no town carries any of it.".into(), Tone::Poor),
            (Some(g), _) => (format!("It waits for {}, and no town that carries it has more to spare. Everybody is at home meanwhile.", good_name(g).to_lowercase()), Tone::Poor),
            (None, Some(_)) if site.waits() => ("It waits for goods on their way. Everybody is at home meanwhile.".into(), Tone::Fair),
            (None, Some(days)) => (format!("{} of work left.", many(days, "day", "days")), Tone::Plain),
        };
        let ink = if tone == Tone::Plain { pen.p.dim } else { pen.p.tone(tone) };
        pen.words(ui, says, Face::Italic, 17.0, ink);
        let mut row = pen.bare_row(ui, 42.0);
        let sure = self.court.plans.gives_up;
        let text = if sure { "Give it up, and lose the coins" } else { "Give it up" };
        let button = Button::new(pen.rich(text, Face::Text, 17.0));
        let hint = "The goods that have come stay in that town. The coins are gone";
        if row.put(0.0, vec2(if sure { 230.0 } else { 100.0 }, 32.0), button).on_hover_text(hint).clicked() {
            if sure {
                _ = self.bid(Order::GiveUpWork);
                self.tell(self.today(), format!("You gave up {}", hall::lower_first(&self.project_name(p))), Tone::Fair);
            }
            self.court.plans.gives_up = !sure;
        }
    }

    /// Each town, and how much it carries.
    fn who_carries(&mut self, ui: &mut Ui, pen: Pen) {
        pen.band(ui, "Who carries it", Part::Work);
        let mut chosen: Vec<(usize, Share)> = Vec::new();
        let towns = self.our_numbers();
        let shares = |ui: &mut Ui, pen: Pen, name: &str, under: &str, tone: Tone, now: Option<Share>| {
            let mut picked = None;
            let mut row = pen.row(ui, 48.0);
            let end = row.width();
            let painter = row.ui.painter().clone();
            let top = row.at(0.0) - vec2(0.0, 10.0 * pen.k);
            pen.text(&painter, top, Align2::LEFT_CENTER, name, Face::Text, 18.0, pen.p.ink);
            let ink = if tone == Tone::Plain { pen.p.dim } else { pen.p.tone(tone) };
            pen.text(&painter, top + vec2(0.0, 19.0 * pen.k), Align2::LEFT_CENTER, under, Face::Italic, 15.0, ink);
            for (n, s) in Share::ALL.into_iter().enumerate() {
                let on = now == Some(s);
                let ink = if on { pen.p.chosen.text } else { pen.p.ink };
                let button = Button::new(pen.rich(share_name(s), Face::Text, 16.0).color(ink));
                let button = if on { button.fill(pen.p.chosen.fill) } else { button };
                if row.put(end - 62.0 * (3 - n) as f32, vec2(58.0, 32.0), button).on_hover_text(share_hint(s)).clicked() {
                    picked = Some(s);
                }
            }
            picked
        };
        let first = self.county.share(towns[0]);
        let same = towns.iter().all(|k| self.county.share(*k) == first).then_some(first);
        if let Some(s) = shares(ui, pen, "Every town", if same.is_some() { "all the same" } else { "set them all at once" }, Tone::Plain, same) {
            chosen.extend(towns.iter().map(|k| (*k, s)));
        }
        for k in towns {
            let people = self.county.towns[k].population();
            let (under, tone) = match self.county.loyalty(k) {
                None => (format!("your capital, {}", many(people, "person", "people")), Tone::Plain),
                Some(l) => {
                    let tone = if self.county.faith(k) == sim::town::loyalty::Faith::Steady { Tone::Plain } else { Tone::Poor };
                    (format!("{}% loyal, {}", l.get() / 10, many(people, "person", "people")), tone)
                }
            };
            if let Some(s) = shares(ui, pen, self.plain_name(k), &under, tone, Some(self.county.share(k))) {
                chosen.push((k, s));
            }
        }
        for (k, s) in chosen {
            _ = self.bid(Order::SetShare { town: k, share: s });
        }
        let text = format!("A fair share takes {}% of a town's people, a heavy one {}%. They are missing at their work, and towns mind a heavy share.", FAIR_HANDS.get() / 10, HEAVY_HANDS.get() / 10);
        pen.words(ui, text, Face::Italic, 16.0, pen.p.dim);
        pen.space(ui, 6.0);
    }

    fn what_stands(&self, ui: &mut Ui, pen: Pen) {
        let own = |b: &&Built| self.county.is_players(b.project.town);
        let all: Vec<&Built> = self.county.built().iter().filter(own).collect();
        if all.is_empty() {
            return;
        }
        pen.band(ui, "What stands", Part::Hall);
        for b in all {
            let mut row = pen.row(ui, 34.0);
            let end = row.width();
            row.icon(0.0, work_icon(b.project.work));
            row.left(46.0, self.project_name(b.project), Face::Text, 18.0, pen.p.ink);
            if b.project.work == Work::Granary {
                row.right(end, format!("{} grain", b.grain), Face::Text, 17.0, pen.p.dim);
            }
        }
        pen.space(ui, 6.0);
    }

    /// After one is finished: what it does.
    pub(super) fn built_page(&mut self, ui: &mut Ui, pen: Pen, p: Project) {
        let town = self.plain_name(p.town);
        match p.work {
            Work::GreatRoad => {
                point(ui, pen, Icon::Connection, &format!("Goods and merchants go {GREAT_ROADS_GO_FURTHER} times as fast on it as on a track, and {GREAT_ROAD_CARRIES} goods a day"));
                point(ui, pen, Icon::Loyalty, &format!("{town} feels nearer to you, and so do the towns along it"));
            }
            Work::Granary => {
                point(ui, pen, Icon::Grain, &format!("It fills with what grain {town} has too much of, up to {GRANARY_HOLDS}"));
                point(ui, pen, Icon::Food, "Carts leave it for any town of yours that is short of food");
                point(ui, pen, Icon::Loyalty, "Your towns like you for it");
            }
            Work::Cathedral => {
                point(ui, pen, Icon::Community, &format!("{CATHEDRAL_SEATS} more people find a place in it, as long as there is a priest who can read"));
                point(ui, pen, Icon::Loyalty, &format!("All your towns like you for it, {town} the most"));
            }
        }
        point(ui, pen, Icon::Hammer, "Your towns are free to carry the next great work");
    }
}
