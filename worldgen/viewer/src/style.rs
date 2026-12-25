//! How the game's interface looks: a guild's ledger, in four palettes (light or dark, each with a
//! high contrast version), with its typefaces and its icons. `Pen` draws with them.

use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};
use sim::ambition::Suit;
use sim::town::Job;

/// What the player chose under Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub dark: bool,
    pub high_contrast: bool,
}

impl Look {
    const KEY: &str = "look";

    pub fn palette(self) -> &'static Palette {
        match (self.high_contrast, self.dark) {
            (false, false) => &LIGHT,
            (false, true) => &DARK,
            (true, false) => &LIGHT_CONTRAST,
            (true, true) => &DARK_CONTRAST,
        }
    }

    pub fn load(from: Option<&dyn eframe::Storage>) -> Self {
        from.and_then(|s| s.get_string(Self::KEY)).map_or_else(Self::default, |s| Self::parse(&s))
    }

    pub fn save(self, to: &mut dyn eframe::Storage) {
        to.set_string(Self::KEY, self.text());
        to.flush();
    }

    fn text(self) -> String {
        format!("{} {}", if self.dark { "dark" } else { "light" }, if self.high_contrast { "contrast" } else { "standard" })
    }

    fn parse(s: &str) -> Self {
        let has = |word| s.split(' ').any(|w| w == word);
        Self { dark: has("dark"), high_contrast: has("contrast") }
    }
}

/// What a line of text has to say, which decides its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    dark: bool,
    pub page: Color32,
    pub ink: Color32,
    pub dim: Color32,
    /// Between the rows of a table.
    pub rule: Color32,
    /// Round pages and tabs, and how wide it is.
    pub line: Color32,
    pub width: f32,
    good: Color32,
    fair: Color32,
    poor: Color32,
    trade: Color32,
    pub banner: Cloth,
    pub initial: Color32,
    /// The frame within a banner, if it has one.
    pub trim: Option<Color32>,
    people: Dye,
    goods: Dye,
    work: Dye,
    building: Dye,
    merchants: Dye,
    chronicle: Dye,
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

/// The cards look the same in every look: paper, and lettering in ink and paler ink.
pub const PAPER: Cloth = cloth(0xfffaf0, 0x2a2436);
pub const PALE_INK: Color32 = rgb(0x5c5048);
pub const GILT: Cloth = cloth(0xe0b54a, 0x2a2436);

/// A pale tint under lettering of the same dye.
const fn tinted(tab: u32, band: u32, dye: u32) -> Dye {
    Dye { tab: cloth(tab, dye), band: cloth(band, dye), edge: rgb(dye) }
}

const fn solid(fill: u32, text: u32, edge: u32) -> Dye {
    Dye { tab: cloth(fill, text), band: cloth(fill, text), edge: rgb(edge) }
}

const LIGHT: Palette = Palette {
    dark: false,
    page: rgb(0xf6eedb),
    ink: rgb(0x3a2f35),
    dim: rgb(0x655546),
    rule: rgb(0xdccfb2),
    line: rgb(0x3a2f35),
    width: 2.0,
    good: rgb(0x47643f),
    fair: rgb(0x7a5310),
    poor: rgb(0x98403a),
    trade: rgb(0x3b5d79),
    banner: cloth(0x98403a, 0xffffff),
    initial: rgb(0xf0d596),
    trim: None,
    people: tinted(0xe2d6da, 0xe6dccf, 0x684e69),
    goods: tinted(0xf6eedb, 0xe0ddd0, 0x3b5d79),
    work: tinted(0xf6eedb, 0xe2dfca, 0x47643f),
    building: tinted(0xecd2c6, 0xebdac8, 0x8c3832),
    merchants: tinted(0xd3dde0, 0xe0ddd0, 0x36566f),
    chronicle: tinted(0xeedfb4, 0xeedfb4, 0x6b5120),
    button: rgb(0xfffaf0),
    button_edge: rgb(0x655546),
    chosen: cloth(0x3f627f, 0xffffff),
    note: cloth(0xf0dfae, 0x3a2f35),
    urgent: cloth(0xd9b25c, 0x2c2228),
    plot: Color32::from_rgba_premultiplied(69, 67, 61, 71),
    plot_hot: Color32::from_rgba_premultiplied(152, 147, 136, 158),
    plot_line: rgb(0xf6eedb),
};

