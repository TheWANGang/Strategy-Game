//! The crown, its council and its borders in the interface (`sim::town::crown` and
//! `sim::town::council`): a card when a crown could be raised and one for each matter that waits, a
//! part of the page of the halls, and the land of each town for the renderer's borders.

use eframe::egui::{Button, Color32, Sense, Stroke, StrokeKind, Ui, vec2};
use sim::town::council::{Answer, Brought, HELD_DAYS, Heard as News, Matter};
use sim::town::crown::{Border, LONGEST_NAME, TOLL};
use sim::town::loyalty::Change;
use sim::{Colour, GameState, ParcelId, Parcels, PlayerId, RegionId};

use super::desk::is_phone;
use super::hall::title_name;
use super::ledger::{Note, beside, card, heading, many, plaque};
use super::towns::small_plaque;
use super::*;
use crate::cdlod::borders::smooth_parcel;
use crate::regions::parcels;
use crate::style::{GOLD_LINE, Icon, Part};
use crate::world::World;

const WIDE: f32 = 380.0;

/// What a crown can choose for its banners and its border.
pub(super) const COLOURS: [(&str, Color32); 8] = [
    ("Crimson", Color32::from_rgb(158, 38, 44)),
    ("Azure", Color32::from_rgb(40, 84, 160)),
    ("Forest", Color32::from_rgb(40, 104, 62)),
    ("Purple", Color32::from_rgb(104, 50, 122)),
    ("Ochre", Color32::from_rgb(176, 116, 28)),
    ("Teal", Color32::from_rgb(24, 112, 118)),
    ("Slate", Color32::from_rgb(70, 78, 96)),
    ("Rose", Color32::from_rgb(178, 74, 108)),
];

/// What the player has chosen and seen of it.
#[derive(Default)]
pub(super) struct Court {
    /// The matters whose card was put away.
    away: Vec<Matter>,
    /// The same of the crown that could be raised.
    not_now: bool,
    name: Option<String>,
    colours: usize,
    capital: Option<usize>,
    /// Whose land each parcel is, as last given to the renderer.
    land: Option<(Vec<Holding>, GameState)>,
}

/// Parcels within one border, and its colour.
type Holding = (Vec<ParcelId>, [u8; 3]);

fn border_looks(b: Border) -> (&'static str, String) {
    match b {
        Border::Open => ("Open", "Merchants from outside come and go as they like".into()),
        Border::Toll => ("Tolled", format!("You keep {}% of what outside merchants are paid, so they bring less. Villages that left you like you less for it", TOLL.get() / 10)),
        Border::Closed => ("Closed", "No merchant takes goods in or out. Villages that left you like you much less for it".into()),
    }
}

impl TownPlay {
    fn plain_name(&self, town: usize) -> &str {
        self.villages[town].name.trim_end_matches(NEIGHBOUR)
    }

    /// What the player's towns together are called.
    pub(super) fn realm_name(&self) -> String {
        self.county.crown().map_or_else(|| format!("Your {}", rank_name(self.county.rank())), |c| c.name.clone())
    }

    /// The colour of the kingdom, if there is one.
    pub(super) fn realm_colour(&self) -> Option<Color32> {
        self.county.crown().map(|c| COLOURS[usize::from(c.colours) % COLOURS.len()].1)
    }

    /// What it is about, in a few words and in a sentence.
    fn matter_says(&self, m: Matter) -> (String, String) {
        let name = |k: usize| self.plain_name(k);
        match m {
            Matter::Road([a, b]) => ("A dispute over a road".into(), format!("{} and {} are at odds over the road between them: whose carts go first, and who mends it.", name(a), name(b))),
            Matter::Food { town, from, good, amount } => {
                (format!("{} is short of food", name(town)), format!("They ask for {amount} {} from {}, which has plenty.", good_name(good).to_lowercase(), name(from)))
            }
            Matter::Relief(town) => (format!("{} asks for relief", name(town)), "Their taxes are heavy, and they ask for some of the money back.".into()),
            Matter::Fair(town) => (format!("A fair in {}", name(town)), "People are happy there and would hold a fair in your name, if you pay for it.".into()),
            Matter::Border { town, to: Border::Toll } => (format!("{} wants a toll", name(town)), "They make crafts and tools, and would have outside merchants pay at the border.".into()),
            Matter::Border { town, .. } => (format!("{} wants an open border", name(town)), "They live by trade, and would have outside merchants come freely.".into()),
            Matter::Leave(town) => (format!("{} asks to leave", name(town)), "Their warning is over. In a kingdom nobody goes before the council has heard them.".into()),
        }
    }

