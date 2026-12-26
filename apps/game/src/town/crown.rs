//! The crown, its council and its borders in the interface (`sim::town::crown` and
//! `sim::town::council`): what it takes to raise one, a card for each matter that waits, a
//! part of the page of the halls, and the land of each town for the renderer's borders.

use eframe::egui::{Button, Color32, Ui, vec2};
use sim::town::council::{Answer, Brought, HELD_DAYS, Heard as News, Matter};
use sim::town::crown::{Border, TOLL};
use sim::town::loyalty::Change;
use sim::town::region::HOME_DUES;
use sim::town::wishes::Wish;
use sim::{Colour, GameState, ParcelId, Parcels, PlayerId, RegionId};

use super::desk::is_phone;
use super::ledger::{Note, beside, card, heading, many, plaque};
use super::realm::Moment;
use super::*;
use crate::cdlod::borders::smooth_parcel;
use crate::regions::parcels;
use crate::style::{Icon, Part};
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
    pub(super) away: Vec<Matter>,
    /// The screen of the realm that is open, and since when it has been.
    pub(super) moment: Option<Moment>,
    pub(super) since: Option<f64>,
    /// The player knows that they could raise a crown.
    pub(super) crown_told: bool,
    /// What is being typed, until it is taken.
    pub(super) name: Option<String>,
    colours: Option<usize>,
    capital: Option<usize>,
    /// The player knows that there can be regions, and is looking at this one, by its capital.
    pub(super) regions_told: bool,
    pub(super) region: Option<usize>,
    /// The region that rose last, and its towns.
    pub(super) risen: Option<(String, Vec<usize>)>,
    /// What that did for the realm.
    pub(super) lost: Option<sim::town::region::Calling>,
    /// Who led it, if somebody did.
    pub(super) leader: Option<String>,
    pub(super) plans: super::works::Plans,
    /// Whose land each parcel is, as last given to the renderer.
    land: Option<(Vec<Holding>, GameState)>,
}

/// Parcels within one border, and its colour.
type Holding = (Vec<ParcelId>, [u8; 3]);