const DARK: Palette = Palette {
    dark: true,
    page: rgb(0x2f272e),
    ink: rgb(0xece1c8),
    dim: rgb(0xb9aa90),
    rule: rgb(0x4d4249),
    line: rgb(0x151016),
    width: 2.0,
    good: rgb(0xaecb8e),
    fair: rgb(0xe3c06f),
    poor: rgb(0xf0988a),
    trade: rgb(0xa3c4da),
    banner: cloth(0x7c332f, 0xfff4e2),
    initial: rgb(0xf0d596),
    trim: None,
    people: tinted(0x44374a, 0x473c46, 0xd9bcd9),
    goods: tinted(0x2f272e, 0x3f3d46, 0xa3c4da),
    work: tinted(0x2f272e, 0x413e3c, 0xaecb8e),
    building: tinted(0x502f2e, 0x4a373b, 0xf0988a),
    merchants: tinted(0x2b3e4d, 0x3f3d46, 0xa3c4da),
    chronicle: tinted(0x4d3f22, 0x483d37, 0xe3c06f),
    button: rgb(0x3d333c),
    button_edge: rgb(0xb9aa90),
    chosen: cloth(0x3f627f, 0xffffff),
    note: cloth(0x4d3f22, 0xece1c8),
    urgent: cloth(0xd9b25c, 0x2c2228),
    plot: Color32::from_rgba_premultiplied(10, 7, 9, 82),
    plot_hot: Color32::from_rgba_premultiplied(120, 106, 77, 128),
    plot_line: rgb(0xf0d49a),
};

const LIGHT_CONTRAST: Palette = Palette {
    dark: false,
    page: rgb(0xf8efd9),
    ink: rgb(0x271f2b),
    dim: rgb(0x52443a),
    rule: rgb(0xb9a67c),
    line: rgb(0x271f2b),
    width: 4.0,
    good: rgb(0x2c5522),
    fair: rgb(0x633d00),
    poor: rgb(0x8c1f1a),
    trade: rgb(0x1b4870),
    banner: cloth(0x9c2a25, 0xffffff),
    initial: rgb(0xffd668),
    trim: Some(rgb(0xe6b23c)),
    people: solid(0x6b4468, 0xffffff, 0x271f2b),
    goods: solid(0x235480, 0xffffff, 0x271f2b),
    work: solid(0x365f2b, 0xffffff, 0x271f2b),
    building: solid(0x9c2a25, 0xffffff, 0x271f2b),
    merchants: solid(0x235480, 0xffffff, 0x271f2b),
    chronicle: solid(0xe6b23c, 0x271f2b, 0x271f2b),
    button: rgb(0xfffaf0),
    button_edge: rgb(0x271f2b),
    chosen: cloth(0x235480, 0xffffff),
    note: cloth(0xf5dfa0, 0x271f2b),
    urgent: cloth(0xe6b23c, 0x271f2b),
    plot: Color32::from_rgba_premultiplied(74, 72, 65, 77),
    plot_hot: Color32::from_rgba_premultiplied(98, 29, 26, 140),
    plot_line: rgb(0xf8efd9),
};

const DARK_CONTRAST: Palette = Palette {
    dark: true,
    page: rgb(0x110c12),
    ink: rgb(0xfff6e0),
    dim: rgb(0xd9cbb0),
    rule: rgb(0x6b5e6e),
    line: rgb(0xf8efd9),
    width: 4.0,
    good: rgb(0xa5e07e),
    fair: rgb(0xffd668),
    poor: rgb(0xffa294),
    trade: rgb(0x9fd0f5),
    banner: cloth(0x9c2a25, 0xffffff),
    initial: rgb(0xffd668),
    trim: Some(rgb(0xe6b23c)),
    people: solid(0x6b4468, 0xffffff, 0xf8efd9),
    goods: solid(0x235480, 0xffffff, 0xf8efd9),
    work: solid(0x365f2b, 0xffffff, 0xf8efd9),
    building: solid(0x9c2a25, 0xffffff, 0xf8efd9),
    merchants: solid(0x235480, 0xffffff, 0xf8efd9),
    chronicle: solid(0xe6b23c, 0x1b141d, 0xf8efd9),
    button: rgb(0x2a222b),
    button_edge: rgb(0xfff6e0),
    chosen: cloth(0xffd668, 0x1b141d),
    note: cloth(0x40330d, 0xffefc0),
    urgent: cloth(0xffd668, 0x1b141d),
    plot: Color32::from_rgba_premultiplied(0, 0, 0, 115),
    plot_hot: Color32::from_rgba_premultiplied(153, 128, 62, 153),
    plot_line: rgb(0xffd668),
};

