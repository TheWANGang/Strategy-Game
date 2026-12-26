//! How the game's interface looks: `Dress` is the style of a town's people, each with its colours,
//! papers and trims, and `Look` is what the player chose. With the typefaces and the icons. `Pen`
//! draws with them.

use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};
use sim::ambition::Suit;
use sim::town::Job;

use crate::climate::Climate;
use crate::town::Tempo;

/// The style that a people gives to everything about their town. To add one: put it in `ALL`, and
/// say its colours in `palette`, its paper in `grain` and its trim in `trim`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dress {
    /// Of no town.
    #[default]
    Plain,
    Oceanic,
    Fjord,
    Continental,
    Boreal,
    Mediterranean,
    SemiArid,
    Subtropical,
    Subarctic,
}

/// PLACEHOLDER: a town has no culture yet, so its people dress for the climate.
impl From<Climate> for Dress {
    fn from(c: Climate) -> Self {
        match c {
            Climate::Oceanic => Self::Oceanic,
            Climate::Fjord => Self::Fjord,
            Climate::Continental => Self::Continental,
            Climate::Boreal => Self::Boreal,
            Climate::Mediterranean => Self::Mediterranean,
            Climate::SemiArid => Self::SemiArid,
            Climate::Subtropical => Self::Subtropical,
            Climate::Subarctic => Self::Subarctic,
        }
    }
}

impl Dress {
    pub const ALL: [Self; 9] = [
        Self::Plain,
        Self::Oceanic,
        Self::Fjord,
        Self::Continental,
        Self::Boreal,
        Self::Mediterranean,
        Self::SemiArid,
        Self::Subtropical,
        Self::Subarctic,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Plain => "Plain",
            Self::Oceanic => "Oceanic",
            Self::Fjord => "Fjord",
            Self::Continental => "Continental",
            Self::Boreal => "Boreal",
            Self::Mediterranean => "Mediterranean",
            Self::SemiArid => "Semi-arid",
            Self::Subtropical => "Subtropical",
            Self::Subarctic => "Subarctic",
        }
    }

    pub fn palette(self) -> &'static Palette {
        const PLAIN: Palette = Palette::of([0x57525c, 0x3b3740], [0xebe5d8, 0xddd5c4, 0xc2b8a3], 0x4a4540, [0x5a554f, 0x6b665f, 0x7d776f]);
        const OCEANIC: Palette = Palette::of([0x4b7338, 0x375429], [0xdfe2c6, 0xced3b4, 0xb2b996], 0x5f6b47, [0x565c4c, 0x666e5b, 0x77806a]);
        const FJORD: Palette = Palette::of([0x2b6b70, 0x1f4e52], [0xdbd0bb, 0xcec2ad, 0xb7aa94], 0x5f5344, [0x605444, 0x726452, 0x85745f]);
        const CONTINENTAL: Palette = Palette::of([0x9a5228, 0x703c1d], [0xefca92, 0xe4bc83, 0xd0a368], 0x6e4022, [0x6c452a, 0x815332, 0x96603a]);
        const BOREAL: Palette = Palette::of([0x735a6c, 0x54424f], [0xece8e8, 0xdedadb, 0xc7c2c6], 0x55433a, [0x58463b, 0x695347, 0x7a6152]);
        // The mockup's olive (#7d8236) is too light to read small letters on.
        const MEDITERRANEAN: Palette = Palette::of([0x6b702c, 0x4d5120], [0xf3eee0, 0xe6e0d0, 0xd0c8b4], 0x8b8168, [0x756f5f, 0x8c8472, 0xa39a84]);
        const SEMI_ARID: Palette = Palette::of([0xa44c35, 0x7d3024], [0xf2e0b9, 0xecd7ab, 0xd8bd8c], 0x7a4833, [0xb07c4e, 0xc99a66, 0xdcb380]);
        const SUBTROPICAL: Palette = Palette::of([0x27704f, 0x1c523a], [0xe6e09c, 0xd7d38d, 0xbebc72], 0x5d6a30, [0x5b6032, 0x6d733c, 0x7f8646]);
        const SUBARCTIC: Palette = Palette::of([0x3d6691, 0x2d4a6a], [0xdcdfde, 0xccd0d1, 0xb1b7ba], 0x59616b, [0x53595f, 0x636a72, 0x737b84]);
        match self {
            Self::Plain => &PLAIN,
            Self::Oceanic => &OCEANIC,
            Self::Fjord => &FJORD,
            Self::Continental => &CONTINENTAL,
            Self::Boreal => &BOREAL,
            Self::Mediterranean => &MEDITERRANEAN,
            Self::SemiArid => &SEMI_ARID,
            Self::Subtropical => &SUBTROPICAL,
            Self::Subarctic => &SUBARCTIC,
        }
    }

    /// What the paper is like: how far its marks run across and down (pixels), and how much of it
    /// they cover.
    const fn grain(self) -> (usize, usize, f32) {
        match self {
            // Limewash and felt.
            Self::Plain | Self::Oceanic | Self::Mediterranean | Self::Subarctic => (8, 4, 0.36),
            // Boards.
            Self::Fjord | Self::Continental | Self::Boreal => (32, 2, 0.46),
            // Sand.
            Self::SemiArid => (2, 1, 0.3),
            // Bamboo.
            Self::Subtropical => (2, 32, 0.42),
        }
    }

    /// The pattern of the edging, which goes on for ever: `#` is light.
    const fn trim(self) -> [&'static str; HEM] {
        match self {
            Self::Plain => ["........", "..##....", ".####...", "..##....", "........"],
            Self::Oceanic => ["........", "####....", "####....", "....####", "....####"],
            Self::Fjord => ["..............", "############..", "############..", "############..", "############.."],
            Self::Continental => ["..............", "....######....", "..####..####..", "###......###..", "##........##.."],
            Self::Boreal => ["........", "..##....", "######..", ".##..##.", "...####."],
            Self::Mediterranean => ["..............", "......######..", "......##..##..", "......##......", "########......"],
            Self::SemiArid => ["........", "...##...", "..####..", ".######.", "########"],
            Self::Subtropical => ["..............", "......###.....", "....######....", ".#########....", "##############"],
            Self::Subarctic => ["..............", "......##......", "....######....", "..##########..", "##############"],
        }
    }
}

/// What the player chose under Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// How large the interface is, in percent of what suits the window. None until it is chosen.
    pub size: Option<u32>,
    /// This instead of the town's own, to try it out. It is not kept.
    pub dress: Option<Dress>,
    /// How time passes.
    pub tempo: Tempo,
}

impl Look {
    const KEY: &str = "look";
    pub const SIZES: std::ops::RangeInclusive<u32> = 50..=200;
    /// On a computer, and on a phone, where all is small already.
    const USUAL: [u32; 2] = [90, 100];

    /// The size in percent.
    pub fn percent(self, ctx: &egui::Context) -> u32 {
        let phone = ctx.content_rect().width() < NARROW;
        self.size.unwrap_or(Self::USUAL[usize::from(phone)])
    }

    pub fn load(from: Option<&dyn eframe::Storage>) -> Self {
        from.and_then(|s| s.get_string(Self::KEY)).map_or_else(Self::default, |s| Self::parse(&s))
    }

    pub fn save(self, to: &mut dyn eframe::Storage) {
        to.set_string(Self::KEY, self.text());
        to.flush();
    }