    fn answer_says(&self, m: Matter, a: Answer) -> (String, Icon) {
        let name = |k: usize| self.plain_name(k);
        let (text, icon) = match (m, a) {
            (Matter::Road(_), Answer::Pay) => ("The crown mends it".into(), Icon::Coin),
            (Matter::Road([first, second]), _) => (format!("Side with {}", name(if a == Answer::Yes { first } else { second })), Icon::Hall),
            (Matter::Food { from, .. }, Answer::Yes) => (format!("Have {} share", name(from)), Icon::Food),
            (Matter::Relief(_), Answer::Yes) => ("Give some back".into(), Icon::Coin),
            (Matter::Fair(_), Answer::Yes) => ("Pay for the fair".into(), Icon::Beer),
            (Matter::Border { to: Border::Toll, .. }, Answer::Yes) => ("Set a toll".into(), Icon::Coin),
            (Matter::Border { .. }, Answer::Yes) => ("Open the border".into(), Icon::Connection),
            (Matter::Leave(_), Answer::Yes) => ("Let them go".into(), Icon::Sign),
            (Matter::Leave(_), _) => ("Hold them back".into(), Icon::Loyalty),
            _ => ("Refuse".into(), Icon::Hall),
        };
        (text, icon)
    }

    /// What an answer comes to, before it is given.
    fn outcome_says(&self, m: Matter, a: Answer) -> String {
        let out = self.county.outcome(m, a);
        let mut all = Vec::new();
        if out.coins > 0 {
            all.push(format!("{} coins", out.coins.div_ceil(COIN)));
        }
        let signed = |by: i32| format!("{}{}%", if by < 0 { "−" } else { "+" }, by.abs() / 10);
        match (m, a) {
            (Matter::Leave(_), Answer::Yes) => all.push("a village of its own again".into()),
            (Matter::Leave(_), _) => {
                all.push(format!("{HELD_DAYS} days"));
                all.extend(out.minds.first().map(|(_, by)| format!("all others {}", signed(*by))));
            }
            _ => all.extend(out.minds.iter().map(|(k, by)| format!("{} {}", self.plain_name(*k), signed(*by)))),
        }
        if all.is_empty() { "nobody minds".into() } else { all.join(", ") }
    }

    /// Who brings it.
    fn speaker(&self, b: &Brought) -> String {
        match b.by {
            Some(k) => format!("{} {} of {}", self.title_of(k).map_or("", title_name), self.keepers_name(k), self.plain_name(k)),
            None => "The council".into(),
        }
    }

    fn decide(&mut self, m: Matter, a: Answer) {
        let said = format!("The council: {}. You chose: {}", self.matter_says(m).0, super::hall::lower_first(&self.answer_says(m, a).0));
        if self.county.answer(m, a).is_err() {
            return;
        }
        self.tell(self.today(), said, Tone::Good);
        if let (Matter::Leave(town), Answer::Yes) = (m, a) {
            self.heard(town, Change::Left);
        }
    }

    /// News of the council, from a day that has passed.
    pub(super) fn council_heard(&mut self, news: News) {
        let (m, how, tone) = match news {
            News::Brought(m) => (m, "", Tone::Good),
            News::Lapsed(m) => (m, ". Nobody answered them, and they hold it against you", Tone::Poor),
        };
        self.court.away.retain(|a| *a != m);
        self.tell(self.today(), format!("The council: {}{how}", self.matter_says(m).0), tone);
    }

    fn days_left(&self, b: &Brought) -> String {
        many(b.until.saturating_sub(self.today()).max(1) as u32, "day", "days")
    }

