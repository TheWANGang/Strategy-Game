//! Views of the map: one thing at a time laid over the world and over the map in the corner. What
//! each parcel has, how good its soil is, where people live, what towns want, and which water a boat could use.
//!
//! Nothing here is the renderer's: a view is one texture, of a colour for each parcel, drawn over
//! its picture while the camera is far off, and only when the player has asked for it.

use eframe::egui::{Align2, Color32, ColorImage, Context, Mesh, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Vec2, pos2, vec2};

use super::desk::{EDGE, MAP, capital, fixed, for_what, is_phone, resource_icon, runs_short};
use super::ledger::{card, good_icon, heading, many};
use super::*;
use crate::cdlod::borders::smooth_parcel;
use crate::cdlod::river_sdf::RiverSegment;
use crate::resources;
use crate::style::{GOLD_LINE, Icon};
use crate::waterways::{self, Reach, River};
use crate::world::World;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MapView {
    Resources,
    Soil,
    People,
    Wants,
    Waterways,
    Borders,
}

impl MapView {
    pub(super) const ALL: [Self; 6] = [Self::Resources, Self::Soil, Self::People, Self::Wants, Self::Waterways, Self::Borders];

    fn looks(self) -> (&'static str, Icon, &'static str) {
        match self {
            Self::Resources => ("Resources", Icon::Pick, "What the land has, to choose where to settle"),
            Self::Soil => ("Soil", Icon::Grain, "How well grain grows"),
            Self::People => ("People", Icon::Community, "How many live where"),
            Self::Wants => ("Wants", Icon::Connection, "What towns ask for or run out of"),
            Self::Waterways => ("Waterways", Icon::Boat, "Water that a boat could use"),
            Self::Borders => ("Borders", Icon::Sign, "Whose land is whose"),
        }
    }
}

/// The colours of a view, from little to much.
const RAMP: [Color32; 5] = [Color32::from_rgb(38, 44, 92), Color32::from_rgb(116, 58, 122), Color32::from_rgb(204, 84, 96), Color32::from_rgb(244, 148, 74), Color32::from_rgb(252, 222, 110)];
/// How much of the world a colour hides, of 255, and one that is only to keep land back.
const OVER: u8 = 160;
const FAINT: u8 = 90;
const DARK: Color32 = Color32::from_rgb(20, 20, 36);
/// Water joined to the sea, and water that is not.
const OPEN: Color32 = Color32::from_rgb(70, 170, 255);
const APART: Color32 = Color32::from_rgb(255, 176, 60);
const RAPIDS: Color32 = Color32::from_rgb(232, 232, 240);
/// A town with so many people or more has the next colour.
const CROWDS: [u32; 4] = [20, 40, 80, 160];

const fn soil_colour(s: Soil) -> Color32 {
    match s {
        Soil::Poor => RAMP[0],
        Soil::Fair => RAMP[2],
        Soil::Rich => RAMP[4],
    }
}

/// Points of the texture along a cell, and the most along the world.
const POINTS: usize = 4;
const MOST_POINTS: usize = 2048;
/// How far apart (points on the screen) the texture is fitted to the ground.
const STEP: f32 = 24.0;
/// The side of a button, and how far apart they are.
const BUTTON: f32 = 36.0;
const NEXT_BUTTON: f32 = 42.0;
/// How many stand above each other beside the map, below the cards that are over it.
const A_COLUMN: usize = 3;
/// How wide the cards over the map are at most.
const CARD: f32 = 360.0;
/// Goods listed on the card of the wants.
const MOST_WANTS: usize = 7;

/// What does not change about a world, found out once the first view is opened.
pub struct Survey {
    /// The points of the texture, with the parcel at each.
    points: [usize; 2],
    parcel: Vec<u32>,
    size_m: DVec2,
    lands: Vec<Land>,
    rivers: Vec<River>,
}

struct Land {
    has: Resources,
    /// A place in it, near its middle.
    middle: DVec2,
    size_m: f64,
    is_water: bool,
    /// Of water: whether it is joined to the sea, if a boat has a use for it.
    open: Option<bool>,
}