    fn text(self) -> String {
        let size = self.size.map_or_else(String::new, |n| format!("size {n}\n"));
        format!("{size}pace {}", self.tempo.name())
    }

    fn parse(s: &str) -> Self {
        let of = |key: &str| s.lines().find_map(|l| l.strip_prefix(key));
        let size = of("size ").and_then(|n| n.parse().ok()).filter(|n| Self::SIZES.contains(n));
        // This used to be written as "time" also when nobody had chosen it, and turns of a season
        // were the rule then.
        let tempo = of("pace ").or_else(|| of("time ").filter(|t| *t != "Standard"));
        Self { size, dress: None, tempo: tempo.and_then(Tempo::named).unwrap_or_default() }
    }
}

/// What a line of text has to say, which decides its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tone {
    Plain,
    Good,
    Fair,
    Poor,
    Trade,
}

/// The parts of the ledger, each of which has a dye of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    People,
    Goods,
    Work,
    Building,
    Merchants,
    Hall,
    Chronicle,
}

/// Something with text on it.
#[derive(Clone, Copy, Debug)]
pub struct Cloth {
    pub fill: Color32,
    pub text: Color32,
}

#[derive(Clone, Copy, Debug)]
pub struct Dye {
    pub tab: Cloth,
    pub band: Cloth,
    /// Above and below the band.
    pub edge: Color32,
}

#[derive(Debug)]
pub struct Palette {
    pub page: Color32,
    /// The marks on the page.
    shade: Color32,
    pub ink: Color32,
    pub dim: Color32,
    /// Between the rows of a table.
    pub rule: Color32,
    /// Round pages and tabs, and how wide it is.
    pub line: Color32,
    pub width: f32,
    /// The wood of a frame, between its two lines.
    pub frame: Color32,
    good: Color32,
    fair: Color32,
    poor: Color32,
    trade: Color32,
    pub banner: Cloth,
    /// The hem of a banner, and what is pressed in.
    pub hem: Cloth,
    /// The back of a shelf, where light falls on it, and its board.
    shelf: [Color32; 3],
    pub button: Color32,
    pub button_edge: Color32,
    /// What is switched on.
    pub chosen: Cloth,
    pub note: Cloth,
    pub urgent: Cloth,
    /// Plots that can be built on: at rest, and under the pointer.
    pub plot: Color32,
    pub plot_hot: Color32,
    pub plot_line: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn cloth(fill: u32, text: u32) -> Cloth {
    Cloth { fill: rgb(fill), text: rgb(text) }
}

/// The head of a card, the same in every look.
pub const fn suit(s: Suit) -> Cloth {
    match s {
        Suit::Hearth => cloth(0x9c2a25, 0xffffff),
        Suit::Town => cloth(0x235480, 0xffffff),
        Suit::Realm => cloth(0x365f2b, 0xffffff),
    }
}

/// Lettering on coloured cloth, and the stitches in it.
pub const THREAD: Color32 = rgb(0xfff3e0);
/// Along a hem, and round what is chosen.
pub const GOLD_LINE: Color32 = rgb(0xdba643);
/// Under a frame's shadow.
const DARKEST: Color32 = rgb(0x1c0f0a);
/// The cards look the same in every look: paper, and lettering in ink and paler ink.
pub const PAPER: Cloth = cloth(0xfffaf0, 0x2a2436);
pub const PALE_INK: Color32 = rgb(0x5c5048);
pub const GILT: Cloth = cloth(0xe0b54a, 0x2a2436);


impl Palette {
    /// `head` is the cloth and its darker hem; `page` the paper, its marks and its rules; `shelf`
    /// its back, where light falls on it, and its board.
    const fn of(head: [u32; 2], page: [u32; 3], frame: u32, shelf: [u32; 3]) -> Self {
        Self {
            page: rgb(page[0]),
            shade: rgb(page[1]),
            ink: rgb(0x33201b),
            dim: rgb(0x574634),
            rule: rgb(page[2]),
            line: rgb(0x33201b),
            width: 2.0,
            frame: rgb(frame),
            good: rgb(0x24512c),
            fair: rgb(0x6b3f00),
            poor: rgb(0x8a1c12),
            trade: rgb(0x1f4a70),
            banner: Cloth { fill: rgb(head[0]), text: THREAD },
            hem: Cloth { fill: rgb(head[1]), text: THREAD },
            shelf: [rgb(shelf[0]), rgb(shelf[1]), rgb(shelf[2])],
            button: rgb(0xfaf6ea),
            button_edge: rgb(frame),
            chosen: Cloth { fill: rgb(head[1]), text: THREAD },
            note: cloth(0xf8dc94, 0x33201b),
            urgent: cloth(0xb3261b, 0xffffff),
            plot: Color32::from_rgba_premultiplied(69, 67, 61, 71),
            plot_hot: Color32::from_rgba_premultiplied(152, 147, 136, 158),
            plot_line: THREAD,
        }
    }

    pub fn tone(&self, t: Tone) -> Color32 {
        match t {
            Tone::Plain => self.ink,
            Tone::Good => self.good,
            Tone::Fair => self.fair,
            Tone::Poor => self.poor,
            Tone::Trade => self.trade,
        }
    }

    /// A tab is of the same cloth in every town; the bands on the pages go with the paper.
    pub fn dye(&self, p: Part) -> Dye {
        let tab = match p {
            Part::People => 0xaa5039,
            Part::Goods => 0x3d7558,
            Part::Work => 0x7d6218,
            Part::Building => 0x4c6b34,
            Part::Merchants => 0x34699a,
            Part::Hall => 0x74503c,
            Part::Chronicle => 0x7c5390,
        };
        let tab = Cloth { fill: rgb(tab), text: THREAD };
        Dye { tab, band: Cloth { fill: self.shade, text: self.ink }, edge: tab.fill }
    }

    /// egui's own widgets, windows and hints, in these colours.
    fn visuals(&self) -> egui::Visuals {
        let mut v = egui::Visuals::light();
        let thin = 1.0;
        for (w, fill, edge) in [
            (&mut v.widgets.noninteractive, self.page, self.rule),
            (&mut v.widgets.inactive, self.button, self.button_edge),
            (&mut v.widgets.hovered, self.note.fill, self.ink),
            (&mut v.widgets.active, self.note.fill, self.ink),
            (&mut v.widgets.open, self.note.fill, self.ink),
        ] {
            (w.bg_fill, w.weak_bg_fill) = (fill, fill);
            w.bg_stroke = Stroke::new(thin, edge);
            w.fg_stroke = Stroke::new(thin, self.ink);
            w.corner_radius = egui::CornerRadius::ZERO;
            w.expansion = 0.0;
        }
        for w in [&mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.fg_stroke.color = self.note.text;
        }
        v.selection.bg_fill = self.chosen.fill;
        v.selection.stroke = Stroke::new(thin, self.chosen.text);
        (v.window_fill, v.panel_fill) = (self.page, self.page);
        v.window_stroke = Stroke::new(self.width, self.line);
        v.window_corner_radius = egui::CornerRadius::ZERO;
        v.menu_corner_radius = egui::CornerRadius::ZERO;
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        v.extreme_bg_color = self.button;
        v.faint_bg_color = self.rule;
        v.weak_text_color = Some(self.dim);
        v.warn_fg_color = self.fair;
        v.error_fg_color = self.poor;
        v.hyperlink_color = self.trade;
        v
    }
}

/// The typefaces (art/ui/README.md says where they come from).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Text,
    Bold,
    /// For what is said in passing.
    Italic,
    Title,
    Caps,
}