    /// For what needs the player, and in which town.
    pub(super) fn council_notes(&self) -> Vec<(usize, Note)> {
        let of = |b: &Brought| {
            let hint = format!("Answer within {}, or they hold it against you", self.days_left(b));
            let town = b.matter.towns().first().copied().unwrap_or(self.county.seat());
            (town, Note { tone: Tone::Good, icon: Icon::Hall, text: format!("The council waits for you: {}", self.matter_says(b.matter).0), hint })
        };
        self.county.matters().iter().map(of).collect()
    }

    /// Whether the council has yet to hear a town that would leave.
    pub(super) fn hears_leaving(&self, town: usize) -> bool {
        self.county.matters().iter().any(|b| b.matter == Matter::Leave(town))
    }

    fn answers(&self, ui: &mut Ui, pen: Pen, m: Matter) -> Option<Answer> {
        let mut chosen = None;
        for a in m.answers() {
            let (name, icon) = self.answer_says(m, *a);
            let can_pay = self.county.outcome(m, *a).coins <= self.county.towns[self.county.seat()].treasury();
            let under = self.outcome_says(m, *a);
            let mut row = pen.bare_row(ui, 54.0);
            let wide = row.width();
            let button = |ui: &mut Ui| ui.add_enabled_ui(can_pay, |ui| plaque(ui, pen, icon, &name, &under, None, false)).inner;
            if row.put(0.0, vec2(wide, 48.0), button).on_disabled_hover_text("There is not enough in the treasury").clicked() {
                chosen = Some(*a);
            }
        }
        chosen
    }

    fn on_council_card(&self) -> Option<Brought> {
        self.county.matters().iter().find(|b| !self.court.away.contains(&b.matter)).copied()
    }

    /// Whether the card of the council or the crown is in the corner, before those of single towns.
    pub(super) fn shows_court(&self, ctx: &egui::Context) -> bool {
        let hidden = self.tool.is_some() || self.picked.is_some() || self.cards_wait() || self.settings || self.shows_ambitions();
        let covered = if is_phone(ctx) { self.open || self.shows_report() } else { self.over_land().is_some() || self.reads_council() };
        !hidden && !covered && (self.on_council_card().is_some() || self.offers_crown())
    }

    /// Whether a window has open what the card would say.
    fn reads_council(&self) -> bool {
        self.desk.away && self.county.crown().is_some() && self.desk.far.contains(&Page::Hall)
    }

    fn offers_crown(&self) -> bool {
        !self.court.not_now && self.county.can_be_crowned() && !self.capitals().is_empty()
    }

    fn capitals(&self) -> Vec<usize> {
        self.our_numbers().into_iter().filter(|k| self.county.can_be_capital(*k)).collect()
    }

    pub(super) fn court_card(&mut self, ctx: &egui::Context, pen: Pen) {
        if !self.shows_court(ctx) {
            return;
        }
        let room = ctx.content_rect().size();
        let mut pen = pen;
        pen.k = pen.k.max(((room.x - 20.0) / WIDE).min(room.y / 620.0).min(0.8));
        let Some(b) = self.on_council_card() else { return self.crown_card(ctx, pen) };
        let (title, text) = self.matter_says(b.matter);
        let (mut chosen, mut away) = (None, false);
        let (corner, gap) = beside(ctx, 26.0);
        card(ctx, pen, "council", corner, gap, WIDE, |ui| {
            heading(ui, pen, &format!("{} before the council", self.speaker(&b)), &title, pen.p.ink);
            pen.space(ui, 6.0);
            pen.words(ui, text, Face::Text, 18.0, pen.p.ink);
            pen.space(ui, 6.0);
            chosen = self.answers(ui, pen, b.matter);
            pen.words(ui, format!("They wait for {} more.", self.days_left(&b)), Face::Italic, 17.0, pen.p.dim);
            let mut row = pen.bare_row(ui, 40.0);
            let button = Button::new(pen.rich("Not now", Face::Text, 18.0));
            away = row.put(0.0, vec2(110.0, 34.0), button).on_hover_text("The page of the halls, for all towns, has it too").clicked();
            pen.space(ui, 10.0);
        });
        if let Some(a) = chosen {
            self.decide(b.matter, a);
        } else if away {
            self.court.away.push(b.matter);
        }
    }

