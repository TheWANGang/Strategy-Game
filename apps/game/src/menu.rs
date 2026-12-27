//! The main menu: what there is before a game, over a view of a world. Every game starts here, and
//! starts the same way: with a band of settlers (band.rs), alone or together with others who meet in
//! a lobby.

use eframe::egui::{self, Align2, Button, Ui, vec2};

use crate::app::GenRequest;
use crate::net::client::{Lobby, SEATS};
use crate::style::{Face, Look, Pen, Style, Tone};
use crate::town::{card, heading, look_rows, players};
use crate::world;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Main,
    New,
    Together,
    Settings,
}

/// What the player wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The game that is stored, or the one before it.
    GoOn,
    GoBack,
    /// A new game alone.
    New,
    /// A lobby for a new game with others.
    Open,
    /// In the lobby: all of them set out.
    SetOut,
    Ready(bool),
    Leave,
    /// Another world for that, as its page is opened.
    Another,
    /// To somebody's room, perhaps by way of another server.
    Join { room: String, signal: Option<String> },
    Tools,
    Quit,
}

#[derive(Default)]
pub struct Menu {
    pub page: Page,
    /// Where the others are, as typed.
    address: String,
    /// The size of the interface while its slider is held.
    dragged: Option<u32>,
}

/// What it is about.
pub struct About<'a> {
    pub game: Option<&'a str>,
    /// The game before that one, and whether it can be opened.
    pub before: Option<(&'a str, bool)>,
    pub request: &'a mut GenRequest,
    pub unknown: &'a mut bool,
    /// Why it did not work to join somebody.
    pub trouble: Option<&'a str>,
    pub look: &'a mut Look,
    /// What the player is called.
    pub name: &'a mut String,
    pub lobby: Option<Room<'a>>,
}

/// The lobby the player is in.
pub struct Room<'a> {
    pub name: &'a str,
    pub link: Option<&'a str>,
    /// As the host tells of it. None till the first word from there.
    pub lobby: Option<&'a Lobby>,
    /// Who of them the player is.
    pub me: &'a str,
    pub is_host: bool,
}

/// How wide it is, on a page of the usual size.
const WIDE: f32 = 420.0;

/// The room that a link leads to or that was typed, and the server if the link names one.
pub fn address(text: &str) -> Option<(String, Option<String>)> {
    let text = text.trim();
    let of = |name: &str| {
        let query = text.split_once('?')?.1.split('#').next()?;
        query.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name)).map(|(_, v)| plain(v))
    };
    let room = if text.contains(['?', '/']) { of("room")? } else { text.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-") };
    let signal = of("signal").filter(|s| s.starts_with("wss://") || s.starts_with("ws://"));
    (!room.is_empty()).then_some((room, signal))
}