impl Face {
    fn family(self) -> FontFamily {
        let named = |name: &str| FontFamily::Name(name.into());
        match self {
            Self::Text => FontFamily::Proportional,
            Self::Bold => named("bold"),
            Self::Italic => named("light"),
            Self::Title | Self::Caps => named("title"),
        }
    }

    /// Faces of one size are not equally large: this makes them so.
    fn fits(self) -> f32 {
        match self {
            Self::Text | Self::Bold | Self::Italic => 0.86,
            Self::Title | Self::Caps => 0.95,
        }
    }
}

fn fonts() -> egui::FontDefinitions {
    let mut all = egui::FontDefinitions::default();
    let fallback = all.families[&FontFamily::Proportional].clone();
    let faces: [(Face, &str, &'static [u8]); 4] = [
        (Face::Text, "ledger-text", include_bytes!("../art/ui/fonts/ledger-text.ttf")),
        (Face::Bold, "ledger-text-bold", include_bytes!("../art/ui/fonts/ledger-text-bold.ttf")),
        (Face::Italic, "ledger-text-light", include_bytes!("../art/ui/fonts/ledger-text-light.ttf")),
        (Face::Title, "ledger-title", include_bytes!("../art/ui/fonts/ledger-title.ttf")),
    ];
    for (face, name, data) in faces {
        all.font_data.insert(name.into(), egui::FontData::from_static(data).into());
        // What a face lacks (arrows, emoji) comes from egui's own, or in the browser from the
        // system's, which need no download.
        let first = [name.to_string(), "ledger-text".to_string()].into_iter();
        all.families.insert(face.family(), first.chain(fallback.iter().cloned()).collect());
    }
    if cfg!(target_arch = "wasm32") {
        all.families.insert(FontFamily::Monospace, vec!["ledger-text".into()]);
    }
    all
}

/// In the order they have in `art/ui/icons.txt`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Grain,
    Wood,
    Meat,
    Fruit,
    Stone,
    Cider,
    Hunt,
    Coin,
    Food,
    Warmth,
    Shelter,
    Community,
    Connection,
    Read,
    Axe,
    Bow,
    Hammer,
    Beer,
    Iron,
    Tools,
    Crafts,
    Fish,
    Pick,
    Sign,
    Cog,
    Cards,
    Bell,
    Hall,
    Boat,
    Loyalty,
    Bread,
}

/// Pixels along the side of an icon.
const SIDE: usize = 16;

/// The icons beside each other, and their names.
fn icon_sheet() -> (Vec<&'static str>, egui::ColorImage) {
    let source = include_str!("../art/ui/icons.txt");
    let mut dyes = std::collections::HashMap::from([('.', Color32::TRANSPARENT)]);
    let mut icons: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in source.lines().filter(|l| !l.is_empty() && !l.starts_with("# ")) {
        if let Some(name) = line.strip_prefix('[') {
            icons.push((name.trim_end_matches(']'), Vec::new()));
        } else if let Some((_, rows)) = icons.last_mut() {
            rows.push(line);
        } else if let Some((letter, hex)) = line.split_once(" #") {
            let colour = rgb(u32::from_str_radix(hex, 16).expect("a colour in icons.txt"));
            dyes.extend(letter.chars().map(|c| (c, colour)));
        }
    }
    let mut image = egui::ColorImage::filled([SIDE * icons.len(), SIDE], Color32::TRANSPARENT);
    for (n, (_, rows)) in icons.iter().enumerate() {
        for (y, row) in rows.iter().enumerate() {
            for (x, letter) in row.chars().enumerate() {
                image[(n * SIDE + x, y)] = dyes[&letter];
            }
        }
    }
    (icons.into_iter().map(|i| i.0).collect(), image)
}

/// How many pixels high a trim is.
const HEM: usize = 5;
/// The part of the sheet that each dress has: its paper, beside it the back of a shelf, and under
/// them the trim. The papers and trims go on without a seam.
const GROUND: [usize; 2] = [128, 64];
const SHELF: [usize; 2] = [64, 64];
/// As long as a whole number of all patterns.
const TRIM: [usize; 2] = [112, HEM];
/// With a row of pixels between one dress and the next.
const DRESS: usize = GROUND[1] + HEM + 2;

/// How many points a pixel of the papers, trims and frames is wide, at `k` of 1.
const PIXEL: f32 = 2.0;
/// How high the edging under a heading is: the pattern between two golden lines.
pub const EDGING: f32 = PIXEL * (HEM + 2) as f32;
/// How thick a frame is.
pub const FRAME: f32 = 3.0 * PIXEL;

/// The papers, shelves and trims of every dress.
fn dress_sheet() -> egui::ColorImage {
    let mut image = egui::ColorImage::filled([GROUND[0] + SHELF[0], DRESS * Dress::ALL.len()], Color32::TRANSPARENT);
    for (n, dress) in Dress::ALL.into_iter().enumerate() {
        let (p, top) = (dress.palette(), n * DRESS);
        let (across, down, much) = dress.grain();
        for y in 0..GROUND[1] {
            for x in 0..GROUND[0] {
                let marked = clouds([x, y], [across, down], GROUND, n as u32) < much;
                image[(x, top + y)] = if marked { p.shade } else { p.page };
            }
            for x in 0..SHELF[0] {
                let lit = clouds([x, y], [16, 16], SHELF, 90) * 0.75 + clouds([x, y], [2, 2], SHELF, 91) * 0.25 < 0.5;
                image[(GROUND[0] + x, top + y)] = p.shelf[usize::from(lit)];
            }
        }
        for (y, row) in dress.trim().into_iter().enumerate() {
            for (x, pixel) in row.bytes().cycle().take(TRIM[0]).enumerate() {
                image[(x, top + GROUND[1] + 1 + y)] = if pixel == b'#' { p.hem.text } else { p.hem.fill };
            }
        }
    }
    image
}

/// Evenly spread from 0 to 1, in lumps of the size `lump`, and without a seam where one `tile`
/// ends and the next begins.
fn clouds(at: [usize; 2], lump: [usize; 2], tile: [usize; 2], seed: u32) -> f32 {
    let corner = |x: usize, y: usize| {
        let (x, y) = (x % (tile[0] / lump[0]), y % (tile[1] / lump[1]));
        let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        ((h ^ (h >> 15)) >> 8) as f32 / (1 << 24) as f32
    };
    let (x, y) = (at[0] / lump[0], at[1] / lump[1]);
    let part = |n: usize| (at[n] % lump[n]) as f32 / lump[n] as f32;
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let (u, v) = (part(0), part(1));
    mix(mix(corner(x, y), corner(x + 1, y), u), mix(corner(x, y + 1), corner(x + 1, y + 1), u), v)
}

/// Below this width of the window it is taken for a phone, which has the ledger.
pub const NARROW: f32 = 900.0;

/// How wide the town's panel and the clock are together.
const TOP_PANELS: f32 = 1060.0;