    /// Where a crown is raised: what the kingdom is to be called, its colours and its capital.
    fn crown_card(&mut self, ctx: &egui::Context, pen: Pen) {
        let p = pen.p;
        let capitals = self.capitals();
        let seat = self.county.seat();
        let mut capital = self.court.capital.filter(|k| capitals.contains(k)).unwrap_or(if capitals.contains(&seat) { seat } else { capitals[0] });
        let mut name = self.court.name.clone().unwrap_or_else(|| self.plain_name(capital).to_string());
        let mut colours = self.court.colours;
        let (mut raise, mut away) = (false, false);
        let (corner, gap) = beside(ctx, 26.0);
        card(ctx, pen, "crown", corner, gap, WIDE, |ui| {
            heading(ui, pen, &format!("{} towns follow you", self.ours().count()), "Raise a crown", p.ink);
            pen.space(ui, 6.0);
            pen.words(ui, "Your confederation can become a kingdom. One border goes round all of it, for you to open, toll or close, and governors bring matters before a council.", Face::Text, 18.0, p.ink);
            pen.space(ui, 6.0);
            let mut row = pen.bare_row(ui, 42.0);
            let end = row.width();
            row.left(0.0, "Name", Face::Text, 18.0, p.ink);
            let field = egui::TextEdit::singleline(&mut name).char_limit(LONGEST_NAME).font(pen.font(Face::Bold, 18.0));
            if row.put(84.0, vec2(end - 84.0, 32.0), field).changed() {
                self.court.name = Some(name.clone());
            }
            let mut row = pen.bare_row(ui, 42.0);
            row.left(0.0, "Capital", Face::Text, 18.0, p.ink).on_hover_text("Its hall is the council house, and it never leaves you. Loyalty wears off with the way there");
            row.put(84.0, vec2(end - 84.0, 32.0), |ui: &mut Ui| {
                let choice = egui::ComboBox::from_id_salt("capital").width(ui.available_width()).selected_text(pen.rich(self.plain_name(capital), Face::Bold, 18.0));
                let choice = choice.show_ui(ui, |ui| {
                    for k in &capitals {
                        ui.selectable_value(&mut capital, *k, self.plain_name(*k));
                    }
                });
                choice.response
            });
            let mut row = pen.bare_row(ui, 42.0);
            row.left(0.0, "Colours", Face::Text, 18.0, p.ink);
            let step = (end - 84.0) / COLOURS.len() as f32;
            for (n, (called, colour)) in COLOURS.into_iter().enumerate() {
                let swatch = |ui: &mut Ui| {
                    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
                    let edge = if n == colours { Stroke::new(3.0 * pen.k, GOLD_LINE) } else { Stroke::new(1.0, p.line) };
                    ui.painter().rect(rect, 0.0, colour, edge, StrokeKind::Inside);
                    response
                };
                if row.put(84.0 + n as f32 * step, vec2(step - 5.0, 30.0), swatch).on_hover_text(called).clicked() {
                    colours = n;
                }
            }
            if capital != seat {
                pen.words(ui, format!("{} could leave you from then on, as any other town.", self.plain_name(seat)), Face::Italic, 17.0, p.dim);
            }
            pen.space(ui, 6.0);
            let mut row = pen.bare_row(ui, 40.0);
            let half = (end - 10.0) / 2.0;
            let button = |text: &str, face: Face| Button::new(pen.rich(text, face, 18.0));
            raise = row.put_if(!name.trim().is_empty(), 0.0, vec2(half, 34.0), button("Raise the crown", Face::Bold)).clicked();
            away = row.put(half + 10.0, vec2(half, 34.0), button("Not now", Face::Text)).on_hover_text("The page of the halls, for all towns, has it too").clicked();
            pen.space(ui, 12.0);
        });
        (self.court.capital, self.court.colours) = (Some(capital), colours);
        if raise && self.county.raise_crown(&name, colours as u8, capital).is_ok() {
            self.note_rank();
        }
        self.court.not_now |= away;
    }