impl Survey {
    pub fn of(world: &World, cell_m: f64, segments: &[RiverSegment]) -> Self {
        let t = &world.terrain;
        let has = resources::of_all(world);
        let ways = waterways::of_world(world, cell_m, segments);
        let middle_of = |i: usize| (DVec2::new((i % t.width) as f64, (i / t.width) as f64) + 0.5) * cell_m;
        let mut sums = vec![(DVec2::ZERO, 0.0); has.len()];
        let mut open = vec![None; has.len()];
        for i in 0..t.parcel_id.len() {
            let p = t.parcel_id[i] as usize;
            sums[p].0 += middle_of(i);
            sums[p].1 += 1.0;
            open[p] = open[p].or(ways.open[i]);
        }
        // The middle of a bent parcel can lie outside it.
        let mut nearest = vec![(f64::INFINITY, DVec2::ZERO); has.len()];
        for i in 0..t.parcel_id.len() {
            let p = t.parcel_id[i] as usize;
            let (at, (sum, n)) = (middle_of(i), sums[p]);
            let away = at.distance_squared(sum / n);
            if away < nearest[p].0 {
                nearest[p] = (away, at);
            }
        }
        let is_water = |p: usize| world.manifest.parcels.get(p).is_none_or(|p| p.water);
        let land = |p: usize| Land { has: has[p], middle: nearest[p].1, size_m: f64::sqrt(sums[p].1) * cell_m, is_water: is_water(p), open: open[p] };

        let per = POINTS.min(MOST_POINTS / t.width.max(t.height)).max(1);
        let points = [t.width * per, t.height * per];
        let mut parcel = Vec::with_capacity(points[0] * points[1]);
        for y in 0..points[1] {
            for x in 0..points[0] {
                let (cx, cy) = (x / per, y / per);
                let own = t.parcel_id[cy * t.width + cx];
                let inside = cx > 0 && cy > 0 && cx + 1 < t.width && cy + 1 < t.height;
                let alone = inside && (cy - 1..=cy + 1).all(|y| t.parcel_id[y * t.width + cx - 1..=y * t.width + cx + 1].iter().all(|p| *p == own));
                let at = |v: usize| (v as f32 + 0.5) / per as f32 * cell_m as f32;
                parcel.push(if alone { own } else { smooth_parcel(world, cell_m as f32, at(x), at(y)).map_or(own, |p| p.0) });
            }
        }
        let size_m = DVec2::new(t.width as f64, t.height as f64) * cell_m;
        Self { points, parcel, size_m, lands: (0..has.len()).map(land).collect(), rivers: ways.rivers }
    }

    /// Three parcels beside each other, 1 km each: two of land that have this, and the sea.
    #[cfg(test)]
    pub fn plain(has: [Resources; 2]) -> Self {
        let land = |n: usize| Land {
            has: has.get(n).copied().unwrap_or_default(),
            middle: DVec2::new(n as f64 * 1_000.0 + 500.0, 500.0),
            size_m: 1_000.0,
            is_water: n == 2,
            open: (n == 2).then_some(true),
        };
        let river = River { line: vec![DVec2::new(1_500.0, 500.0), DVec2::new(2_500.0, 500.0)], wide_m: 20.0, reach: Reach::Sea };
        Self { points: [3, 1], parcel: vec![0, 1, 2], size_m: DVec2::new(3_000.0, 1_000.0), lands: (0..3).map(land).collect(), rivers: vec![river] }
    }

    fn parcel_at(&self, at: DVec2) -> Option<usize> {
        let p = at / self.size_m * DVec2::new(self.points[0] as f64, self.points[1] as f64);
        let inside = p.cmpge(DVec2::ZERO).all() && p.x < self.points[0] as f64 && p.y < self.points[1] as f64;
        inside.then(|| self.parcel[p.y as usize * self.points[0] + p.x as usize] as usize)
    }
}

#[derive(Default)]
pub(super) struct Views {
    shows: Option<MapView>,
    /// The one resource picked out.
    only: Option<Resource>,
    survey: Option<Survey>,
    /// The colour of each parcel, and the texture made of them.
    tint: Option<(Vec<Color32>, TextureHandle)>,
    /// It was just opened, and is to be seen from far off.
    opened: bool,
}

/// What a town goes without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    /// It asks for so many.
    Asks(u32),
    RunsOut,
}

impl TownPlay {
    /// Whether a view is open that nothing is known for yet.
    pub fn wants_survey(&self) -> bool {
        self.views.shows.is_some() && self.views.survey.is_none()
    }

    pub fn set_survey(&mut self, survey: Survey) {
        self.views.survey = Some(survey);
    }