/// How large to draw things that were laid out for a window of 1600 by 900 points.
pub fn scale(ctx: &egui::Context, look: Look) -> f32 {
    let room = ctx.content_rect().size();
    // In steps, so that dragging the window's edge does not draw every glyph anew each time.
    let fits = |k: f32| ((k * look.percent(ctx) as f32 / 100.0 * 20.0).round() / 20.0).max(0.3);
    let k = fits((room.x / 1600.0).min(room.y / 900.0).clamp(0.75, 1.6));
    // No larger than that the panels at the top fit beside each other.
    k.min((room.x / TOP_PANELS * 20.0).floor() / 20.0)
}

/// How large egui's own buttons and lettering are: those for a finger are the largest.
fn own_size(ctx: &egui::Context, look: Look) -> f32 {
    if ctx.content_rect().width() < NARROW { look.percent(ctx) as f32 / 100.0 } else { scale(ctx, look) * 0.9 }
}

/// How many pictures `tools/gen_ambitions.py` puts under each other: one per ambition, and a hand.
const PICTURES: usize = sim::ambition::Ambition::ALL.len() + 1;

fn pictures() -> egui::ColorImage {
    let mut read = png::Decoder::new(std::io::Cursor::new(include_bytes!("../art/ui/ambitions.png")));
    read.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut read = read.read_info().expect("ambitions.png");
    let mut bytes = vec![0; read.output_buffer_size().expect("not too large")];
    let info = read.next_frame(&mut bytes).expect("ambitions.png");
    egui::ColorImage::from_rgba_unmultiplied([info.width as usize, info.height as usize], &bytes)
}

/// The interface's style, made ready for one egui context.
pub struct Style {
    pictures: egui::TextureHandle,
    icons: egui::TextureHandle,
    count: usize,
    dresses: egui::TextureHandle,
    /// What it was last put on with: the dress, the size, and how many pixels a point has.
    worn: std::cell::Cell<(Dress, f32, f32)>,
}

impl Style {
    pub fn new(ctx: &egui::Context, look: Look) -> Self {
        ctx.set_fonts(fonts());
        // Whatever the system's theme is.
        ctx.set_theme(egui::Theme::Light);
        let (names, sheet) = icon_sheet();
        let pictures = ctx.load_texture("ambitions", pictures(), egui::TextureOptions::NEAREST);
        let style = Self {
            pictures,
            icons: ctx.load_texture("icons", sheet, egui::TextureOptions::NEAREST),
            count: names.len(),
            dresses: ctx.load_texture("dresses", dress_sheet(), egui::TextureOptions::NEAREST),
            worn: std::cell::Cell::new((Dress::Plain, 0.0, 1.0)),
        };
        style.put_on(ctx, look, Dress::Plain);
        style
    }

    /// Puts a town's dress on everything, unless the player wants to see another.
    pub fn put_on(&self, ctx: &egui::Context, look: Look, dress: Dress) {
        let dress = look.dress.unwrap_or(dress);
        let k = own_size(ctx, look);
        let now = (dress, k, ctx.pixels_per_point());
        if self.worn.replace(now) == now {
            return;
        }
        ctx.global_style_mut(|s| {
            s.visuals = dress.palette().visuals();
            for (kind, size) in [(egui::TextStyle::Small, 12.0), (egui::TextStyle::Body, 15.0), (egui::TextStyle::Button, 15.0)] {
                s.text_styles.insert(kind, FontId::new(size * k, Face::Text.family()));
            }
            let usual = egui::Spacing::default();
            s.spacing.interact_size = usual.interact_size * k;
            s.spacing.button_padding = usual.button_padding * k;
            s.spacing.icon_width = usual.icon_width * k;
            s.spacing.icon_width_inner = usual.icon_width_inner * k;
            s.spacing.icon_spacing = usual.icon_spacing * k;
            s.text_styles.insert(egui::TextStyle::Heading, FontId::new(23.0 * k, Face::Title.family()));
        });
    }

    pub fn pen(&self, scale: f32) -> Pen {
        let (dress, _, dense) = self.worn.get();
        Pen { p: dress.palette(), k: scale, icons: self.icons.id(), count: self.count, pictures: self.pictures.id(), dresses: self.dresses.id(), dress, dense }
    }
}

/// Draws the interface's parts. Lengths given to it are for a window 900 points high, and `k` is
/// how much of that there is.
#[derive(Clone, Copy)]
pub struct Pen {
    pub p: &'static Palette,
    pub k: f32,
    icons: egui::TextureId,
    count: usize,
    pictures: egui::TextureId,
    dresses: egui::TextureId,
    dress: Dress,
    /// Screen pixels in a point.
    dense: f32,
}

/// What a surface is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stuff {
    Paper,
    Shelf,
}

fn quad(painter: &egui::Painter, texture: egui::TextureId, corners: [Pos2; 4], uv: Rect) {
    let mut mesh = egui::Mesh::with_texture(texture);
    let from = [uv.left_top(), uv.right_top(), uv.right_bottom(), uv.left_bottom()];
    mesh.vertices.extend(corners.into_iter().zip(from).map(|(pos, uv)| egui::epaint::Vertex { pos, uv, color: Color32::WHITE }));
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    painter.add(mesh);
}

/// The room beside what is on a page.
pub const LEFT: f32 = 34.0;
pub const RIGHT: f32 = 30.0;

impl Pen {
    /// The same pen at another scale.
    pub fn at(self, k: f32) -> Self {
        Self { k, ..self }
    }

    /// The same pen for another dress.
    pub fn dressed(self, dress: Dress) -> Self {
        Self { p: dress.palette(), dress, ..self }
    }

    pub fn font(&self, face: Face, size: f32) -> FontId {
        // Halves, so that there are not too many sizes to keep glyphs for.
        FontId::new((size * face.fits() * self.k * 2.0).round() / 2.0, face.family())
    }

    /// The nearest place that a pixel of the screen begins at.
    fn snap(&self, at: Pos2) -> Pos2 {
        (at.to_vec2() * self.dense).round().to_pos2() / self.dense
    }

    /// One pixel of the papers and frames, in whole pixels of the screen.
    pub fn pixel(&self) -> f32 {
        (PIXEL * self.k * self.dense).round().max(1.0) / self.dense
    }

    /// Lays tiles of the sheet over a surface, from its top left.
    fn tiles(&self, painter: &egui::Painter, on: Rect, from: [usize; 2], tile: [usize; 2]) {
        let on = Rect::from_min_max(self.snap(on.min), self.snap(on.max));
        let whole = vec2((GROUND[0] + SHELF[0]) as f32, (DRESS * Dress::ALL.len()) as f32);
        let from = vec2(from[0] as f32, from[1] as f32 + (self.dress as usize * DRESS) as f32);
        let (size, pixel) = (vec2(tile[0] as f32, tile[1] as f32), self.pixel());
        let mut mesh = egui::Mesh::with_texture(self.dresses);
        let mut y = on.top();
        while y < on.bottom() {
            let mut x = on.left();
            while x < on.right() {
                let at = Rect::from_min_size(pos2(x, y), size * pixel).intersect(on);
                let part = at.size() / pixel;
                // A little inside, or the next tile would show at the edge.
                let uv = Rect::from_min_size(from.to_pos2(), part).shrink(0.02);
                mesh.add_rect_with_uv(at, Rect::from_min_max((uv.min.to_vec2() / whole).to_pos2(), (uv.max.to_vec2() / whole).to_pos2()), Color32::WHITE);
                x += size.x * pixel;
            }
            y += size.y * pixel;
        }
        painter.add(mesh);
    }