    /// On the page of the halls of all towns. There is nothing of it before a crown could be raised.
    pub(super) fn realm(&mut self, ui: &mut Ui, pen: Pen) {
        let p = pen.p;
        if self.county.can_be_crowned() && !self.capitals().is_empty() {
            pen.band(ui, "A crown", Part::Hall);
            pen.words(ui, "You have towns enough for a kingdom.", Face::Text, 18.0, p.ink);
            let mut row = pen.bare_row(ui, 42.0);
            let button = Button::new(pen.rich("Raise a crown", Face::Bold, 18.0));
            if row.put(0.0, vec2(170.0, 34.0), button).clicked() {
                self.court.not_now = false;
                self.put_tool_away();
                // On a phone the page would lie over the card.
                self.open &= !is_phone(ui.ctx());
            }
            pen.space(ui, 6.0);
        }
        let Some(border) = self.county.crown().map(|c| c.border) else { return };
        pen.band(ui, "Before the council", Part::Hall);
        let mut decided = None;
        for b in self.county.matters().to_vec() {
            let (title, text) = self.matter_says(b.matter);
            pen.words(ui, title, Face::Bold, 19.0, p.ink);
            pen.words(ui, format!("{} {} waits for {} more.", text, self.speaker(&b), self.days_left(&b)), Face::Text, 17.0, p.ink);
            pen.space(ui, 4.0);
            if let Some(a) = self.answers(ui, pen, b.matter) {
                decided = Some((b.matter, a));
            }
            pen.space(ui, 6.0);
        }
        if !self.county.has_council() {
            pen.words(ui, "The council has no house: the capital needs a guild hall.", Face::Text, 17.0, p.tone(Tone::Poor));
        } else if self.county.matters().is_empty() {
            pen.words(ui, format!("Nothing waits. The council sits in {}, once a turn.", self.plain_name(self.county.seat())), Face::Italic, 17.0, p.dim);
        }
        pen.space(ui, 6.0);
        pen.band(ui, "The border of the kingdom", Part::Hall);
        let mut row = pen.bare_row(ui, 46.0);
        let each = (row.width() - 16.0) / 3.0;
        let mut to = border;
        for (n, b) in Border::ALL.into_iter().enumerate() {
            let (name, hint) = border_looks(b);
            let icon = [Icon::Connection, Icon::Coin, Icon::Sign][n];
            let button = |ui: &mut Ui| small_plaque(ui, pen, icon, name, b == border);
            if row.put(n as f32 * (each + 8.0), vec2(each, 38.0), button).on_hover_text(hint).clicked() {
                to = b;
            }
        }
        pen.words(ui, format!("{}.", border_looks(border).1), Face::Italic, 17.0, p.dim);
        pen.space(ui, 6.0);
        self.county.set_border(to);
        if let Some((m, a)) = decided {
            self.decide(m, a);
        }
    }

    /// Whose land is whose, for the renderer's borders, once there is more than one town and as seen
    /// from far off. The border of a kingdom is the one picked out, which draws it heavier.
    pub fn land(&mut self, world: &World, cell_m: f32) -> Option<(&GameState, Option<RegionId>)> {
        if self.county.rank() == Rank::Town || self.desk.view.is_none_or(|v| v.half_m <= FAR_M) {
            return None;
        }
        let at = |k: usize| {
            let hearth = self.villages[k].hearth;
            Some((k, smooth_parcel(world, cell_m, hearth.x as f32, hearth.y as f32)?))
        };
        let towns: Vec<(usize, ParcelId)> = (0..self.villages.len()).filter_map(at).collect();
        let is_kingdom = self.county.crown().is_some();
        let game = self.land_of(&towns, || parcels(world))?;
        Some((game, game.regions().next().map(|r| r.0).filter(|_| is_kingdom)))
    }

    /// The same, with the parcel of each village. In a confederation each town has its own; a
    /// kingdom's goes round all of them, with what lies between.
    fn land_of(&mut self, towns: &[(usize, ParcelId)], parcels: impl FnOnce() -> Parcels) -> Option<&GameState> {
        let colour = |c: Color32| [c.r(), c.g(), c.b()];
        let ours = towns.iter().filter(|(k, _)| self.county.is_players(*k));
        let want: Vec<Holding> = match self.realm_colour() {
            Some(c) => vec![(ours.map(|t| t.1).collect(), colour(c))],
            None => ours.map(|(k, at)| (vec![*at], colour(COLOURS[k % COLOURS.len()].1))).collect(),
        };
        if self.court.land.as_ref().is_none_or(|(was, _)| *was != want) {
            let parcels = self.court.land.take().map_or_else(parcels, |(_, g)| g.parcels().clone());
            let others: Vec<ParcelId> = towns.iter().filter(|(k, _)| !self.county.is_players(*k)).map(|t| t.1).collect();
            let game = draw_up(parcels, &want, &others, self.county.crown().is_some());
            self.court.land = Some((want, game));
        }
        self.court.land.as_ref().map(|(_, g)| g)
    }