pub(super) fn border_choices() -> [(Border, Icon, &'static str, String); 3] {
    let icons = [Icon::Connection, Icon::Coin, Icon::Sign];
    std::array::from_fn(|n| {
        let (name, hint) = border_looks(Border::ALL[n]);
        (Border::ALL[n], icons[n], name, hint)
    })
}

fn border_looks(b: Border) -> (&'static str, String) {
    match b {
        Border::Open => ("Open", "Merchants from outside come and go as they like".into()),
        Border::Toll => ("Tolled", format!("You keep {}% of what outside merchants are paid, so they bring less. Villages that left you like you less for it", TOLL.get() / 10)),
        Border::Closed => ("Closed", "No merchant takes goods in or out. Villages that left you like you much less for it".into()),
    }
}

impl TownPlay {
    pub(super) fn plain_name(&self, town: usize) -> &str {
        self.villages[town].name.trim_end_matches(NEIGHBOUR)
    }

    /// What the player's towns together are called.
    pub(super) fn realm_name(&self) -> String {
        let rank = self.county.rank();
        let name = &self.county.charter().name;
        if rank == Rank::Town || name.is_empty() { format!("Your {}", rank_name(rank)) } else { name.clone() }
    }

    /// The colour that the player has chosen for all their towns, if they have.
    pub(super) fn realm_colour(&self) -> Option<Color32> {
        let chosen = self.county.charter().colours.filter(|_| self.county.rank() > Rank::Town);
        chosen.map(|c| COLOURS[usize::from(c) % COLOURS.len()].1)
    }

    /// The same, of a kingdom only: in a confederation each town has its own on the map.
    fn crowns_colour(&self) -> Option<Color32> {
        self.realm_colour().filter(|_| self.county.crown().is_some())
    }

    /// The parts of a kingdom, each with its colour: what the crown rules itself, and each region by
    /// its capital.
    fn lands(&self) -> Vec<(Option<usize>, Color32)> {
        let own = self.county.charter().colours.map_or(0, usize::from);
        let of = |n: usize| COLOURS[(own + n) % COLOURS.len()].1;
        let regions = self.county.regions().iter().zip(1..).map(|(r, n)| (Some(r.seat), of(n)));
        std::iter::once((None, of(0))).chain(regions).collect()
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
            Matter::Burden(town) => {
                let work = self.county.site().map_or_else(|| "a great work".into(), |s| super::hall::lower_first(&self.project_name(s.project)));
                (format!("{} carries too much", name(town)), format!("They have a heavy share of {work}, and ask for a fair one."))
            }
            Matter::Wish { seat, wish } => self.wish_brought(seat, wish),
            Matter::HomeRule(seat) => {
                let unrest = self.county.region(seat).map_or(0, |r| r.unrest.get() / 10);
                (format!("{} would rule itself", self.region_name(seat)), format!("Its unrest is at {unrest}%. At 100% it rises, and every town there that is not loyal leaves you at once."))
            }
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
            (Matter::Burden(_), Answer::Yes) => ("Give them a fair share".into(), Icon::Hammer),
            (Matter::Wish { wish, .. }, Answer::Yes) => match wish {
                Wish::Work(_) => ("Have it built".into(), Icon::Hammer),
                Wish::Title => ("Make them a warden".into(), Icon::Loyalty),
                Wish::Town(town) => (format!("Give them {}", name(town)), Icon::Sign),
            },
            (Matter::Wish { .. }, Answer::Pay) => ("Send a gift instead".into(), Icon::Coin),
            (Matter::HomeRule(_), Answer::Yes) => ("Let them rule themselves".into(), Icon::Loyalty),
            (Matter::HomeRule(_), Answer::Pay) => ("Give them coins".into(), Icon::Coin),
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
        if out.unrest != 0 {
            all.push(format!("unrest {}", signed(out.unrest)));
        }
        match (m, a) {
            (Matter::HomeRule(_), Answer::Yes) => all.push(format!("it pays {HOME_DUES}% of its dues")),
            (Matter::HomeRule(_), _) => {}
            (Matter::Wish { .. }, Answer::Pay) => all.push("they will ask again".into()),
            (Matter::Leave(_), Answer::Yes) => all.push("a village of its own again".into()),
            (Matter::Leave(_), _) => {
                all.push(format!("{HELD_DAYS} days"));
                all.extend(out.minds.first().map(|(_, by)| format!("all others {}", signed(*by))));
            }
            (Matter::Wish { wish: Wish::Title, .. }, Answer::Yes) => {
                all.extend(out.minds.first().map(|(k, by)| format!("{} {}", self.plain_name(*k), signed(*by))));
                all.extend(out.minds.get(1).map(|(_, by)| format!("the others {}", signed(*by))));
            }
            _ => all.extend(out.minds.iter().map(|(k, by)| format!("{} {}", self.plain_name(*k), signed(*by)))),
        }
        let bitter = out.grudges.iter().filter(|g| g.1 > 0);
        all.extend(bitter.map(|(who, _)| format!("{} bears a grudge", self.keepers_name(*who))));
        if all.is_empty() { "nobody minds".into() } else { all.join(", ") }
    }

    /// Who brings it.
    fn speaker(&self, b: &Brought) -> String {
        match b.by {
            Some(k) => format!("{} of {}", self.styled(k), self.plain_name(k)),
            None => "The council".into(),
        }
    }

    fn decide(&mut self, m: Matter, a: Answer) {
        let said = format!("The council: {}. You chose: {}", self.matter_says(m).0, super::hall::lower_first(&self.answer_says(m, a).0));
        if self.bid(Order::Answer { matter: m, answer: a }).is_err() {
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
            News::Settled(m, a) => {
                let said = format!("The council settled it: {}. {}", self.matter_says(m).0, self.answer_says(m, a).0);
                return self.tell(self.today(), said, Tone::Good);
            }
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

    /// Whether the card of the council is in the corner, before those of single towns.
    pub(super) fn shows_court(&self, ctx: &egui::Context) -> bool {
        let hidden = self.tool.is_some() || self.picked.is_some() || self.cards_wait() || self.settings || self.shows_ambitions();
        let covered = if is_phone(ctx) { self.open || self.shows_report() } else { self.over_land().is_some() || self.reads_council() };
        !hidden && !covered && self.on_council_card().is_some()
    }

    /// Whether a window has open what the card would say.
    fn reads_council(&self) -> bool {
        self.desk.away && self.county.crown().is_some() && self.desk.far.contains(&Page::Hall)
    }

    pub(super) fn offers_crown(&self) -> bool {
        self.county.can_be_crowned() && !self.capitals().is_empty()
    }

    pub(super) fn capitals(&self) -> Vec<usize> {
        self.our_numbers().into_iter().filter(|k| self.county.can_be_capital(*k)).collect()
    }

    pub(super) fn court_card(&mut self, ctx: &egui::Context, pen: Pen) {
        if !self.shows_court(ctx) {
            return;
        }
        let room = ctx.content_rect().size();
        let mut pen = pen;
        pen.k = pen.k.max(((room.x - 20.0) / WIDE).min(room.y / 620.0).min(0.8));
        let Some(b) = self.on_council_card() else { return };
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

    /// What the kingdom is to be called: like its capital, unless the player says otherwise.
    pub(super) fn crown_name(&self) -> String {
        let given = Some(&self.county.charter().name).filter(|n| !n.is_empty());
        self.court.name.clone().or(given.cloned()).unwrap_or_else(|| self.capital().map_or(String::new(), |k| self.plain_name(k).to_string()))
    }

    /// The capital there would be: the seat, unless the player has picked another.
    fn capital(&self) -> Option<usize> {
        let all = self.capitals();
        let seat = Some(self.county.seat());
        [self.court.capital, seat, all.first().copied()].into_iter().flatten().find(|k| all.contains(k))
    }

    /// What there is to choose before a crown is raised: a name, colours and a capital.
    pub(super) fn crown_page(&mut self, ui: &mut Ui, pen: Pen) {
        let p = pen.p;
        let (seat, capitals) = (self.county.seat(), self.capitals());
        let Some(mut capital) = self.capital() else { return };
        pen.words(ui, "Your confederation can become a kingdom. One border goes round all of it, for you to open, toll or close, and governors bring matters before a council.", Face::Text, 18.0, p.ink);
        pen.space(ui, 6.0);
        let mut name = self.crown_name();
        if super::realm::name_field(ui, pen, &mut name) {
            self.court.name = Some(name);
        }
        let mut row = pen.bare_row(ui, 42.0);
        let wide = row.width() - 84.0;
        row.left(0.0, "Capital", Face::Text, 18.0, p.ink).on_hover_text("Its hall is the council house, and it never leaves you. Loyalty wears off with the way there");
        row.put(84.0, vec2(wide, 32.0), |ui: &mut Ui| {
            let choice = egui::ComboBox::from_id_salt("capital").width(ui.available_width()).selected_text(pen.rich(self.plain_name(capital), Face::Bold, 18.0));
            let choice = choice.show_ui(ui, |ui| {
                for k in &capitals {
                    ui.selectable_value(&mut capital, *k, self.plain_name(*k));
                }
            });
            choice.response
        });
        self.court.capital = Some(capital);
        if let Some(n) = super::realm::swatches(ui, pen, Some(self.crown_colours())) {
            self.court.colours = Some(n);
        }
        if capital != seat {
            pen.words(ui, format!("{} could leave you from then on, as any other town.", self.plain_name(seat)), Face::Italic, 17.0, p.dim);
        }
    }

    fn crown_colours(&self) -> usize {
        self.court.colours.or(self.county.charter().colours.map(usize::from)).unwrap_or(0)
    }

    pub(super) fn wear_crown(&mut self) {
        let Some(capital) = self.capital() else { return };
        let (name, colours) = (self.crown_name(), self.crown_colours());
        if self.bid(Order::RaiseCrown { name, colours: colours as u8, capital }).is_ok() {
            self.note_rank();
        }
    }

    /// On the page of the halls of all towns.
    pub(super) fn realm(&mut self, ui: &mut Ui, pen: Pen) {
        let p = pen.p;
        pen.band(ui, "Of your realm", Part::Hall);
        if let Some(next) = self.next_rank_says() {
            pen.words(ui, format!("{next}."), Face::Text, 18.0, p.ink);
        }
        if self.offers_crown() {
            let mut row = pen.bare_row(ui, 42.0);
            let button = Button::new(pen.rich("Raise a crown", Face::Bold, 18.0));
            if row.put(0.0, vec2(170.0, 34.0), button).clicked() {
                self.show_moment(Moment::Crown);
            }
        }
        self.realm_button(ui, pen);
        self.works_button(ui, pen);
        self.laws_button(ui, pen);
        pen.space(ui, 6.0);
        if self.county.crown().is_none() {
            return;
        }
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
            pen.words(ui, format!("Nothing waits. The council sits in {}, once a {}.", self.plain_name(self.county.seat()), if self.is_by_turns() { "turn" } else { "season" }), Face::Italic, 17.0, p.dim);
        }
        pen.space(ui, 6.0);
        self.all_courtiers(ui, pen);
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
        let want: Vec<Holding> = match self.crowns_colour() {
            // What the crown rules itself comes first, as its border is drawn heavier.
            Some(_) => {
                let within = |seat: Option<usize>| ours.clone().filter(|(k, _)| self.county.region_of(*k).map(|r| r.seat) == seat).map(|t| t.1).collect();
                self.lands().into_iter().map(|(seat, c)| (within(seat), colour(c))).collect()
            }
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
        match self.crowns_colour() {
            Some(_) => {
                let name = |seat: Option<usize>| seat.map_or_else(|| self.realm_name(), |k| self.region_name(k));
                self.lands().into_iter().map(|(seat, c)| (c, name(seat))).collect()
            }
            None => self.our_numbers().into_iter().map(|k| (COLOURS[k % COLOURS.len()].1, self.plain_name(k).to_string())).collect(),
        }
    }
}

/// Gives each its parcels, and to a kingdom all land that has two of its parcels beside it and is
/// not one of the `others`.
fn draw_up(parcels: Parcels, all: &[Holding], others: &[ParcelId], between: bool) -> GameState {
    let mut game = GameState::new(parcels);
    for (n, (own, colour)) in all.iter().enumerate() {
        let mut own = own.clone();
        // What lies between two parts of a kingdom goes to the first.
        let taken = |p: &ParcelId| others.contains(p) || game.owner(*p).is_some() || all.iter().enumerate().any(|(k, (o, _))| k != n && o.contains(p));
        if between {
            let beside = |p: ParcelId| own.iter().filter(|o| game.parcels().neighbours(**o).contains(&p)).count();
            let near = own.iter().flat_map(|o| game.parcels().neighbours(*o)).copied();
            let mut more: Vec<ParcelId> = near.filter(|p| beside(*p) > 1 && !own.contains(p) && !taken(p)).collect();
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