    pub fn surface(&self, painter: &egui::Painter, on: Rect, stuff: Stuff) {
        match stuff {
            Stuff::Paper => self.tiles(painter, on, [0, 0], GROUND),
            Stuff::Shelf => self.tiles(painter, on, [GROUND[0], 0], SHELF),
        }
    }

    /// The edging along the bottom of a heading, `EDGING` high, from `top` down.
    pub fn edging(&self, painter: &egui::Painter, across: egui::Rangef, top: f32) {
        let px = self.pixel();
        let top = self.snap(pos2(across.min, top)).y;
        let line = |y: f32| painter.rect_filled(Rect::from_min_max(pos2(across.min, y), pos2(across.max, y + px)), 0.0, GOLD_LINE);
        line(top);
        let trim = Rect::from_min_max(pos2(across.min, top + px), pos2(across.max, top + px * (HEM + 1) as f32));
        self.tiles(painter, trim, [0, GROUND[1] + 1], TRIM);
        line(trim.bottom());
    }

    /// A wooden frame with its shadow, and what is left within it.
    pub fn frame(&self, painter: &egui::Painter, rect: Rect) -> Rect {
        let px = self.pixel();
        let rect = Rect::from_min_max(self.snap(rect.min), self.snap(rect.max));
        self.shadow(painter, rect);
        painter.rect_filled(rect, 0.0, DARKEST);
        painter.rect_filled(rect.shrink(px), 0.0, self.p.frame);
        painter.rect_filled(rect.shrink(2.0 * px), 0.0, self.p.line);
        rect.shrink(3.0 * px)
    }

    pub fn shadow(&self, painter: &egui::Painter, rect: Rect) {
        let k = self.k;
        let shadow = egui::Shadow { offset: [(3.0 * k) as i8, (5.0 * k) as i8], blur: (10.0 * k) as u8, spread: 0, color: Color32::from_black_alpha(90) };
        painter.add(shadow.as_shape(rect, 0.0));
    }