    /// Whether the open view is about parcels, whose borders then help to tell them apart.
    pub fn views_parcels(&self) -> bool {
        self.views.shows.is_some_and(|v| v != MapView::Waterways) && self.desk.view.is_some_and(|v| v.half_m > FAR_M)
    }

    /// Whether a view was opened since this was last asked.
    pub fn take_view_opened(&mut self) -> bool {
        std::mem::take(&mut self.views.opened)
    }

    fn show_view(&mut self, view: Option<MapView>) {
        self.views.opened = view.is_some() && self.views.shows.is_none();
        (self.views.shows, self.views.only) = (view, None);
    }

    /// One town alone has no borders to look at.
    fn there_are(&self) -> &'static [MapView] {
        let n = if self.county.rank() > Rank::Town { MapView::ALL.len() } else { MapView::ALL.len() - 1 };
        &MapView::ALL[..n]
    }

    /// The next view, or none after the last.
    pub(super) fn next_view(&mut self) {
        let next = self.views.shows.map_or(0, |v| v as usize + 1);
        self.show_view(self.there_are().get(next).copied());
    }

    #[cfg(test)]
    pub(super) fn pick_out(&mut self, only: Option<Resource>) {
        self.views.only = only;
    }

    #[cfg(test)]
    pub(super) fn view_colour(&self, at: DVec2) -> Option<Color32> {
        let (survey, tint) = (self.views.survey.as_ref()?, self.views.tint.as_ref()?);
        Some(tint.0[survey.parcel_at(at)?])
    }

    fn wants(&self, town: usize) -> Vec<(Good, Want)> {
        if self.is_closed(town) {
            return Vec::new();
        }
        let t = &self.county.towns[town];
        let asks = self.county.requests().iter().filter(|r| r.village == town).map(|r| (r.good, Want::Asks(r.amount)));
        let short = Good::ALL.into_iter().filter(|g| t.population() > 0 && runs_short(t, *g));
        let mut all: Vec<_> = short.map(|g| (g, Want::RunsOut)).collect();
        let more: Vec<_> = asks.filter(|a| all.iter().all(|w| w.0 != a.0)).collect();
        all.extend(more);
        all
    }

    /// Whether one of the player's towns has it.
    fn have_got(&self, r: Resource) -> bool {
        self.ours().any(|t| t.has(r))
    }

    fn colours(&self, survey: &Survey, view: MapView) -> Vec<Color32> {
        let over = |c: Color32, alpha: u8| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha);
        let of_land = |l: &Land| match (view, self.views.only) {
            (MapView::Waterways, _) if l.is_water => match l.open {
                Some(true) => over(OPEN, OVER),
                Some(false) => over(APART, OVER),
                None => Color32::TRANSPARENT,
            },
            _ if l.is_water => Color32::TRANSPARENT,
            (MapView::Soil, _) => over(soil_colour(l.has.soil()), OVER),
            (MapView::Resources, None) => {
                let count = Resource::ALL.into_iter().filter(|r| l.has.has(*r)).count();
                over(RAMP[count.min(RAMP.len() - 1)], OVER)
            }
            (MapView::Resources, Some(r)) if l.has.has(r) => over(RAMP[4], OVER),
            (MapView::Resources, Some(_)) => over(DARK, OVER),
            _ => over(DARK, FAINT),
        };
        let mut all: Vec<Color32> = survey.lands.iter().map(of_land).collect();
        if view == MapView::Borders {
            for (n, c) in all.iter_mut().enumerate() {
                *c = self.holds(n).map_or(*c, |own| over(own, 190));
            }
        }
        for (_, c) in survey.lands.iter().zip(&mut all).filter(|(l, _)| !self.knows(l.middle)) {
            *c = Color32::TRANSPARENT;
        }
        for (k, t) in self.county.towns.iter().enumerate().filter(|(k, _)| self.knows(self.villages[*k].hearth) && !self.is_closed(*k)) {
            let Some(p) = survey.parcel_at(self.villages[k].hearth) else { continue };
            match view {
                MapView::People => all[p] = over(RAMP[crowd(t.population())], 190),
                MapView::Wants => all[p] = over(wanting(&self.wants(k)), 190),
                MapView::Resources | MapView::Soil | MapView::Waterways | MapView::Borders => {}
            }
        }
        all
    }

    /// Gets the texture of the open view ready, if anything in it has changed.
    pub fn colour_view(&mut self, ctx: &Context) {
        let (Some(view), Some(survey)) = (self.views.shows, &self.views.survey) else {
            self.views.tint = None;
            return;
        };
        let colours = self.colours(survey, view);
        if self.views.tint.as_ref().is_some_and(|t| t.0 == colours) {
            return;
        }
        let pixels = survey.parcel.iter().map(|p| colours[*p as usize]).collect();
        let image = ColorImage::new(survey.points, pixels);
        match &mut self.views.tint {
            Some((was, texture)) => {
                texture.set(image, TextureOptions::NEAREST);
                *was = colours;
            }
            None => self.views.tint = Some((colours, ctx.load_texture("map view", image, TextureOptions::NEAREST))),
        }
    }

    /// The open view over the world, under the names. `to_ground` undoes `to_screen`.
    pub fn view_overlay(&self, painter: &egui::Painter, pen: Pen, far: bool, to_screen: impl Fn(DVec2) -> Pos2, to_ground: impl Fn(Pos2) -> DVec2) {
        let (Some(view), Some(survey), Some((_, tint)), true) = (self.views.shows, &self.views.survey, &self.views.tint, far) else { return };
        let screen = painter.clip_rect();
        let across = (screen.width() / STEP).ceil() as u32;
        let down = (screen.height() / STEP).ceil() as u32;
        let mut mesh = Mesh::with_texture(tint.id());
        for y in 0..=down {
            for x in 0..=across {
                let at = screen.min + vec2(x as f32, y as f32) * STEP;
                let on = to_ground(at) / survey.size_m;
                mesh.vertices.push(egui::epaint::Vertex { pos: at, uv: pos2(on.x as f32, on.y as f32), color: Color32::WHITE });
                if x < across && y < down {
                    let first = y * (across + 1) + x;
                    mesh.add_triangle(first, first + 1, first + across + 1);
                    mesh.add_triangle(first + 1, first + across + 2, first + across + 1);
                }
            }
        }
        painter.add(mesh);

        match view {
            MapView::Resources => self.resource_marks(painter, pen, survey, to_screen),
            MapView::People | MapView::Wants => {
                for k in (0..self.villages.len()).filter(|k| self.knows(self.villages[*k].hearth)) {
                    self.town_marks(painter, pen, view, k, to_screen(self.villages[k].hearth) + vec2(0.0, 31.0 * pen.k));
                }
            }
            MapView::Soil | MapView::Borders => {}
            MapView::Waterways => {
                for r in survey.rivers.iter().filter(|r| r.line.iter().all(|p| self.knows(*p))) {
                    let line: Vec<Pos2> = r.line.iter().map(|p| to_screen(*p)).collect();
                    if !Rect::from_points(&line).expand(9.0).intersects(screen) {
                        continue;
                    }
                    let a_metre = f64::from((to_screen(r.line[0] + DVec2::X) - line[0]).length());
                    let wide = ((r.wide_m * a_metre) as f32).max(if r.reach == Reach::Rapids { 1.5 } else { 3.0 } * pen.k);
                    painter.add(egui::Shape::line(line.clone(), Stroke::new(wide + 2.0, DARK)));
                    painter.add(egui::Shape::line(line, Stroke::new(wide, water(r.reach))));
                }
            }
        }
    }

    /// The resources of each parcel in its middle, where there is room for them. Those that none of
    /// the player's towns has stand out.
    fn resource_marks(&self, painter: &egui::Painter, pen: Pen, survey: &Survey, to_screen: impl Fn(DVec2) -> Pos2) {
        let side = 26.0 * pen.k;
        for l in survey.lands.iter().filter(|l| !l.is_water && self.knows(l.middle)) {
            let at = to_screen(l.middle);
            if !painter.clip_rect().expand(2.0 * side).contains(at) {
                continue;
            }
            let has: Vec<Resource> = Resource::ALL.into_iter().filter(|r| l.has.has(*r) && self.views.only.is_none_or(|only| only == *r)).collect();
            let wide = (to_screen(l.middle + DVec2::new(l.size_m, 0.0)) - at).length();
            let a_row = has.len().min(3);
            if has.is_empty() || wide < a_row as f32 * side {
                continue;
            }
            let rows = has.len().div_ceil(a_row);
            for (n, r) in has.iter().enumerate() {
                let (x, y) = (n % a_row, n / a_row);
                let in_row = a_row.min(has.len() - y * a_row);
                let off = vec2(x as f32 - (in_row - 1) as f32 / 2.0, y as f32 - (rows - 1) as f32 / 2.0) * side;
                self.disc(painter, pen, at + off, side, *r);
            }
        }
    }

    fn disc(&self, painter: &egui::Painter, pen: Pen, at: Pos2, side: f32, r: Resource) {
        let is_new = !self.have_got(r);
        let edge = if is_new { Stroke::new(2.0, GOLD_LINE) } else { Stroke::new(1.0, pen.p.line) };
        painter.circle(at, side * 0.47, pen.p.page, edge);
        pen.icon(painter, Rect::from_center_size(at, Vec2::splat(side * 0.7)), resource_icon(r));
    }

    /// More about a town, under its name.
    fn town_marks(&self, painter: &egui::Painter, pen: Pen, view: MapView, town: usize, at: Pos2) {
        if self.is_closed(town) {
            return;
        }
        let t = &self.county.towns[town];
        let (side, gap) = (22.0 * pen.k, 4.0 * pen.k);
        let mut said: Vec<(Icon, String, Tone)> = Vec::new();
        if view == MapView::People {
            let free = t.beds().saturating_sub(t.population());
            said.push((Icon::Community, format!("{} idle", t.idle()), Tone::Plain));
            said.push((Icon::Shelter, format!("{} free", many(free, "bed", "beds")), if free == 0 { Tone::Fair } else { Tone::Plain }));
        } else {
            said.extend(self.wants(town).into_iter().map(|(g, w)| match w {
                Want::Asks(n) => (good_icon(g), n.to_string(), Tone::Fair),
                Want::RunsOut => (good_icon(g), "low".into(), Tone::Poor),
            }));
        }
        if said.is_empty() {
            return;
        }
        let lay = |(icon, text, tone): (Icon, String, Tone)| (icon, painter.layout_no_wrap(text, pen.font(Face::Bold, 16.0), pen.p.tone(tone)), pen.p.tone(tone));
        let said: Vec<_> = said.into_iter().map(lay).collect();
        let wide = said.iter().map(|(_, g, _)| side + gap + g.size().x + 2.0 * gap).sum::<f32>();
        let all = Rect::from_min_size(at - vec2(wide / 2.0, 0.0), vec2(wide, side + gap));
        slip(painter, pen, all);
        let mut x = all.left() + gap;
        for (icon, galley, colour) in said {
            pen.icon(painter, Rect::from_center_size(pos2(x + side / 2.0, all.center().y), Vec2::splat(side)), icon);
            x += side + gap;
            let size = galley.size();
            painter.galley(pos2(x, all.center().y - size.y / 2.0), galley, colour);
            x += size.x + 2.0 * gap;
        }
    }

    /// The open view on the map in the corner.
    pub(super) fn view_on_map(&self, painter: &egui::Painter, inside: Rect, at: impl Fn(DVec2) -> Pos2) {
        let (Some(view), Some(survey), Some((_, tint))) = (self.views.shows, &self.views.survey, &self.views.tint) else { return };
        painter.image(tint.id(), inside, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        if view == MapView::Waterways {
            for r in survey.rivers.iter().filter(|r| r.line.iter().all(|p| self.knows(*p))) {
                painter.add(egui::Shape::line(r.line.iter().map(|p| at(*p)).collect(), Stroke::new(1.5, water(r.reach))));
            }
        }
    }

    /// The buttons that open the views, beside the map or under a phone's clock, and what the open
    /// one shows.
    pub(super) fn view_buttons(&mut self, ctx: &Context, pen: Pen) {
        let k = pen.k;
        let screen = ctx.content_rect();
        let phone = is_phone(ctx);
        if phone && (self.settings || self.cards_wait() || self.open) {
            return;
        }
        let side = |n: usize| NEXT_BUTTON * (n - 1) as f32 + BUTTON;
        let columns = self.there_are().len().div_ceil(A_COLUMN);
        let (corner, at, size) = if phone {
            (Align2::LEFT_TOP, screen.left_top() + vec2(26.0, 88.0) * k, vec2(side(self.there_are().len()), BUTTON) * k)
        } else {
            (Align2::RIGHT_BOTTOM, screen.right_bottom() - vec2(2.0 * EDGE + MAP - 6.0, EDGE) * k, vec2(side(columns), side(A_COLUMN)) * k)
        };
        let mut picked = None;
        fixed(ctx, "map views", corner, at, size, |ui, rect| {
            for (n, view) in self.there_are().iter().copied().enumerate() {
                let (x, y) = if phone { (n, 0) } else { (n / A_COLUMN, n % A_COLUMN) };
                let at = Rect::from_min_size(rect.min + vec2(x as f32, y as f32) * NEXT_BUTTON * k, Vec2::splat(BUTTON * k));
                let (name, icon, hint) = view.looks();
                let on = self.views.shows == Some(view);
                let response = ui.interact(at, ui.scope_id().with(name), Sense::click()).on_hover_text(format!("{name}: {hint} (M for the next)"));
                let fill = if on { pen.p.chosen.fill } else if response.hovered() { pen.p.note.fill } else { pen.p.button };
                ui.painter().rect(at, 2.0 * k, fill, Stroke::new(pen.pixel(), pen.p.button_edge), egui::StrokeKind::Inside);
                pen.icon(ui.painter(), at.shrink(6.0 * k), icon);
                if response.clicked() {
                    picked = Some((!on).then_some(view));
                }
            }
        });
        if let Some(view) = picked {
            self.show_view(view);
        }
        let Some(view) = self.views.shows else { return };
        // Clear of the buttons, or of the card that is over the map now.
        let beside_card = self.tool.is_some() || self.picked.is_some() || self.over_land().is_some();
        let left = if beside_card { 2.0 * EDGE + CARD } else { 2.0 * EDGE + MAP + NEXT_BUTTON * columns as f32 };
        let (corner, gap) = if phone { (Align2::LEFT_TOP, vec2(26.0, 88.0 + NEXT_BUTTON)) } else { (Align2::RIGHT_BOTTOM, vec2(-left, -EDGE)) };
        let mut only = self.views.only;
        // A size of its own for each, or one would open as high as the last.
        card(ctx, pen, view.looks().0, corner, gap, 320.0, |ui| {
            heading(ui, pen, "", view.looks().0, pen.p.ink);
            pen.space(ui, 6.0);
            match view {
                MapView::Resources => self.resources_told(ui, pen, &mut only),
                MapView::Soil => {
                    for soil in Soil::ALL {
                        swatch(ui, pen, soil_colour(soil), &format!("{}: {}", capital(soil_name(soil)), soil_gives(soil)));
                    }
                    pen.words(ui, "For farms and vegetable gardens. Nothing else goes by the soil", Face::Italic, 16.0, pen.p.dim);
                }
                MapView::People => {
                    let mut from = 0;
                    for (n, colour) in RAMP.into_iter().enumerate() {
                        let text = CROWDS.get(n).map_or_else(|| format!("{from} people or more"), |to| format!("{from} to {} people", to - 1));
                        swatch(ui, pen, colour, &text);
                        from = CROWDS.get(n).copied().unwrap_or(from);
                    }
                    pen.words(ui, format!("A new town takes {}", founding_cost()), Face::Italic, 16.0, pen.p.dim);
                }
                MapView::Wants => self.wants_told(ui, pen),
                MapView::Borders => {
                    for (colour, whose) in self.borders_told() {
                        swatch(ui, pen, colour, &whose);
                    }
                    let text = if self.county.crown().is_some() { "One border goes round all towns, and the land between them" } else { "Each town has a border of its own, and takes its land along if it leaves" };
                    pen.words(ui, text, Face::Italic, 16.0, pen.p.dim);
                }
                MapView::Waterways => {
                    swatch(ui, pen, OPEN, "Joined to the sea");
                    swatch(ui, pen, APART, "Cut off from the sea");
                    swatch(ui, pen, RAPIDS, "Rapids: too steep or shallow");
                    pen.words(ui, "For a small barge. Nothing sails on them yet", Face::Italic, 16.0, pen.p.dim);
                }
            }
            pen.space(ui, 10.0);
        });
        self.views.only = only;
    }

    fn resources_told(&self, ui: &mut egui::Ui, pen: Pen, only: &mut Option<Resource>) {
        let p = pen.p;
        for r in Resource::ALL {
            let row = pen.row(ui, 38.0);
            let end = row.width();
            let all = Rect::from_min_max(row.at(-6.0) - vec2(0.0, 18.0 * pen.k), row.at(end + 6.0) + vec2(0.0, 18.0 * pen.k));
            let middle = row.at(16.0);
            let on = *only == Some(r);
            let response = ui.interact(all, ui.scope_id().with(("only", r as usize)), Sense::click()).on_hover_text(format!("{}. Click to see only where there is {}", capital(&for_what(r)), resource_name(r)));
            let ink = if on { p.chosen.text } else { p.ink };
            if on || response.hovered() {
                ui.painter().rect_filled(all, 0.0, if on { p.chosen.fill } else { p.button });
            }
            self.disc(ui.painter(), pen, middle, 32.0 * pen.k, r);
            pen.text(ui.painter(), middle + vec2(26.0 * pen.k, 0.0), Align2::LEFT_CENTER, capital(resource_name(r)), Face::Text, 19.0, ink);
            if !self.have_got(r) {
                let right = pos2(all.right() - 6.0 * pen.k, middle.y);
                pen.text(ui.painter(), right, Align2::RIGHT_CENTER, "in none of your towns", Face::Italic, 16.0, if on { ink } else { p.dim });
            }
            if response.clicked() {
                *only = (!on).then_some(r);
            }
        }
        pen.space(ui, 6.0);
        if only.is_none() {
            let mut row = pen.bare_row(ui, 24.0);
            row.left(0.0, "Nothing", Face::Text, 16.0, p.ink);
            let end = row.width();
            row.right(end, "4 or more", Face::Text, 16.0, p.ink);
            let (from, to) = (row.at(62.0), row.at(end - 76.0));
            let wide = (to.x - from.x) / RAMP.len() as f32;
            for (n, colour) in RAMP.into_iter().enumerate() {
                let at = Rect::from_min_size(from + vec2(n as f32 * wide, -7.0 * pen.k), vec2(wide, 14.0 * pen.k));
                ui.painter().rect_filled(at, 0.0, colour);
            }
        }
    }

    fn wants_told(&self, ui: &mut egui::Ui, pen: Pen) {
        swatch(ui, pen, POOR, "Runs out of something");
        swatch(ui, pen, FAIR, "Asks for something");
        swatch(ui, pen, GOOD, "Has what it uses");
        pen.space(ui, 4.0);
        let all: Vec<(usize, Good)> = (0..self.villages.len()).flat_map(|k| self.wants(k).into_iter().map(move |w| (k, w.0))).collect();
        let goods: Vec<Good> = Good::ALL.into_iter().filter(|g| all.iter().any(|w| w.1 == *g)).collect();
        for g in goods.iter().take(MOST_WANTS) {
            let who: Vec<&str> = all.iter().filter(|w| w.1 == *g).map(|w| self.villages[w.0].name.trim_end_matches(NEIGHBOUR)).collect();
            let more = if who.len() > 2 { format!(" and {} more", who.len() - 2) } else { String::new() };
            let mut row = pen.row(ui, 34.0);
            row.icon(0.0, good_icon(*g));
            row.left(40.0, good_name(*g), Face::Text, 18.0, pen.p.ink);
            let end = row.width();
            row.right(end, format!("{}{more}", who[..who.len().min(2)].join(", ")), Face::Text, 16.0, pen.p.dim);
        }
        if goods.is_empty() {
            pen.words(ui, "Nobody goes without anything", Face::Text, 18.0, pen.p.ink);
        } else if goods.len() > MOST_WANTS {
            pen.words(ui, format!("and {} more", goods.len() - MOST_WANTS), Face::Italic, 16.0, pen.p.dim);
        }
    }
}

fn water(reach: Reach) -> Color32 {
    match reach {
        Reach::Sea => OPEN,
        Reach::Apart => APART,
        Reach::Rapids => RAPIDS,
    }
}

fn crowd(people: u32) -> usize {
    CROWDS.iter().filter(|c| people >= **c).count()
}

fn wanting(wants: &[(Good, Want)]) -> Color32 {
    match wants {
        [] => GOOD,
        all if all.iter().any(|w| w.1 == Want::RunsOut) => POOR,
        _ => FAIR,
    }
}

fn swatch(ui: &mut egui::Ui, pen: Pen, colour: Color32, text: &str) {
    let mut row = pen.bare_row(ui, 28.0);
    let at = Rect::from_center_size(row.at(13.0), vec2(26.0, 18.0) * pen.k);
    row.left(38.0, text, Face::Text, 18.0, pen.p.ink);
    ui.painter().rect(at, 0.0, colour, Stroke::new(1.0, pen.p.line), egui::StrokeKind::Inside);
}