impl Palette {
    pub fn tone(&self, t: Tone) -> Color32 {
        match t {
            Tone::Plain => self.ink,
            Tone::Good => self.good,
            Tone::Fair => self.fair,
            Tone::Poor => self.poor,
            Tone::Trade => self.trade,
        }
    }

    pub fn dye(&self, p: Part) -> &Dye {
        match p {
            Part::People => &self.people,
            Part::Goods => &self.goods,
            Part::Work => &self.work,
            Part::Building => &self.building,
            Part::Merchants => &self.merchants,
            Part::Chronicle => &self.chronicle,
        }
    }

    /// egui's own widgets, windows and hints, in these colours.
    fn visuals(&self) -> egui::Visuals {
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        let thin = if self.width > 2.0 { 2.0 } else { 1.0 };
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
    Italic,
    Title,
    Caps,
    /// Blackletter, for the first letter of a title.
    Initial,
}

impl Face {
    fn family(self) -> FontFamily {
        let named = |name: &str| FontFamily::Name(name.into());
        match self {
            Self::Text => FontFamily::Proportional,
            Self::Bold => named("bold"),
            Self::Italic => named("italic"),
            Self::Title => named("title"),
            Self::Caps => named("caps"),
            Self::Initial => named("initial"),
        }
    }
}

fn fonts() -> egui::FontDefinitions {
    let mut all = egui::FontDefinitions::default();
    let fallback = all.families[&FontFamily::Proportional].clone();
    let faces: [(Face, &str, &'static [u8]); 6] = [
        (Face::Text, "ledger-text", include_bytes!("../art/ui/fonts/ledger-text.ttf")),
        (Face::Bold, "ledger-text-bold", include_bytes!("../art/ui/fonts/ledger-text-bold.ttf")),
        (Face::Italic, "ledger-text-italic", include_bytes!("../art/ui/fonts/ledger-text-italic.ttf")),
        (Face::Title, "ledger-title", include_bytes!("../art/ui/fonts/ledger-title.ttf")),
        (Face::Caps, "ledger-caps", include_bytes!("../art/ui/fonts/ledger-caps.ttf")),
        (Face::Initial, "ledger-initial", include_bytes!("../art/ui/fonts/ledger-initial.ttf")),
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
}

impl Style {
    pub fn new(ctx: &egui::Context, look: Look) -> Self {
        ctx.set_fonts(fonts());
        let (names, sheet) = icon_sheet();
        let pictures = ctx.load_texture("ambitions", pictures(), egui::TextureOptions::NEAREST);
        let style = Self { pictures, icons: ctx.load_texture("icons", sheet, egui::TextureOptions::NEAREST), count: names.len() };
        style.wear(ctx, look);
        style
    }

    /// Puts another look on everything egui draws by itself.
    pub fn wear(&self, ctx: &egui::Context, look: Look) {
        // Whatever the system's theme is: it is for the player to choose.
        ctx.set_theme(if look.dark { egui::Theme::Dark } else { egui::Theme::Light });
        ctx.global_style_mut(|s| {
            s.visuals = look.palette().visuals();
            for (kind, size) in [(egui::TextStyle::Small, 13.0), (egui::TextStyle::Body, 16.0), (egui::TextStyle::Button, 16.0)] {
                s.text_styles.insert(kind, FontId::new(size, Face::Text.family()));
            }
            s.text_styles.insert(egui::TextStyle::Heading, FontId::new(24.0, Face::Title.family()));
        });
    }

    pub fn pen(&self, look: Look, scale: f32) -> Pen {
        Pen { p: look.palette(), k: scale, icons: self.icons.id(), count: self.count, pictures: self.pictures.id() }
    }
}

/// Draws the ledger's parts. Lengths given to it are for a window 900 points high, and `k` is
/// how much of that there is.
#[derive(Clone, Copy)]
pub struct Pen {
    pub p: &'static Palette,
    pub k: f32,
    icons: egui::TextureId,
    count: usize,
    pictures: egui::TextureId,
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

    pub fn font(&self, face: Face, size: f32) -> FontId {
        // Halves, so that there are not too many sizes to keep glyphs for.
        FontId::new((size * self.k * 2.0).round() / 2.0, face.family())
    }

    pub fn rich(&self, text: impl Into<String>, face: Face, size: f32) -> egui::RichText {
        egui::RichText::new(text).font(self.font(face, size))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(&self, painter: &egui::Painter, at: Pos2, align: Align2, text: impl ToString, face: Face, size: f32, colour: Color32) -> Rect {
        painter.text(at, align, text, self.font(face, size), colour)
    }

    pub fn icon(&self, painter: &egui::Painter, at: Rect, icon: Icon) {
        let (n, of) = (icon as usize as f32, self.count as f32);
        let uv = Rect::from_min_max(pos2(n / of, 0.0), pos2((n + 1.0) / of, 1.0));
        painter.image(self.icons, at, uv, Color32::WHITE);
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
        let edge = if self.p.width > 2.0 { 3.0 } else { 1.0 };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 41.0 * self.k), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, dye.band.fill);
        for y in [rect.top() + edge / 2.0, rect.bottom() - edge / 2.0] {
            ui.painter().hline(rect.x_range(), y, Stroke::new(edge, dye.edge));
        }
        let at = pos2(rect.left() + LEFT * self.k, rect.center().y);
        self.text(ui.painter(), at, Align2::LEFT_CENTER, title, Face::Caps, 26.0, dye.band.text);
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
        let edge = if self.p.width > 2.0 { 2.5 } else { 2.0 };
        painter.add(egui::Shape::closed_line(shape, Stroke::new(edge * k.max(0.8), self.p.line)));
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
        let edge = Stroke::new(if self.p.width > 2.0 { 2.0 } else { 1.0 }, self.p.button_edge);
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
            let out = ctx.run_ui(input, |ui| show(ui.ctx(), &style));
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

    const ALL: [Look; 4] = [
        Look { dark: false, high_contrast: false },
        Look { dark: true, high_contrast: false },
        Look { dark: false, high_contrast: true },
        Look { dark: true, high_contrast: true },
    ];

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
    fn all_text_can_be_read_in_every_look() {
        for look in ALL {
            let p = look.palette();
            // WCAG's AA for normal text, and AAA for high contrast.
            let least = if look.high_contrast { 7.0 } else { 4.5 };
            let mut pairs: Vec<(String, Cloth)> = [Tone::Plain, Tone::Good, Tone::Fair, Tone::Poor, Tone::Trade]
                .into_iter()
                .map(|t| (format!("{t:?}"), Cloth { fill: p.page, text: p.tone(t) }))
                .collect();
            pairs.push(("dim".into(), Cloth { fill: p.page, text: p.dim }));
            pairs.push(("button".into(), Cloth { fill: p.button, text: p.ink }));
            pairs.push(("dim on a button".into(), Cloth { fill: p.button, text: p.dim }));
            pairs.push(("poor on a button".into(), Cloth { fill: p.button, text: p.tone(Tone::Poor) }));
            for (name, c) in [("banner", p.banner), ("chosen", p.chosen), ("note", p.note), ("urgent", p.urgent)] {
                pairs.push((name.into(), c));
            }
            pairs.extend(Suit::ALL.map(|s| (format!("{s:?}"), suit(s))));
            pairs.extend(Suit::ALL.map(|s| (format!("{s:?} on paper"), Cloth { fill: PAPER.fill, text: suit(s).fill })));
            pairs.extend([("paper".into(), PAPER), ("gilt".into(), GILT), ("pale ink".into(), Cloth { fill: PAPER.fill, text: PALE_INK })]);
            for part in [Part::People, Part::Goods, Part::Work, Part::Building, Part::Merchants, Part::Chronicle] {
                pairs.push((format!("{part:?} tab"), p.dye(part).tab));
                pairs.push((format!("{part:?} band"), p.dye(part).band));
            }
            for (name, c) in pairs {
                let has = contrast(c.fill, c.text);
                assert!(has >= least, "{name} in {look:?} has {has:.2}, not {least}");
            }
        }
    }

    #[test]
    fn a_look_is_kept_as_it_was() {
        for look in ALL {
            assert_eq!(Look::parse(&look.text()), look);
        }
        assert_eq!(Look::parse("nonsense"), Look::default());
    }

    #[test]
    fn every_icon_is_drawn() {
        let (names, sheet) = icon_sheet();
        // The last there is, so that a new one cannot be forgotten.
        assert_eq!(names.len(), Icon::Hall as usize + 1);
        for icon in Job::ALL.map(|j| arms(j).1).into_iter().chain([Icon::Grain, Icon::Coin, Icon::Beer, Icon::Sign, Icon::Cog, Icon::Cards, Icon::Bell, Icon::Hall]) {
            assert_eq!(names[icon as usize], format!("{icon:?}").to_lowercase());
        }
        assert_eq!(sheet.resolution(), [names.len() * SIDE, SIDE]);
        assert_eq!(include_str!("../art/ui/icons.txt").lines().filter(|l| l.len() == SIDE && !l.contains(' ')).count(), names.len() * SIDE);
    }
}