    /// The colour of whoever holds a parcel, as last given to the renderer.
    pub(super) fn holds(&self, parcel: usize) -> Option<Color32> {
        let game = &self.court.land.as_ref()?.1;
        let [r, g, b] = game.region(game.owner(ParcelId(parcel as u32))?)?.colour.0;
        Some(Color32::from_rgb(r, g, b))
    }

    /// Whose borders the colours of the map stand for.
    pub(super) fn borders_told(&self) -> Vec<(Color32, String)> {
        match self.realm_colour() {
            Some(c) => vec![(c, self.realm_name())],
            None => self.our_numbers().into_iter().map(|k| (COLOURS[k % COLOURS.len()].1, self.plain_name(k).to_string())).collect(),
        }
    }
}

/// Gives each its parcels, and to a kingdom all land that has two of its parcels beside it and is
/// not one of the `others`.
fn draw_up(parcels: Parcels, all: &[Holding], others: &[ParcelId], between: bool) -> GameState {
    let mut game = GameState::new(parcels);
    for (own, colour) in all {
        let mut own = own.clone();
        if between {
            let beside = |p: ParcelId| own.iter().filter(|o| game.parcels().neighbours(**o).contains(&p)).count();
            let near = own.iter().flat_map(|o| game.parcels().neighbours(*o)).copied();
            let mut more: Vec<ParcelId> = near.filter(|p| beside(*p) > 1 && !own.contains(p) && !others.contains(p)).collect();
            more.sort_unstable();
            more.dedup();
            own.extend(more);
        }
        game.hold("", Colour(*colour), &own, PlayerId(0));
    }
    game
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of six parcels of land, all beside the next.
    fn row() -> Parcels {
        Parcels::new(vec![true; 6], (0..5).map(|k| (ParcelId(k), ParcelId(k + 1))))
    }

    #[test]
    fn land_follows_the_towns_and_the_crown() {
        let mut p = crate::town::tests::play_five();
        let towns: Vec<(usize, ParcelId)> = p.our_numbers().into_iter().enumerate().map(|(n, k)| (k, ParcelId(n as u32))).collect();
        assert_eq!(p.land_of(&towns, row).map(|g| g.regions().count()), Some(5));
        assert_ne!(p.holds(0), p.holds(1));
        p.county.raise_crown("Westmark", 3, towns[0].0).expect("towns enough");
        assert_eq!(p.land_of(&towns, row).map(|g| g.regions().count()), Some(1));
        assert_eq!((p.holds(0), p.holds(5)), (Some(COLOURS[3].1), None));
        assert!(p.county.let_go(towns[4].0));
        p.land_of(&towns, row);
        assert_eq!(p.holds(4), None, "it took its land along");
    }

    #[test]
    fn a_confederation_has_many_borders_and_a_kingdom_one() {
        let at = |k: &[u32]| k.iter().copied().map(ParcelId).collect::<Vec<_>>();
        let each = [(at(&[0]), [1, 1, 1]), (at(&[2]), [2, 2, 2])];
        let game = draw_up(row(), &each, &[], false);
        assert_eq!(game.regions().count(), 2);
        assert_eq!(game.owner(ParcelId(1)), None, "nobody's land lies between");
        let all = [(at(&[0, 2, 4]), [1, 1, 1])];
        let game = draw_up(row(), &all, &at(&[3]), true);
        assert_eq!(game.regions().count(), 1);
        let held: Vec<bool> = (0..6).map(|k| game.owner(ParcelId(k)).is_some()).collect();
        assert_eq!(held, [true, true, true, false, true, false], "but for a village of somebody else's");
    }
}