    /// Cloth with an edging, `high` with it.
    pub fn heading(&self, painter: &egui::Painter, rect: Rect) {
        let edging = self.pixel() * (HEM + 2) as f32;
        let cloth = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - edging));
        painter.rect_filled(cloth, 0.0, self.p.banner.fill);
        painter.rect_filled(Rect::from_min_size(cloth.min, vec2(cloth.width(), self.pixel())), 0.0, THREAD.gamma_multiply(0.2));
        self.edging(painter, rect.x_range(), cloth.bottom());
    }

    /// An icon as large as whole pixels of the screen allow, in the middle of `at`.
    pub fn sharp_icon(&self, painter: &egui::Painter, at: Rect, icon: Icon, tint: Color32) {
        let side = SIDE as f32 * (at.width() * self.dense / SIDE as f32).round().max(1.0) / self.dense;
        let corner = self.snap(at.center() - Vec2::splat(side / 2.0));
        let (n, of) = (icon as usize as f32, self.count as f32);
        let uv = Rect::from_min_max(pos2(n / of, 0.0), pos2((n + 1.0) / of, 1.0));
        painter.image(self.icons, Rect::from_min_size(corner, Vec2::splat(side)), uv, tint);
    }

    /// How a number changed, up to `at` on its right: an arrow and by how much.
    pub fn change(&self, painter: &egui::Painter, at: Pos2, by: i64, text: &str, size: f32) -> Rect {
        let colour = match by {
            0 => self.p.dim,
            1.. => self.p.good,
            _ => self.p.poor,
        };
        let said = self.text(painter, at, Align2::RIGHT_CENTER, text, Face::Bold, size, colour);
        if by == 0 {
            return said;
        }
        let r = 4.5 * self.k;
        let middle = pos2(said.left() - 5.0 * self.k - r, at.y);
        let way = if by > 0 { 1.0 } else { -1.0 };
        let corners = [vec2(-r, r * 0.8 * way), vec2(0.0, -r * 0.8 * way), vec2(r, r * 0.8 * way)];
        painter.add(egui::Shape::convex_polygon(corners.map(|c| middle + c).to_vec(), colour, Stroke::NONE));
        said.union(Rect::from_center_size(middle, Vec2::splat(2.0 * r)))
    }

    /// A mark that something is amiss.
    pub fn alarm(&self, painter: &egui::Painter, middle: Pos2) {
        let k = self.k;
        painter.circle(middle, 9.0 * k, self.p.urgent.fill, Stroke::new(2.0 * k, THREAD));
        self.text(painter, middle, Align2::CENTER_CENTER, "!", Face::Bold, 16.0, self.p.urgent.text);
    }

    pub fn rich(&self, text: impl Into<String>, face: Face, size: f32) -> egui::RichText {
        egui::RichText::new(text).font(self.font(face, size))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(&self, painter: &egui::Painter, at: Pos2, align: Align2, text: impl ToString, face: Face, size: f32, colour: Color32) -> Rect {
        painter.text(at, align, text, self.font(face, size), colour)
    }

    pub fn icon(&self, painter: &egui::Painter, at: Rect, icon: Icon) {
        self.sharp_icon(painter, at, icon, Color32::WHITE);
    }

    /// An icon between four corners, clockwise from the top left.
    pub fn icon_on(&self, painter: &egui::Painter, corners: [Pos2; 4], icon: Icon) {
        let (n, of) = (icon as usize as f32, self.count as f32);
        quad(painter, self.icons, corners, Rect::from_min_max(pos2(n / of, 0.0), pos2((n + 1.0) / of, 1.0)));
    }

    /// The picture of an ambition, or the hand if there is none.
    pub fn picture_on(&self, painter: &egui::Painter, corners: [Pos2; 4], of: Option<sim::ambition::Ambition>) {
        let (n, all) = (of.map_or(PICTURES - 1, |a| a as usize) as f32, PICTURES as f32);
        quad(painter, self.pictures, corners, Rect::from_min_max(pos2(0.0, n / all), pos2(1.0, (n + 1.0) / all)));
    }

    /// A row of a page, `height` high, with a rule under it.
    pub fn row<'u>(&self, ui: &'u mut Ui, height: f32) -> Row<'u> {
        let row = self.bare_row(ui, height);
        let y = row.rect.bottom() - 0.5;
        row.ui.painter().hline(row.rect.x_range(), y, Stroke::new(1.0, self.p.rule));
        row
    }

    pub fn bare_row<'u>(&self, ui: &'u mut Ui, height: f32) -> Row<'u> {
        let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), height * self.k), Sense::hover());
        let rect = Rect::from_min_max(pos2(whole.left() + LEFT * self.k, whole.top()), pos2(whole.right() - RIGHT * self.k, whole.bottom()));
        Row { ui, pen: *self, rect }
    }

    /// The heading of a part of a page, over all its width.
    pub fn band(&self, ui: &mut Ui, title: &str, part: Part) -> Response {
        let dye = self.p.dye(part);
        let edge = 1.0;
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0 * self.k), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, dye.band.fill);
        for y in [rect.top() + edge / 2.0, rect.bottom() - edge / 2.0] {
            ui.painter().hline(rect.x_range(), y, Stroke::new(edge, dye.edge));
        }
        let at = pos2(rect.left() + LEFT * self.k, rect.center().y);
        self.text(ui.painter(), at, Align2::LEFT_CENTER, title, Face::Bold, 19.0, dye.band.text);
        ui.add_space(4.0 * self.k);
        response
    }

    /// Text that goes on over as many lines as it takes.
    pub fn words(&self, ui: &mut Ui, text: impl ToString, face: Face, size: f32, colour: Color32) -> Response {
        let (left, right) = (LEFT * self.k, RIGHT * self.k);
        let wide = ui.available_width();
        let galley = ui.painter().layout(text.to_string(), self.font(face, size), colour, wide - left - right);
        let (rect, response) = ui.allocate_exact_size(vec2(wide, galley.size().y + 6.0 * self.k), Sense::hover());
        ui.painter().galley(rect.min + vec2(left, 3.0 * self.k), galley, colour);
        response
    }

    pub fn space(&self, ui: &mut Ui, height: f32) {
        ui.add_space(height * self.k);
    }

    /// How many are at work, scored as on a tally stick, with a ring for each empty post.
    pub fn tally(&self, painter: &egui::Painter, at: Pos2, now: u32, posts: u32) {
        let k = self.k;
        let ink = Stroke::new((2.0 * k).max(1.0), self.p.ink);
        let mut x = at.x;
        let mut left = now;
        while left > 0 {
            let group = left.min(5);
            for i in 0..group.min(4) {
                let x = x + (i as f32 * 6.0 + 2.5) * k;
                painter.line_segment([pos2(x + 0.5 * k, at.y - 9.0 * k), pos2(x - 0.5 * k, at.y + 9.0 * k)], ink);
            }
            if group == 5 {
                painter.line_segment([pos2(x - k, at.y + 5.0 * k), pos2(x + 24.0 * k, at.y - 6.0 * k)], ink);
            }
            x += (group.min(4) as f32 * 6.0 + 9.0) * k;
            left -= group;
        }
        for i in 0..posts.saturating_sub(now) {
            let at = pos2(x + (i as f32 * 12.0 + 3.0) * k, at.y);
            painter.circle_stroke(at, 3.5 * k, Stroke::new(ink.width, self.p.poor));
        }
    }

    /// The arms of a trade, 36 wide and 41 high.
    pub fn shield(&self, painter: &egui::Painter, at: Pos2, job: Job) {
        let k = self.k;
        let (field, icon) = arms(job);
        let size = vec2(36.0, 41.0) * k;
        let shape: Vec<Pos2> = SHIELD.iter().map(|(x, y)| at + vec2(*x, *y) * size).collect();
        let fill = |points: Vec<Pos2>, colour| painter.add(egui::Shape::convex_polygon(points, colour, Stroke::NONE));
        let from = |x: f32, y: f32| at + vec2(x, y) * size;
        // What lies on the side of a line that `towards` points to.
        let cut = |shape: &[Pos2], on: Pos2, towards: Vec2| clip(shape, on, towards);
        let (one, two) = field.dyes();
        fill(shape.clone(), one);
        match field {
            Field::Pale(..) => _ = fill(cut(&shape, from(0.5, 0.0), vec2(1.0, 0.0)), two),
            Field::Fess(..) => _ = fill(cut(&shape, from(0.0, 0.62), vec2(0.0, 1.0)), two),
            Field::Bend(..) => _ = fill(cut(&shape, from(0.0, 0.2), vec2(-0.75, 1.0)), two),
            Field::Chevron(..) => {
                let half = cut(&shape, from(0.5, 0.45), vec2(-1.1, 1.0));
                fill(cut(&half, from(0.5, 0.45), vec2(1.1, 1.0)), two);
            }
            Field::Quarter(..) => {
                for way in [-1.0, 1.0] {
                    let half = cut(&shape, from(0.5, 0.0), vec2(way, 0.0));
                    fill(cut(&half, from(0.0, 0.5), vec2(0.0, way)), two);
                }
            }
        }
        painter.add(egui::Shape::closed_line(shape, Stroke::new(2.0 * k.max(0.8), self.p.line)));
        self.icon(painter, Rect::from_min_size(at + vec2(6.0, 6.0) * k, Vec2::splat(24.0 * k)), icon);
    }

    /// A wax seal with an icon pressed in it.
    pub fn seal(&self, painter: &egui::Painter, middle: Pos2, icon: Icon) {
        let k = self.k;
        let edge = (0..40).map(|i| {
            let turn = i as f32 / 40.0 * std::f32::consts::TAU;
            let r = 33.0 + 1.6 * (turn * 7.0).sin() + 1.2 * (turn * 4.0 + 1.0).cos();
            middle + egui::Vec2::angled(turn) * r * k
        });
        painter.add(egui::Shape::convex_polygon(edge.collect(), rgb(0x8a241f), Stroke::NONE));
        painter.circle(middle, 24.0 * k, rgb(0xa5463f), Stroke::new(2.0 * k, rgb(0x5f1512)));
        self.icon(painter, Rect::from_center_size(middle, Vec2::splat(32.0 * k)), icon);
    }

    /// A share of a whole, `at` its left end.
    pub fn bar(&self, painter: &egui::Painter, rect: Rect, share: f32, tone: Tone) {
        painter.rect_filled(rect, 0.0, self.p.button);
        let full = Rect::from_min_size(rect.min, vec2(rect.width() * share.clamp(0.0, 1.0), rect.height()));
        painter.rect_filled(full, 0.0, self.p.tone(tone));
        let edge = Stroke::new(1.0, self.p.button_edge);
        painter.rect_stroke(rect, 0.0, edge, egui::StrokeKind::Inside);
    }
}

/// One row of a page. Places along it are counted from its left end.
pub struct Row<'u> {
    pub ui: &'u mut Ui,
    pen: Pen,
    /// Where there is something on it: the page without its margins.
    pub rect: Rect,
}

impl Row<'_> {
    /// From its left end to its right, as `Pen` counts.
    pub fn width(&self) -> f32 {
        self.rect.width() / self.pen.k
    }

    pub fn at(&self, x: f32) -> Pos2 {
        pos2(self.rect.left() + x * self.pen.k, self.rect.center().y)
    }

    pub fn icon(&mut self, x: f32, icon: Icon) {
        let k = self.pen.k;
        let at = Rect::from_min_size(self.at(x) - vec2(0.0, 16.0 * k), Vec2::splat(32.0 * k));
        self.pen.icon(self.ui.painter(), at, icon);
    }

    /// Text from `x` on.
    pub fn left(&mut self, x: f32, text: impl ToString, face: Face, size: f32, colour: Color32) -> Response {
        self.write(x, Align2::LEFT_CENTER, text, face, size, colour)
    }

    /// Text up to `x`.
    pub fn right(&mut self, x: f32, text: impl ToString, face: Face, size: f32, colour: Color32) -> Response {
        self.write(x, Align2::RIGHT_CENTER, text, face, size, colour)
    }

    pub fn middle(&mut self, x: f32, text: impl ToString, face: Face, size: f32, colour: Color32) -> Response {
        self.write(x, Align2::CENTER_CENTER, text, face, size, colour)
    }

    fn write(&mut self, x: f32, align: Align2, text: impl ToString, face: Face, size: f32, colour: Color32) -> Response {
        let rect = self.pen.text(self.ui.painter(), self.at(x), align, text, face, size, colour);
        self.hint_at(rect)
    }

    /// Something the pointer can rest on for a hint, over the whole height of the row.
    pub fn hint_at(&mut self, rect: Rect) -> Response {
        let rect = Rect::from_x_y_ranges(rect.x_range(), self.rect.y_range());
        let id = self.ui.next_auto_id();
        self.ui.skip_ahead_auto_ids(1);
        self.ui.interact(rect, id, Sense::hover())
    }

    /// A widget from `x` on, in the middle of the row's height.
    pub fn put(&mut self, x: f32, size: Vec2, widget: impl egui::Widget) -> Response {
        self.put_if(true, x, size, widget)
    }

    pub fn put_if(&mut self, enabled: bool, x: f32, size: Vec2, widget: impl egui::Widget) -> Response {
        let size = size * self.pen.k;
        let rect = Rect::from_min_size(self.at(x) - vec2(0.0, size.y / 2.0), size);
        // In a child, which leaves the place of the next row as it is.
        let salt = self.ui.next_auto_id();
        self.ui.skip_ahead_auto_ids(1);
        let mut inside = self.ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(salt));
        if !enabled {
            inside.disable();
        }
        inside.put(rect, widget)
    }
}