/// Without the `%2F`s of a link.
fn plain(text: &str) -> String {
    let mut out = Vec::new();
    let mut left = text.as_bytes();
    while let [first, rest @ ..] = left {
        let code = rest.get(..2).filter(|_| *first == b'%').and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(code.unwrap_or(*first));
        left = if code.is_some() { &rest[2..] } else { rest };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A button across the page, with a line under it.
fn entry(ui: &mut Ui, pen: Pen, on: bool, name: &str, under: &str) -> bool {
    let mut row = pen.bare_row(ui, 50.0);
    let wide = row.width();
    let clicked = row.put_if(on, 0.0, vec2(wide, 44.0), Button::new(pen.rich(name, Face::Bold, 21.0))).clicked();
    if !under.is_empty() {
        pen.words(ui, under, Face::Italic, 16.0, pen.p.dim);
    }
    pen.space(ui, 8.0);
    clicked
}

/// Two buttons beside each other: whether each was clicked.
fn pair(ui: &mut Ui, pen: Pen, names: [&str; 2]) -> [bool; 2] {
    let mut row = pen.bare_row(ui, 42.0);
    let half = (row.width() - 10.0) / 2.0;
    let mut k = 0.0;
    names.map(|name| {
        let at = k * (half + 10.0);
        k += 1.0;
        !name.is_empty() && row.put(at, vec2(half, 36.0), Button::new(pen.rich(name, Face::Text, 18.0))).clicked()
    })
}

impl Menu {
    pub fn show(&mut self, ctx: &egui::Context, style: &Style, about: About) -> Option<Ask> {
        style.put_on(ctx, *about.look, crate::style::Dress::Plain);
        let room = ctx.content_rect().size();
        let k = crate::style::scale(ctx, *about.look).min((room.x - 24.0) / WIDE).min(room.y / 640.0).max(0.5);
        let pen = style.pen(k);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.page = Page::Main;
        }
        let mut ask = None;
        let title = match self.page {
            _ if about.lobby.is_some() => "The lobby",
            Page::Main => "Strategy Game",
            Page::New => "A new game",
            Page::Together => "Play together",
            Page::Settings => "Settings",
        };
        let small = room.x < 800.0;
        let (corner, gap) = if small { (Align2::CENTER_CENTER, vec2(0.0, 0.0)) } else { (Align2::LEFT_CENTER, vec2(70.0, 0.0)) };
        card(ctx, pen, "main menu", corner, gap, WIDE, |ui| {
            heading(ui, pen, "", title, pen.p.ink);
            pen.space(ui, 14.0);
            match self.page {
                _ if about.lobby.is_some() => ask = lobby(ui, pen, about),
                Page::Main => ask = self.main(ui, pen, &about),
                Page::New => ask = self.new_game(ui, pen, about),
                Page::Together => ask = self.play_together(ui, pen, about),
                Page::Settings => {
                    look_rows(ui, pen, about.look, &mut self.dragged);
                    pen.space(ui, 14.0);
                    if pair(ui, pen, ["Back", ""])[0] {
                        self.page = Page::Main;
                    }
                }
            }
            pen.space(ui, 14.0);
        });
        ask
    }

    fn main(&mut self, ui: &mut Ui, pen: Pen, about: &About) -> Option<Ask> {
        let mut ask = None;
        if let Some(game) = about.game
            && entry(ui, pen, true, "Continue", &format!("{}{}", game[..1].to_uppercase(), &game[1..]))
        {
            ask = Some(Ask::GoOn);
        }
        if entry(ui, pen, true, "New game", "Lead a band of settlers, and choose where to stay") {
            self.page = Page::New;
            ask = Some(Ask::Another);
        }
        if entry(ui, pen, true, "Play together", &format!("Up to {SEATS} bands in one world, each on their own computer")) {
            self.page = Page::Together;
        }
        if entry(ui, pen, true, "Settings", "") {
            self.page = Page::Settings;
        }
        if let Some((before, opens)) = about.before {
            let mut row = pen.bare_row(ui, 42.0);
            let wide = row.width();
            let at = row.put_if(opens, 0.0, vec2(wide, 36.0), Button::new(pen.rich(format!("The game before: {before}"), Face::Text, 17.0)).truncate());
            if at.on_disabled_hover_text("It is kept, but this version cannot open it").clicked() {
                ask = Some(Ask::GoBack);
            }
        }
        let quit = if cfg!(target_arch = "wasm32") { "" } else { "Quit" };
        match pair(ui, pen, ["World tools", quit]) {
            [true, _] => ask = Some(Ask::Tools),
            [_, true] => ask = Some(Ask::Quit),
            _ => {}
        }
        ask
    }

    fn new_game(&mut self, ui: &mut Ui, pen: Pen, about: About) -> Option<Ask> {
        let p = pen.p;
        let another = world_rows(ui, pen, about.request, about.unknown);
        if let Some(game) = about.game {
            pen.words(ui, format!("Your game now ({game}) becomes the game before, if it is worth keeping."), Face::Italic, 16.0, p.dim);
            pen.space(ui, 6.0);
        }
        // A second click in the same place changes nothing.
        match pair(ui, pen, ["Back", "Set out"]) {
            [true, _] => {
                self.page = Page::Main;
                None
            }
            [_, true] => Some(Ask::New),
            _ => another.then_some(Ask::Another),
        }
    }

    fn play_together(&mut self, ui: &mut Ui, pen: Pen, about: About) -> Option<Ask> {
        let p = pen.p;
        let mut ask = None;
        if let Some(why) = about.trouble {
            pen.words(ui, format!("{why}."), Face::Bold, 18.0, p.tone(Tone::Poor));
            pen.space(ui, 8.0);
        }
        pen.words(ui, format!("Up to {SEATS} of you in one world from the start, each with a band of settlers and a place of their own. Settle, and trade with each other."), Face::Text, 18.0, p.ink);
        pen.space(ui, 10.0);
        name_row(ui, pen, about.name);
        pen.space(ui, 12.0);
        if entry(ui, pen, true, "Open a lobby", "The others join by a link that you send") {
            ask = Some(Ask::Open);
        }
        pen.words(ui, "Or join one, by its link or name:", Face::Text, 18.0, p.ink);
        pen.space(ui, 4.0);
        let mut row = pen.bare_row(ui, 42.0);
        let end = row.width();
        let to = address(&self.address);
        let field = row.put(0.0, vec2(end - 100.0, 34.0), egui::TextEdit::singleline(&mut self.address).font(pen.font(Face::Text, 18.0)).hint_text(pen.rich("amber-birch-123", Face::Text, 18.0)));
        let entered = field.lost_focus() && ui_enter(&field);
        let clicked = row.put_if(to.is_some(), end - 90.0, vec2(90.0, 34.0), Button::new(pen.rich("Join", Face::Bold, 18.0))).clicked();
        if let Some((room, signal)) = to.filter(|_| entered || clicked) {
            ask = Some(Ask::Join { room, signal });
        }
        if let Some(game) = about.game {
            pen.words(ui, format!("To play on with {game}, press Continue. Others can be let in there too, and who has played along before comes back to what is theirs."), Face::Italic, 16.0, p.dim);
        }
        pen.space(ui, 10.0);
        if pair(ui, pen, ["Back", ""])[0] {
            self.page = Page::Main;
        }
        ask
    }
}

/// What the player is called. It is made tidy once they have typed it.
fn name_row(ui: &mut Ui, pen: Pen, name: &mut String) {
    let mut row = pen.bare_row(ui, 42.0);
    let end = row.width();
    row.left(0.0, "Your name", Face::Text, 19.0, pen.p.ink);
    row.put(110.0, vec2(end - 110.0, 34.0), egui::TextEdit::singleline(name).id_salt("player's name").font(pen.font(Face::Text, 18.0)).char_limit(16));
}

/// Who is there, the world they set out in, and when.
fn lobby(ui: &mut Ui, pen: Pen, about: About) -> Option<Ask> {
    let p = pen.p;
    let mut ask = None;
    let room = about.lobby?;
    if let Some(why) = about.trouble {
        pen.words(ui, format!("{why}."), Face::Bold, 18.0, p.tone(Tone::Poor));
        pen.space(ui, 6.0);
    }
    let mut row = pen.bare_row(ui, 40.0);
    let end = row.width();
    row.left(0.0, room.name, Face::Bold, 21.0, p.ink).on_hover_text("The name of the lobby, by which others can join");
    let (copies, what) = room.link.map_or(("Copy name", room.name), |link| ("Copy link", link));
    if row.put(end - 130.0, vec2(130.0, 32.0), Button::new(pen.rich(copies, Face::Text, 17.0))).on_hover_text(what).clicked() {
        row.ui.ctx().copy_text(what.into());
    }
    pen.space(ui, 6.0);
    name_row(ui, pen, about.name);
    pen.space(ui, 6.0);
    let Some(lobby) = room.lobby else {
        pen.words(ui, "One moment…", Face::Italic, 17.0, p.dim);
        pen.space(ui, 10.0);
        return pair(ui, pen, ["Leave", ""])[0].then_some(Ask::Leave);
    };
    players::seated(ui, pen, &lobby.players, room.me);
    let free = SEATS.saturating_sub(lobby.players.len());
    pen.words(ui, if free == 0 { "The lobby is full.".to_string() } else { format!("Room for {free} more. Others can still join once you have set out.") }, Face::Italic, 16.0, p.dim);
    pen.space(ui, 8.0);
    if room.is_host {
        if world_rows(ui, pen, about.request, about.unknown) {
            ask = Some(Ask::Another);
        }
    } else {
        let world = &lobby.world;
        let land = world::ROOMS.get(world.size).copied().unwrap_or_default();
        pen.words(ui, format!("{}, {} land, number {}{}", capital(&world.preset), land.to_lowercase(), world.seed, if lobby.unknown { ". Nobody knows the land yet" } else { "" }), Face::Text, 18.0, p.ink);
        pen.space(ui, 6.0);
    }
    pen.words(ui, "Each starts on their own land, a few days' walk from the others.", Face::Italic, 16.0, p.dim);
    if let Some(game) = about.game {
        pen.words(ui, format!("Your game now ({game}) becomes the game before, if it is worth keeping."), Face::Italic, 16.0, p.dim);
    }
    pen.space(ui, 8.0);
    let ready = lobby.players.iter().find(|s| s.id == room.me).is_some_and(|s| s.ready);
    let does = match (room.is_host, ready) {
        (true, _) => "Set out",
        (_, true) => "Not ready",
        (_, false) => "Ready",
    };
    let waits = lobby.players.iter().filter(|s| !s.ready).count();
    if room.is_host && waits > 0 {
        pen.words(ui, format!("{} not ready yet. You can set out all the same.", if waits == 1 { "One is".into() } else { format!("{waits} are") }), Face::Text, 17.0, p.tone(Tone::Fair));
        pen.space(ui, 4.0);
    }
    match pair(ui, pen, ["Leave", does]) {
        [true, _] => Some(Ask::Leave),
        [_, true] if room.is_host => Some(Ask::SetOut),
        [_, true] => Some(Ask::Ready(!ready)),
        _ => ask,
    }
}

/// The choice of a world. True if the player wants just any other.
fn world_rows(ui: &mut Ui, pen: Pen, request: &mut GenRequest, unknown: &mut bool) -> bool {
    let (p, k) = (pen.p, pen.k);
    let choice = |ui: &mut Ui, name: &str, id: &str, now: &mut usize, all: &[&str]| {
        let mut row = pen.row(ui, 44.0);
        let end = row.width();
        row.left(0.0, name, Face::Text, 19.0, p.ink);
        row.put(110.0, vec2(end - 110.0, 30.0), |ui: &mut Ui| {
            let shown = pen.rich(capital(all[*now]), Face::Text, 18.0);
            let choice = egui::ComboBox::from_id_salt(id).width(ui.available_width()).selected_text(shown);
            choice
                .show_ui(ui, |ui| {
                    for (i, name) in all.iter().enumerate() {
                        ui.selectable_value(now, i, capital(name));
                    }
                })
                .response
        });
    };
    choice(ui, "World", "new world", &mut request.preset, &world::PRESETS);
    choice(ui, "Land", "new land", &mut request.size, &world::ROOMS);
    let mut row = pen.row(ui, 44.0);
    let end = row.width();
    row.left(0.0, "Number", Face::Text, 19.0, p.ink).on_hover_text("The same number gives the same world again");
    row.put(110.0, vec2(end - 210.0, 30.0), |ui: &mut Ui| {
        ui.spacing_mut().interact_size = ui.available_size();
        ui.style_mut().override_font_id = Some(pen.font(Face::Text, 18.0));
        ui.add(egui::DragValue::new(&mut request.seed).speed(1).custom_formatter(|n, _| format!("{n:.0}")))
    });
    let mut another = false;
    if row.put(end - 90.0, vec2(90.0, 30.0), Button::new(pen.rich("Another", Face::Text, 17.0))).clicked() {
        another = true;
    }
    pen.space(ui, 6.0);
    let mut row = pen.bare_row(ui, 34.0 * k.min(1.0));
    let wide = row.width();
    row.put(0.0, vec2(wide, 30.0), |ui: &mut Ui| ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.checkbox(unknown, pen.rich("Nobody knows the land yet", Face::Text, 18.0))).inner)
        .on_hover_text("You see only what your people have seen. Later, scouts find the rest");
    pen.space(ui, 6.0);
    another
}