/// How a shield is parted, and its two dyes.
#[derive(Clone, Copy)]
enum Field {
    Pale(u32, u32),
    Fess(u32, u32),
    Bend(u32, u32),
    Chevron(u32, u32),
    Quarter(u32, u32),
}

impl Field {
    fn dyes(self) -> (Color32, Color32) {
        let (Self::Pale(a, b) | Self::Fess(a, b) | Self::Bend(a, b) | Self::Chevron(a, b) | Self::Quarter(a, b)) = self;
        (rgb(a), rgb(b))
    }
}

const GOLD: u32 = 0xd9b25c;
const RED: u32 = 0x98403a;
const BLUE: u32 = 0x3f627f;
const SKY: u32 = 0x7393aa;
const GREEN: u32 = 0x53704a;
const LEAF: u32 = 0x8ba06c;
const WHITE: u32 = 0xf6eedb;
const PURPLE: u32 = 0x6f5670;

fn arms(job: Job) -> (Field, Icon) {
    match job {
        Job::Farmer => (Field::Pale(GOLD, GREEN), Icon::Grain),
        Job::TreeKeeper => (Field::Chevron(WHITE, RED), Icon::Fruit),
        Job::Herder => (Field::Fess(LEAF, WHITE), Icon::Meat),
        Job::Woodcutter => (Field::Bend(GREEN, LEAF), Icon::Axe),
        Job::Hunter => (Field::Quarter(BLUE, SKY), Icon::Bow),
        Job::Fisher => (Field::Fess(WHITE, BLUE), Icon::Fish),
        Job::Priest => (Field::Pale(WHITE, PURPLE), Icon::Community),
        Job::Builder => (Field::Fess(RED, GOLD), Icon::Hammer),
        Job::Digger => (Field::Chevron(SKY, GOLD), Icon::Stone),
        Job::Miner => (Field::Bend(PURPLE, SKY), Icon::Pick),
        Job::Baker => (Field::Chevron(GOLD, WHITE), Icon::Bread),
        Job::Brewer => (Field::Quarter(GREEN, GOLD), Icon::Beer),
        Job::Bartender => (Field::Pale(RED, WHITE), Icon::Beer),
        Job::Crafter => (Field::Chevron(BLUE, WHITE), Icon::Crafts),
        Job::Smith => (Field::Quarter(RED, PURPLE), Icon::Tools),
        Job::Teacher => (Field::Bend(BLUE, RED), Icon::Read),
        Job::CiderMaker => (Field::Bend(GOLD, RED), Icon::Cider),
    }
}

/// Round a shield, as shares of its width and height.
const SHIELD: [(f32, f32); 13] = [
    (0.04, 0.03),
    (0.96, 0.03),
    (0.96, 0.45),
    (0.94, 0.58),
    (0.86, 0.73),
    (0.75, 0.84),
    (0.63, 0.92),
    (0.5, 0.98),
    (0.37, 0.92),
    (0.25, 0.84),
    (0.14, 0.73),
    (0.06, 0.58),
    (0.04, 0.45),
];

/// The part of a convex shape on one side of a line through `on`: the side `towards` points to.
fn clip(shape: &[Pos2], on: Pos2, towards: Vec2) -> Vec<Pos2> {
    let side = |p: Pos2| (p - on).dot(towards);
    let mut out = Vec::new();
    for (a, b) in shape.iter().zip(shape.iter().cycle().skip(1)) {
        let (from, to) = (side(*a), side(*b));
        if from >= 0.0 {
            out.push(*a);
        }
        if (from < 0.0) != (to < 0.0) {
            out.push(*a + (*b - *a) * (from / (from - to)));
        }
    }
    out
}

/// Draws the interface to a png on the CPU, so that it can be looked at without a GPU.
#[cfg(test)]
pub mod shot {
    use super::*;

    /// `show` is run until what it draws has settled. egui's own blending, in gamma space.
    pub fn shoot(path: &std::path::Path, size: [usize; 2], look: Look, mut show: impl FnMut(&egui::Context, &Style)) {
        let ctx = egui::Context::default();
        let style = Style::new(&ctx, look);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(size[0] as f32, size[1] as f32));
        let mut textures = std::collections::HashMap::<egui::TextureId, egui::ColorImage>::new();
        let mut picture = back(size);
        for frame in 0..4 {
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(frame)), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| show(ui.ctx(), &style));
            let changes = out.textures_delta.set.iter().flat_map(|(id, all)| all.iter().map(move |d| (*id, d)));
            for (id, delta) in changes {
                let egui::ImageData::Color(new) = &delta.image;
                match (delta.pos, textures.get_mut(&id)) {
                    (Some([x0, y0]), Some(old)) => {
                        for (y, row) in new.pixels().chunks(new.resolution()[0]).enumerate() {
                            let to = (y0 + y) * old.resolution()[0] + x0;
                            old.pixels_mut()[to..to + row.len()].copy_from_slice(row);
                        }
                    }
                    _ => _ = textures.insert(id, (**new).clone()),
                }
            }
            out.textures_delta.clear();
            if frame == 3 {
                for p in ctx.tessellate(out.shapes, 1.0) {
                    let egui::epaint::Primitive::Mesh(mesh) = p.primitive else { continue };
                    let texture = &textures[&mesh.texture_id];
                    for t in mesh.indices.chunks_exact(3) {
                        triangle(&mut picture, size, p.clip_rect, [0, 1, 2].map(|i| mesh.vertices[t[i] as usize]), texture);
                    }
                }
            }
        }
        let file = std::io::BufWriter::new(std::fs::File::create(path).expect("a file"));
        let mut png = png::Encoder::new(file, size[0] as u32, size[1] as u32);
        png.set_color(png::ColorType::Rgb);
        let bytes: Vec<u8> = picture.iter().flatten().map(|v| (v * 255.0).round() as u8).collect();
        png.write_header().and_then(|mut w| w.write_image_data(&bytes)).expect("a png");
    }

    fn back(size: [usize; 2]) -> Vec<[f32; 3]> {
        let mut out = vec![[0.42, 0.5, 0.26]; size[0] * size[1]];
        if let Ok(path) = std::env::var("LEDGER_BACK") {
            let file = std::io::BufReader::new(std::fs::File::open(path).expect("LEDGER_BACK"));
            let mut read = png::Decoder::new(file);
            read.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
            let mut read = read.read_info().expect("a png");
            let mut bytes = vec![0; read.output_buffer_size().expect("not too large")];
            let info = read.next_frame(&mut bytes).expect("a picture");
            let (w, step) = (info.width as usize, info.color_type.samples());
            for (i, p) in out.iter_mut().enumerate() {
                let (x, y) = (i % size[0], i / size[0]);
                if x < w && y < info.height as usize {
                    *p = [0, 1, 2].map(|c| f32::from(bytes[(y * w + x) * step + c.min(step - 1)]) / 255.0);
                }
            }
        }
        out
    }

    fn triangle(to: &mut [[f32; 3]], size: [usize; 2], clip: Rect, v: [egui::epaint::Vertex; 3], texture: &egui::ColorImage) {
        let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        let whole = cross(v[0].pos, v[1].pos, v[2].pos);
        if whole == 0.0 {
            return;
        }
        let within = Rect::from_points(&v.map(|v| v.pos)).intersect(clip).intersect(Rect::from_min_size(Pos2::ZERO, vec2(size[0] as f32, size[1] as f32)));
        if !within.is_positive() {
            return;
        }
        // An edge shared by two triangles belongs to one of them, or it would be drawn twice.
        let owns = |a: Pos2, b: Pos2| {
            let (a, b) = if whole > 0.0 { (a, b) } else { (b, a) };
            a.y > b.y || a.y == b.y && a.x < b.x
        };
        let edges = [(v[1].pos, v[2].pos), (v[2].pos, v[0].pos), (v[0].pos, v[1].pos)];
        for y in within.top().floor() as usize..(within.bottom().ceil() as usize).min(size[1]) {
            for x in within.left().floor() as usize..(within.right().ceil() as usize).min(size[0]) {
                let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
                let w = edges.map(|(a, b)| cross(a, b, p) / whole);
                if !clip.contains(p) || w.iter().zip(edges).any(|(w, e)| *w < 0.0 || *w == 0.0 && !owns(e.0, e.1)) {
                    continue;
                }
                let mix = |of: &dyn Fn(&egui::epaint::Vertex) -> f32| w[0] * of(&v[0]) + w[1] * of(&v[1]) + w[2] * of(&v[2]);
                let at = |uv: f32, n: usize| ((uv * n as f32).floor().max(0.0) as usize).min(n - 1);
                let texel = texture[(at(mix(&|v| v.uv.x), texture.resolution()[0]), at(mix(&|v| v.uv.y), texture.resolution()[1]))].to_array();
                let part = |c: usize| mix(&|v| f32::from(v.color.to_array()[c])) / 255.0 * f32::from(texel[c]) / 255.0;
                let alpha = part(3);
                let pixel = &mut to[y * size[0] + x];
                for (c, v) in pixel.iter_mut().enumerate() {
                    *v = (*v * (1.0 - alpha) + part(c)).clamp(0.0, 1.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contrast between two colours, as WCAG 2 has it.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let part = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b()) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn all_text_can_be_read_in_every_dress() {
        // WCAG's AA for normal text.
        const LEAST: f32 = 4.5;
        for dress in Dress::ALL {
            let p = dress.palette();
            let mut pairs: Vec<(String, Cloth)> = Vec::new();
            // The paper has marks on it.
            for (on, fill) in [("page", p.page), ("marks", p.shade), ("button", p.button)] {
                let tones = [Tone::Plain, Tone::Good, Tone::Fair, Tone::Poor, Tone::Trade];
                pairs.extend(tones.map(|t| (format!("{t:?} on {on}"), Cloth { fill, text: p.tone(t) })));
                pairs.push((format!("dim on {on}"), Cloth { fill, text: p.dim }));
            }
            for (name, c) in [("banner", p.banner), ("hem", p.hem), ("chosen", p.chosen), ("note", p.note), ("urgent", p.urgent)] {
                pairs.push((name.into(), c));
            }
            pairs.extend(Suit::ALL.map(|s| (format!("{s:?}"), suit(s))));
            pairs.extend(Suit::ALL.map(|s| (format!("{s:?} on paper"), Cloth { fill: PAPER.fill, text: suit(s).fill })));
            pairs.extend([("paper".into(), PAPER), ("gilt".into(), GILT), ("pale ink".into(), Cloth { fill: PAPER.fill, text: PALE_INK })]);
            for part in [Part::People, Part::Goods, Part::Work, Part::Building, Part::Merchants, Part::Hall, Part::Chronicle] {
                pairs.push((format!("{part:?} tab"), p.dye(part).tab));
                pairs.push((format!("{part:?} band"), p.dye(part).band));
            }
            for (name, c) in pairs {
                let has = contrast(c.fill, c.text);
                assert!(has >= LEAST, "{name} in {dress:?} has {has:.2}, not {LEAST}");
            }
        }
    }

    #[test]
    fn every_dress_has_its_place_on_the_sheet_and_a_trim_without_a_seam() {
        let sheet = dress_sheet();
        for (n, dress) in Dress::ALL.into_iter().enumerate() {
            assert_eq!(dress as usize, n, "the sheet is in this order");
            let trim = dress.trim();
            assert!(trim.iter().all(|r| r.len() == trim[0].len() && TRIM[0] % r.len() == 0), "{dress:?}");
            let marked = (0..GROUND[1]).flat_map(|y| (0..GROUND[0]).map(move |x| (x, y))).filter(|(x, y)| sheet[(*x, n * DRESS + *y)] == dress.palette().shade).count();
            let share = marked as f32 / (GROUND[0] * GROUND[1]) as f32;
            assert!((0.05..0.6).contains(&share), "{dress:?} is {share} marks");
        }
    }

    #[test]
    fn the_size_is_kept_and_a_dress_that_is_tried_is_not() {
        let look = Look { size: Some(130), dress: Some(Dress::Fjord), tempo: Tempo::RealTime };
        assert_eq!(Look::parse(&look.text()), Look { dress: None, ..look });
        for old in ["dark contrast", "size 9000", "nonsense"] {
            assert_eq!(Look::parse(old), Look::default());
        }
        assert_eq!(Look::parse(&Look::default().text()), Look::default());
        // Turns were the rule once, and were written down also when nobody had chosen them.
        assert_eq!(Look::parse("time Standard").tempo, Tempo::RealTime);
        assert_eq!(Look::parse("time Marathon").tempo, Tempo::Turns(0));
        let by_turns = Look { tempo: Tempo::STANDARD, ..Look::default() };
        assert_eq!(Look::parse(&by_turns.text()), by_turns);
    }

    #[test]
    fn every_icon_is_drawn() {
        let (names, sheet) = icon_sheet();
        // The last there is, so that a new one cannot be forgotten.
        assert_eq!(names.len(), Icon::Bread as usize + 1);
        for icon in Job::ALL.map(|j| arms(j).1).into_iter().chain([Icon::Grain, Icon::Coin, Icon::Beer, Icon::Sign, Icon::Cog, Icon::Cards, Icon::Bell, Icon::Hall, Icon::Boat, Icon::Loyalty]) {
            assert_eq!(names[icon as usize], format!("{icon:?}").to_lowercase());
        }
        assert_eq!(sheet.resolution(), [names.len() * SIDE, SIDE]);
        assert_eq!(include_str!("../art/ui/icons.txt").lines().filter(|l| l.len() == SIDE && !l.contains(' ')).count(), names.len() * SIDE);
    }
}