fn ui_enter(field: &egui::Response) -> bool {
    field.ctx.input(|i| i.key_pressed(egui::Key::Enter))
}

fn capital(name: &str) -> String {
    let mut all = name.replace(['_', '-'], " ");
    if let Some(first) = all.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    all
}

/// A small window in the middle of the screen while something takes its time. True if the player no
/// longer wants it.
pub fn waiting(ctx: &egui::Context, style: &Style, look: Look, title: &str, text: &str, can_stop: bool) -> bool {
    let pen = style.pen(crate::style::scale(ctx, look));
    let mut stop = false;
    card(ctx, pen, "waiting", Align2::CENTER_CENTER, vec2(0.0, 0.0), 380.0, |ui| {
        heading(ui, pen, "", title, pen.p.ink);
        pen.space(ui, 12.0);
        pen.words(ui, text, Face::Text, 18.0, pen.p.ink);
        pen.space(ui, 12.0);
        if can_stop {
            stop = pair(ui, pen, ["Back to the menu", ""])[0];
            pen.space(ui, 10.0);
        }
    });
    stop
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_is_found_in_a_link_and_in_what_a_friend_reads_out() {
        let link = "https://example.org/game/main/?signal=wss%3A%2F%2Fserver.example&room=amber-birch-12";
        assert_eq!(address(link), Some(("amber-birch-12".into(), Some("wss://server.example".into()))));
        assert_eq!(address("  Amber birch 12 "), Some(("amber-birch-12".into(), None)));
        assert_eq!(address("https://example.org/?room=x&signal=javascript%3A1"), Some(("x".into(), None)));
        assert_eq!((address(""), address("https://example.org/"), address("https://example.org/?room=")), (None, None, None));
        assert_eq!(plain("100%"), "100%");
    }

    /// The menu in a window, clicked by what is written on it.
    struct Desk {
        ctx: egui::Context,
        style: Style,
        look: Look,
        menu: Menu,
        request: GenRequest,
        unknown: bool,
        game: Option<&'static str>,
        name: String,
        lobby: Option<(Lobby, bool)>,
    }

    impl Desk {
        fn new(game: Option<&'static str>) -> Self {
            let ctx = egui::Context::default();
            let look = Look::default();
            let style = Style::new(&ctx, look);
            Self { ctx, style, look, menu: Menu::default(), request: GenRequest::first(), unknown: false, game, name: "Ben".into(), lobby: None }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> (Option<Ask>, Vec<(String, egui::Pos2)>) {
            let input = egui::RawInput { events, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1_400.0, 900.0))), ..Default::default() };
            let mut ask = None;
            let ctx = self.ctx.clone();
            let out = ctx.run_ui(input, |ui| {
                let about = About { game: self.game, before: None, request: &mut self.request, unknown: &mut self.unknown, trouble: None, look: &mut self.look, name: &mut self.name, lobby: self.lobby.as_ref().map(|(l, is_host)| Room { name: "amber-birch-1", link: None, lobby: Some(l), me: if *is_host { "a" } else { "b" }, is_host: *is_host }) };
                ask = self.menu.show(ui.ctx(), &self.style, about);
            });
            (ask, crate::town::tests::words(out))
        }

        fn click(&mut self, what: &str) -> Option<Ask> {
            self.frame(Vec::new());
            let all = self.frame(Vec::new()).1;
            let at = all.iter().find(|t| t.0 == what).unwrap_or_else(|| panic!("{what} in {all:?}")).1;
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]).0
        }
    }

    #[test]
    fn every_new_game_begins_with_a_band_alone_or_together() {
        let mut desk = Desk::new(None);
        desk.frame(Vec::new());
        assert!(!desk.frame(Vec::new()).1.iter().any(|t| t.0 == "Continue"), "there is none to go on with");
        assert_eq!(desk.click("New game"), Some(Ask::Another));
        assert_eq!(desk.click("Set out"), Some(Ask::New));
        desk.click("Back");
        desk.click("Play together");
        assert_eq!(desk.click("Open a lobby"), Some(Ask::Open));
        desk.menu.address = "Amber birch 12".into();
        assert_eq!(desk.click("Join"), Some(Ask::Join { room: "amber-birch-12".into(), signal: None }));
    }

    #[test]
    fn the_host_says_when_and_the_others_whether_they_are_ready() {
        let seat = |id: &str, name: &str, seat, ready| crate::net::client::Seated { id: id.into(), name: name.into(), seat, ready };
        let world = crate::net::client::WorldSpec { preset: "continents".into(), seed: 7, size: 1, players: 4, shape: world::Shape::default() };
        let lobby = Lobby { players: vec![seat("a", "Ben", 0, true), seat("b", "Sam", 1, false), seat("c", "Iulia", 2, true)], world, unknown: false };
        let mut desk = Desk::new(None);
        desk.lobby = Some((lobby.clone(), true));
        desk.frame(Vec::new());
        let says: Vec<String> = desk.frame(Vec::new()).1.into_iter().map(|t| t.0).collect();
        for what in ["Ben (you)", "Sam", "Iulia", "not ready yet", "amber-birch-1"] {
            assert!(says.iter().any(|t| t == what), "{what} in {says:?}");
        }
        assert_eq!(desk.click("Set out"), Some(Ask::SetOut));
        assert_eq!(desk.click("Leave"), Some(Ask::Leave));
        desk.lobby = Some((lobby, false));
        desk.frame(Vec::new());
        assert!(!desk.frame(Vec::new()).1.iter().any(|t| t.0 == "Set out" || t.0 == "Another"), "that is the host's");
        assert_eq!(desk.click("Ready"), Some(Ask::Ready(true)));
    }

    #[test]
    fn the_game_there_is_comes_first() {
        let mut desk = Desk::new(Some("a band, day 3 of spring"));
        desk.frame(Vec::new());
        let all = desk.frame(Vec::new()).1;
        assert!(all.iter().any(|t| t.0.starts_with("A band, day 3")), "{all:?}");
        assert_eq!(desk.click("Continue"), Some(Ask::GoOn));
        assert_eq!(desk.click("World tools"), Some(Ask::Tools));
    }
}
