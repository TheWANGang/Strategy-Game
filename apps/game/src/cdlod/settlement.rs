//! Procedural settlement layout for the CDLOD renderer (ADR 0028 §8).
//!
//! The split from game state: a settlement is a fixed plan of parcels and streets, made once
//! from its place and seed, and the game holds three small values for each parcel
//! (`ParcelState`): what it is for, how far it has been built up, and how well it is kept.
//! Everything smaller is
//! drawn from those and never read back. Changing one parcel remakes that parcel's pieces and
//! nothing else. (These are the plots of one settlement, not worldgen's parcels, which are
//! whole valleys.)
//!
//! One rule at every level, each level standing on the one above:
//! - **The site**: each settlement has its own pull towards water (`water_pull`). Some lie on
//!   the best open ground, some a field's width from a stream, some at a crossing: there the
//!   green is on the bank where the stream is easiest to bridge, and the water runs through
//!   the middle of what grows.
//! - **Streets** go over the bridge, along both banks and inland, by the easiest ground
//!   (least-cost roads, after Emilien et al. 2012, *Procedural generation of villages on
//!   arbitrary terrains*). One that meets a stream bridges it square on.
//!   Up a hillside, where those would climb too much, they are planned with the whole slope in view,
//!   along the contours and round hairpins, and none goes on where it is too steep (`lie.rs`).
//! - **The shore** of a lake or the sea near by has a street along it, as far back as leaves room
//!   for a row of plots at the water.
//! - **Promenades** pave the bank in the middle of a town, behind a low stone edge.
//! - **The square** lies at the middle, with plots fronting it on every side; the hall stands
//!   on one of them and the market on another.
//! - **Plots** line each side of a street in a row, front to the street, sides square to it,
//!   every plot taking its boundary from its neighbour (plot series: Bereczki 2024, *The
//!   Miskolc Method*).
//! - **Buildings** fill a plot in stages, as real plots filled over centuries (Conzen's
//!   burgage cycle): a cottage, then an outbuilding, a rear wing, and in the middle of a
//!   town a taller house on the street.
//! - **Farms** share out the open land round it: each has the ground nearest to it, cut back from
//!   streets, plots, water and steep places, so neighbours meet along one hedge. How one is worked
//!   (`Farm`) follows from slope, warmth, water, distance and the village's own leaning.
//! - **Boundaries** stray with the land (`farm_warp`), those of house plots more towards the back.
//!
//! Each piece on a parcel carries the level at which it is built (and at which something
//! replaces it), so building up only adds: nothing ever moves. It goes up over the next few
//! levels, and falls to ruin as the parcel's condition drops (`House::at`). What is drawn
//! glides to what the game holds (`Settlement::ease`), so no change shows at once. Streets reach as far as the
//! parcels in use along them; bridges and promenades follow the size of the whole town.
//!
//! Scale note (ADR 0026 §7): the layout is made at `HOUSE_SCALE`, the size exaggeration that
//! houses share with trees.

pub(in crate::cdlod) mod docks;

/// A lake lies higher above the sea than this (m).
pub(super) const SEA_LEVEL_SLACK_M: f32 = 0.05;

use crate::waters::Waters;
use glam::{DVec2, Vec2};

use super::citizens_village::Folk;
use super::lie::{Lie, WATERFRONT_M};
use super::river_sdf::{RiverSegment, drawn_at, gnoise};
use crate::world::{Terrain, World, flags};

/// Size exaggeration of houses and trees, and the spacing the layout is made at.
pub const HOUSE_SCALE: f64 = 2.0;

/// How far a settlement has grown when nothing else says so.
pub const DEFAULT_DENSITY: f32 = 0.4;

/// The levels between which a piece stands: `from <= level < until`, each 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub from: f32,
    pub until: f32,
}

impl Span {
    fn from(from: f32) -> Self {
        Self { from, until: 2.0 }
    }

    fn holds(self, level: f32) -> bool {
        self.from <= level && level < self.until
    }
}

/// What a traced box holds. Keep in step with `KIND_*` in art/houses.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Building = 0,
    Hedge = 1,
    /// Spans a channel along its length: `Wall::Boards` a timber one, `Wall::Stone` arches.
    Bridge = 2,
    /// The low stone edge of a promenade.
    Quay = 3,
    /// A market stall: a striped awning on posts over a counter.
    Stall = 4,
    /// A gabled house on open posts, as over a covered market.
    Arcade = 5,
    /// A roofed well.
    Well = 6,
    /// Something a farm plants or puts up (`Grown`).
    Grown = 7,
}

/// What stands on a farm. Keep in step with `GROWN_*` in art/farm_plants.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grown {
    Fruit = 0,
    Vine = 1,
    Stook = 2,
    Hay = 3,
    Hop = 4,
    Scarecrow = 5,
    Fence = 6,
    Hive = 7,
}

/// How a piece of farmland is worked. Keep in step with `FARM_*` in art/farms.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Farm {
    /// Ribbons of ploughland, a household to each.
    Strips = 0,
    /// One field split into small hedged ones.
    Closes = 1,
    /// A single great cornfield, partly reaped.
    Grain = 2,
    Meadow = 3,
    Orchard = 4,
    Vineyard = 5,
    Pasture = 6,
    /// Beds of vegetables for the market.
    Garden = 7,
    /// Flowers for the dyer.
    Dye = 8,
    Hops = 9,
}

impl Farm {
    /// Fenced all round, to keep beasts in or out.
    fn is_fenced(self) -> bool {
        matches!(self, Farm::Pasture | Farm::Garden)
    }

    const ALL: [Farm; 10] = [
        Farm::Strips,
        Farm::Closes,
        Farm::Grain,
        Farm::Meadow,
        Farm::Orchard,
        Farm::Vineyard,
        Farm::Pasture,
        Farm::Garden,
        Farm::Dye,
        Farm::Hops,
    ];
}

/// Keep in step with `ROOF_*` in art/houses.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Roof {
    Thatch = 0,
    Tile = 1,
    Slate = 2,
}

/// Keep in step with `WALL_*` in art/houses.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wall {
    Timber = 0,
    Stone = 1,
    Boards = 2,
}

/// How the panels of a timber wall are framed. Keep in step with `FRAME_*` in art/houses.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    /// Posts, a rail and a brace at each corner.
    Square = 0,
    /// Upright studs, close together.
    Close = 1,
    /// A cross in every other bay.
    Crossed = 2,
    /// None to be seen: earth walls, limed over.
    Cob = 3,
}

/// What tells one house from the next besides its size, roof and walls: `House::trim`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trim {
    /// The colour a wall is limed: white or ochre.
    pub wash: u8,
    pub frame: Frame,
    /// Which of four shades of its material the roof is.
    pub shade: u8,
    /// Colour of the shutters: bare, green, red or blue.
    pub shutters: u8,
    /// Dormers in the roof, on the street side: 0 to 2.
    pub dormers: u8,
    /// Chimney: 0 through the ridge, 1 up one end wall, 2 up both.
    pub stack: u8,
    pub porch: bool,
    /// The upper storey stands out over the lower.
    pub jetty: bool,
    /// The roof runs on down over a low room along the back.
    pub outshot: bool,
}

impl Trim {
    pub const NONE: Trim = Trim {
        wash: 0,
        frame: Frame::Square,
        shade: 0,
        shutters: 0,
        dormers: 0,
        stack: 0,
        porch: false,
        jetty: false,
        outshot: false,
    };

    /// For the shader (art/houses.wgsl `house_trim`).
    pub fn packed(&self) -> u32 {
        u32::from(self.wash)
            | (self.frame as u32) << 2
            | u32::from(self.shade) << 4
            | u32::from(self.shutters) << 6
            | u32::from(self.dormers) << 8
            | u32::from(self.stack) << 10
            | u32::from(self.porch) << 12
            | u32::from(self.jetty) << 13
            | u32::from(self.outshot) << 14
    }
}

/// One gabled volume (a house is one or more, meeting at right angles) or a run of hedge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct House {
    pub kind: Kind,
    /// World position of the footprint centre (m).
    pub pos: DVec2,
    /// Direction of the long side, radians (0 = along +x).
    pub yaw: f32,
    pub length: f32,
    pub width: f32,
    pub wall_m: f32,
    pub roof_m: f32,
    /// +1 or −1: which long side faces the street (and has the door).
    pub door_side: f32,
    pub roof: Roof,
    pub wall: Wall,
    /// For `Kind::Grown`, whose variety is its `age` in fifteenths.
    pub grown: Grown,
    pub trim: Trim,
    /// How far the gable ends lean in: 0 a plain gable, 1 a full hip.
    pub hip: f32,
    /// 0 new, 1 old: weathered, mossy, sagging.
    pub age: f32,
    pub chimney: bool,
    pub door: bool,
    pub seed: u32,
    pub span: Span,
    /// How far it is put up: 0 pegged out, 1 finished.
    pub built: f32,
    /// How far it is gone to ruin: 0 sound, 1 footings under grass.
    pub ruin: f32,
}

impl House {
    /// It as it stands where `on` says.
    fn at(&self, on: &Standing) -> House {
        // How much the level has to rise while one is put up; the next in its place has it
        // taken down again in good time.
        let rise = match self.kind {
            Kind::Hedge => 0.3,
            Kind::Stall => 0.04,
            Kind::Well => 0.06,
            Kind::Quay => 0.1,
            Kind::Bridge => 0.25,
            Kind::Building | Kind::Arcade if self.wall == Wall::Stone => 0.2,
            Kind::Grown => 0.15,
            Kind::Building | Kind::Arcade => 0.12,
        };
        // The first bridge is as far along as its crossing, however small the place.
        let up = if self.kind == Kind::Bridge && self.span.from <= 0.0 { 1.0 } else { (on.level - self.span.from) / rise };
        let down = (self.span.until - on.level) / 0.05;
        let built = up.min(down).min(on.built).clamp(0.0, 1.0);
        // Neighbours of one age still do not fall in step.
        let pace = 0.75 + 0.6 * hash01(self.seed, self.kind as u32, 41) as f32;
        // (What is laid out as a heap is one from the start: `spoil`.)
        let ruin = (1.0 - on.condition).clamp(0.0, 1.0).powf(pace).max(self.ruin);
        let mut out = House { built, ruin, ..*self };
        match self.kind {
            Kind::Hedge => {
                // Set as slips; left alone it grows out into a thicket.
                let slips = (built / 0.12).min(1.0);
                out.width *= (0.45 + 0.55 * built) * (1.0 + 0.6 * ruin) * slips;
                out.wall_m *= (0.35 + 0.65 * built) * (1.0 + 0.7 * ruin) * slips;
            }
            // Laid course on course from below the ground; given up, it slumps.
            Kind::Quay => out.wall_m = out.wall_m * built * (1.0 - 0.5 * ruin) - 0.6 * (1.0 - built),
            _ => {}
        }
        out
    }

    /// Whether the two are drawn alike.
    fn looks_like(&self, other: &House) -> bool {
        let bare = |h: &House| House { built: 0.0, ruin: 0.0, ..*h };
        self.style() == other.style() && bare(self) == bare(other)
    }

    /// Finished.
    pub(super) fn is_up(&self) -> bool {
        self.built >= 1.0
    }

    /// Not given up.
    pub(super) fn is_sound(&self) -> bool {
        self.ruin < 0.45
    }

    /// The art pixel (m) from which it is drawn on the ground, as a roof among roofs
    /// (`far_roof` in art/ground.wgsl), and no longer traced: about two pixels to its width,
    /// each at a moment of its own.
    pub fn far_px(&self) -> f32 {
        // A fence is all length: it goes by its height.
        let size = if self.kind == Kind::Grown && self.grown == Grown::Fence { self.wall_m } else { self.width };
        size / (1.7 + 0.8 * hash01(self.seed, 5, 42) as f32)
    }

    /// The look packed for the ground: whole numbers a float holds exactly.
    pub fn far_style(&self) -> f32 {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 15.0).round() as u32;
        (self.roof as u32
            | (self.wall as u32) << 2
            | q(1.0 - self.built) << 4
            | q(self.ruin) << 8
            | q(self.age) << 12
            | (self.seed & 15) << 16
            | u32::from(self.trim.wash) << 20
            | u32::from(self.trim.shade) << 22) as f32
    }

    /// The look packed for the shader (art/houses.wgsl `house_style`).
    pub fn style(&self) -> u32 {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 15.0).round() as u32;
        let part = |v: f32| (v.clamp(0.0, 1.0) * 127.0).round() as u32;
        let made = if self.kind == Kind::Grown { self.grown as u32 } else { self.roof as u32 | (self.wall as u32) << 2 };
        self.kind as u32
            | made << 3
            | (self.chimney as u32) << 7
            | (self.door as u32) << 8
            | q(self.hip) << 9
            | q(self.age) << 13
            | part(1.0 - self.built) << 17
            | part(self.ruin) << 24
    }
}

/// Keep in step with `PLOT_*` in art/ground.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlotKind {
    Yard = 1,
    Garden = 2,
    /// Open common ground: grazed, and trodden bare in the middle.
    Green = 3,
    /// A building's exact footprint, for contact shade on the ground around its walls.
    Footprint = 4,
    /// Farmland, worked as its `look` says.
    Field = 5,
    /// The whole plot behind its hedge: grazed grass.
    Toft = 6,
    /// Setts: a promenade, a paved square or market.
    Paved = 7,
    /// Trodden bank between a street and the water it runs beside. Rect-local -y is the street.
    Bank = 8,
}

/// An oriented rectangle painted onto the ground.
#[derive(Debug, Clone, PartialEq)]
pub struct Plot {
    pub pos: DVec2,
    pub yaw: f32,
    pub half: [f32; 2],
    pub kind: PlotKind,
    pub span: Span,
    /// How much of it is there, 0 to 1: it spreads, and is lost, patch by patch.
    pub amount: f32,
    /// Of a field: its `Farm`, a random number and how far it is reaped (`farm_look` in
    /// art/farms.wgsl).
    pub look: u32,
    /// Of a field: the sides of its outline, as the angle each faces and its distance from `pos`,
    /// in the plot's own frame. The nearest comes first and has the gate.
    pub sides: Vec<[f32; 2]>,
}

impl Plot {
    /// It as it lies where `on` says, over what it leaves bare.
    fn at(&self, on: &Standing) -> impl Iterator<Item = Plot> {
        let rise = match self.kind {
            PlotKind::Footprint => 0.04,
            PlotKind::Field => 0.2,
            _ => 0.1,
        };
        let up = if self.span.from < 0.0 { 1.0 } else { (on.level - self.span.from) / rise };
        let there = up.min((self.span.until - on.level) / 0.05).min(on.built).clamp(0.0, 1.0);
        // Beds and yards that nobody treads grass over, and strips fall fallow.
        let kept = |from: f32, to: f32| ((on.condition - from) / (to - from)).clamp(0.0, 1.0);
        let kept = match self.kind {
            PlotKind::Garden => kept(0.65, 0.9) * on.under.filter(|(r, _)| r.distance(self.pos) == 0.0).map_or(1.0, |u| 1.0 - (u.1 * 5.0).min(1.0)),
            PlotKind::Yard => kept(0.3, 0.6),
            PlotKind::Field => kept(0.4, 0.8),
            _ => 1.0,
        };
        let fallow = Plot { look: self.look & !15 | Farm::Pasture as u32, amount: there, ..self.clone() };
        let fallow = (self.kind == PlotKind::Field && kept < 1.0).then_some(fallow);
        fallow.into_iter().chain([Plot { amount: there * kept, ..self.clone() }]).filter(|p| p.amount > 0.0)
    }
}

/// What grazes a pasture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stock {
    Sheep,
    Cattle,
}

/// What a parcel is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// A household's plot: a house, its outbuildings and its garden.
    Residential,
    /// Stalls on open ground, and in time a covered market.
    Market,
    /// The common ground at the middle, with its well and hall.
    Square,
    /// Worked in one of many ways (`Farm`), in time with ricks and a barn.
    Farmland,
    /// Fenced grass with a barn, and in time a flock on it.
    Pasture,
    /// Fruit trees in rows, with a barn.
    Orchard,
    /// A stone church with a tower, in its own hedged yard.
    Church,
    /// A woodcutter's hut, with an open shed and stacked timber.
    Woodcutter,
    /// A huntsman's lodge, with a smokehouse and a fenced run for the dogs.
    Huntsman,
    /// The same lodge, and a landing stage at the water where there is some near.
    Fishery,
    /// A household's plot whose cottage makes way for a house of two storeys.
    Townhouse,
    /// A tiled shop with a stall before it, and a domed oven of its own that always smokes.
    Bakery,
    /// A stone brewhouse, a malt kiln with a tall pointed roof, and a row or two of hops.
    Brewery,
    /// A long inn of two storeys, set back behind a paved court with awnings.
    Alehouse,
    /// A pit cut in steps into the ground, with stacks of dressed stone. On a field or a plot.
    Quarry,
    /// An open shop front under an upper storey, and stacks of what is worked behind it.
    Workshop,
    /// A shaft under its windlass, a tall headhouse, and heaps of spoil. On a field or a plot.
    Mine,
    /// A low slated forge with a tall smoking stack, and an open shed.
    Blacksmith,
    /// A timbered hall under slate with a little bell tower at its end, behind a paved yard.
    Schoolhouse,
    /// A thatched barn, an open shed for the press, casks, and a few apple trees behind.
    CiderPress,
    /// A guild hall, that gets wings, arcades and a bell tower as it becomes a town hall.
    Hall,
    /// A field given up for a paved lane and the small plots along it (`lay_small_plots`).
    Urban,
}

impl Purpose {
    /// A family lives there.
    pub(super) fn is_home(self) -> bool {
        matches!(self, Purpose::Residential | Purpose::Townhouse)
    }
}

/// What a parcel of the game is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteKind {
    /// A plot along a street.
    Plot,
    /// Open land.
    Field,
    /// By water that carries boats, for a dock (settlement/docks.rs).
    Shore,
}

/// A parcel the game can build on.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    /// Its number, for `Settlement::set_parcel`.
    pub parcel: usize,
    pub kind: SiteKind,
    /// For one of a field's small plots: that field.
    pub within: Option<usize>,
    pub middle: DVec2,
    /// The corners of its land, in turn.
    pub outline: Vec<DVec2>,
    /// The land left over behind a house if one stands there, in square metres before
    /// `HOUSE_SCALE`. None for a field.
    pub spare_m2: f64,
}

impl Site {
    pub fn is_field(&self) -> bool {
        self.kind == SiteKind::Field
    }
}

/// What a household has behind its house.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behind {
    /// Beds of vegetables in a fence.
    Garden,
    /// A few sheep in a fence.
    Pen,
    FruitTrees,
    Brewhouse,
    Smithy,
    CraftShop,
}

impl Behind {
    #[cfg(test)]
    const ALL: [Self; 6] = [Self::Garden, Self::Pen, Self::FruitTrees, Self::Brewhouse, Self::Smithy, Self::CraftShop];

    /// What it is a small one of, and if that is a farm, which.
    fn as_parcel(self) -> (Purpose, Farm) {
        match self {
            Behind::Brewhouse => (Purpose::Brewery, Farm::Garden),
            Behind::Smithy => (Purpose::Blacksmith, Farm::Garden),
            Behind::CraftShop => (Purpose::Workshop, Farm::Garden),
            Behind::Garden => (Purpose::Farmland, Farm::Garden),
            Behind::Pen => (Purpose::Pasture, Farm::Pasture),
            Behind::FruitTrees => (Purpose::Orchard, Farm::Orchard),
        }
    }
}

/// What the game holds for a parcel: all that ever needs saving or sending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParcelState {
    pub purpose: Purpose,
    /// How far it is built up, in percent: 0 is unused ground. Only halls and churches are more than
    /// finished ([`GOVERNORS_LEVEL`], [`PALACE_LEVEL`], [`CATHEDRAL_LEVEL`]). The green of a village
    /// in the game is at [`GREEN_LEVEL`], and at [`GRANARY_LEVEL`] with a royal granary.
    pub level: u8,
    /// How well it is kept, in percent: 100 is sound, 0 has gone to ruin.
    pub condition: u8,
    /// Of a home: what is behind it, and how far that has come, in percent.
    pub yard: Option<(Behind, u8)>,
}

impl ParcelState {
    /// A parcel in good repair.
    pub fn sound(purpose: Purpose, level: u8) -> Self {
        Self { purpose, level, condition: 100, yard: None }
    }

    /// The level it is drawn at, 0 to 1. A townhouse starts from a finished cottage.
    fn drawn_level(&self) -> f32 {
        let level = f32::from(self.level) / 100.0;
        if self.purpose == Purpose::Townhouse && self.level > 0 { COTTAGE_AT + (1.0 - COTTAGE_AT) * level } else { level }
    }
}

/// The level at which a cottage and what goes with it are finished, and nothing has begun to
/// take its place (`build_home`).
const COTTAGE_AT: f32 = 0.45;

/// The level at which the timber brought for a townhouse is used up.
const TIMBER_UNTIL: f32 = 0.9;

/// The least a yard behind a house measures either way (m).
const LEAST_YARD_M: f64 = 8.0 * HOUSE_SCALE;

/// Things that stand on the ground and marks upon it, drawn together.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pieces {
    houses: Vec<House>,
    plots: Vec<Plot>,
}

/// Pieces, and how far along the ground they are on has come: what is drawn follows from this.
struct Standing<'a> {
    pieces: &'a Pieces,
    /// Of the parcel, or for what a whole town shares, how much of a town it is.
    level: f32,
    condition: f32,
    /// How far the works as a whole have come (a bridge as the street gets to it).
    built: f32,
    /// The yard laid out over part of it, and how far that has come.
    under: Option<(Rect, f32)>,
}

impl Standing<'_> {
    fn houses(&self) -> Vec<House> {
        let held = self.pieces.houses.iter().filter(|h| h.span.holds(self.level));
        held.map(|h| h.at(self)).collect()
    }

    fn plots(&self) -> Vec<Plot> {
        let held = self.pieces.plots.iter().filter(|p| p.span.holds(self.level));
        held.flat_map(|p| p.at(self)).collect()
    }
}

/// A place where what is drawn has changed (`Settlement::take_changes`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Change {
    /// The box round all of it, as it was and as it is (m).
    pub lo: DVec2,
    pub hi: DVec2,
    /// How high it stands (m).
    pub height_m: f32,
    /// Marks on the ground are among it.
    pub marks: bool,
    /// The art pixel (m) from which some of its houses are drawn on the ground (`House::far_px`).
    pub far_px: f32,
}

impl Change {
    fn none() -> Self {
        Self { lo: DVec2::MAX, hi: DVec2::MIN, height_m: 0.0, marks: false, far_px: f32::MAX }
    }

    fn is_none(&self) -> bool {
        self.lo.x > self.hi.x
    }

    fn take_in(&mut self, at: DVec2, r: f64) {
        self.lo = self.lo.min(at - r);
        self.hi = self.hi.max(at + r);
    }

    /// Of the ground along some points.
    pub fn along(points: &[DVec2]) -> Option<Self> {
        let mut out = Self { marks: true, ..Self::none() };
        points.iter().for_each(|p| out.take_in(*p, 0.0));
        (!out.is_none()).then_some(out)
    }

    /// What differs between two states of one thing.
    fn between(was: &Drawn, is: &Drawn) -> Option<Self> {
        let mut out = Self::none();
        for h in apart(&was.houses, &is.houses, House::looks_like) {
            out.take_in(h.pos, f64::from(h.length.hypot(h.width)) * 0.5);
            out.height_m = out.height_m.max(h.wall_m + h.roof_m);
            out.far_px = out.far_px.min(h.far_px());
        }
        for p in apart(&was.plots, &is.plots, Plot::eq) {
            out.take_in(p.pos, f64::from(p.half[0].hypot(p.half[1])));
            out.marks = true;
        }
        (!out.is_none()).then_some(out)
    }
}

/// What is drawn of a parcel, or of something that a town shares.
#[derive(Default)]
struct Drawn {
    houses: Vec<House>,
    plots: Vec<Plot>,
}

impl Drawn {
    fn of<'a>(all: impl Iterator<Item = Standing<'a>>) -> Self {
        let mut out = Self::default();
        for on in all {
            out.houses.extend(on.houses());
            out.plots.extend(on.plots());
        }
        out
    }
}

/// Those of two lists that are not alike: all of both once they are not of one length.
fn apart<'a, T>(a: &'a [T], b: &'a [T], alike: impl Fn(&T, &T) -> bool) -> Vec<&'a T> {
    if a.len() != b.len() {
        return a.iter().chain(b).collect();
    }
    a.iter().zip(b).filter(|(a, b)| !alike(a, b)).flat_map(|(a, b)| [a, b]).collect()
}

/// A parcel as it is drawn: on its way to its `ParcelState`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shown {
    purpose: Purpose,
    level: f32,
    condition: f32,
}

/// Moves `now` to `goal`: `rate` a second, and the more there is to do the faster. True if it
/// had to move.
fn glide(now: &mut f32, goal: f32, rate: f32, dt: f32) -> bool {
    let gap = goal - *now;
    let step = dt * (rate + 0.5 * gap.abs());
    *now = if gap.abs() <= step { goal } else { *now + step.copysign(gap) };
    gap != 0.0
}

/// A piece of ground with one use. Rect-local -y is its front.
#[derive(Debug, Clone, PartialEq)]
pub struct Parcel {
    pub(super) rect: Rect,
    /// First plot of its row: it also hedges its near side.
    first: bool,
    /// Houses along this side of this street stand gable end to the street.
    gable_on: bool,
    /// Where it fronts a street: which, and the furthest point of it that it needs.
    street: Option<(usize, usize)>,
    /// Where the hall stands, for the square.
    hall: Option<Rect>,
    /// For a field: the street it is reached from over dry ground, and the point of it.
    pub(super) way_in: Option<(usize, usize)>,
    /// For a field: the lane through it if it is urbanised, and the stretch of that with plots.
    lane: Option<(usize, [DVec2; 2])>,
    /// Where a fishery's landing stage would lie, and along which way.
    pub(super) dock: Option<(DVec2, f64)>,
    /// A field left to grass, for these (citizens_flock.rs).
    grass: Option<Stock>,
    pub(super) seed: u32,
    /// The seed of its village, which has ways of building of its own.
    village: u32,
    /// How it is worked, as farmland.
    farm: Farm,
    /// The corners of a farm's land about the middle of `rect`, in its frame and in turn, and
    /// whether this farm puts up the hedge or fence from each to the next. Empty where the rect is all of it.
    /// The gate is in the first side.
    land: Vec<(DVec2, bool)>,
    /// House plots its land runs up to. It reaches in under them, and ends at their hedges.
    against: Vec<Rect>,
    /// How far the settlement has grown, 0 to 1, when it is first used if it grows by itself.
    taken: f32,
    /// Parcels drawn together, for culling: the ground tests their box first.
    cluster: u32,
    pub(super) state: ParcelState,
    shown: Shown,
    /// All that the purpose shown ever puts on it, at every level.
    pieces: Pieces,
    /// What is behind the house, or was and is not all cleared away: a small farm or workshop.
    yard: Option<Box<Parcel>>,
    /// It is such a yard itself.
    is_yard: bool,
    /// Of a yard: the buildings it lies among, where nothing grows.
    walls: Vec<Rect>,
}

impl Parcel {
    fn new(rect: Rect, purpose: Purpose, taken: f32, cluster: u32, seed: u32) -> Self {
        let state = ParcelState::sound(purpose, 0);
        let shown = Shown { purpose, level: 0.0, condition: 1.0 };
        let (street, hall, pieces) = (None, None, Pieces::default());
        // What is ploughed up among the houses is small.
        let farm = [Farm::Garden, Farm::Orchard, Farm::Strips, Farm::Pasture][(hash01(seed, 0, 95) * 4.0) as usize];
        Self { rect, first: true, gable_on: false, street, hall, way_in: None, lane: None, dock: None, grass: None, seed, village: 0, farm, land: Vec::new(), against: Vec::new(), taken, cluster, state, shown, pieces, yard: None, is_yard: false, walls: Vec::new() }
    }

    /// The sides of its land in its own frame: outward, distance from the middle.
    fn sides(&self) -> Vec<(DVec2, f64)> {
        let h = self.rect.half;
        if self.land.is_empty() {
            return vec![(DVec2::NEG_Y, h.y), (DVec2::X, h.x), (DVec2::Y, h.y), (DVec2::NEG_X, h.x)];
        }
        let next = self.land.iter().cycle().skip(1);
        self.land.iter().zip(next).map(|(a, b)| side(a.0, b.0)).collect()
    }

    /// How far (own frame) `q` lies inside its land, below 0 outside.
    fn inside(&self, q: DVec2) -> f64 {
        self.sides().iter().map(|(n, d)| d - q.dot(*n)).fold(f64::MAX, f64::min)
    }

    /// Somewhere on it: `x` and `y` run from -1 to 1 along its rect, drawn in to its land.
    pub(super) fn spot(&self, x: f64, y: f64) -> DVec2 {
        let q = self.fit(DVec2::new(x, y) * self.rect.half, self.rect.half.min_element() * 0.15);
        let q = self.drawn_in(q, 3.0);
        self.rect.at(q.x, q.y)
    }

    /// Whether a place (own frame) is `room` clear of the house plots it runs up to.
    fn is_free(&self, q: DVec2, room: f64) -> bool {
        let p = self.rect.at(q.x, q.y);
        !self.against.iter().any(|r| r.holds(p, room))
    }

    /// `q` brought in towards the middle until it is free.
    fn drawn_in(&self, q: DVec2, room: f64) -> DVec2 {
        (0..10).map(|k| q * (1.0 - f64::from(k) / 10.0)).find(|q| self.is_free(*q, room)).unwrap_or(DVec2::ZERO)
    }

    /// Whether it puts up the boundary nearest to a place.
    fn puts_up(&self, p: DVec2) -> bool {
        let d = p - self.rect.c;
        let a = unit(self.rect.yaw);
        let q = DVec2::new(d.dot(a), d.dot(a.perp()));
        let sides = self.sides().into_iter().zip(&self.land).map(|((n, d), l)| (d - q.dot(n), l.1));
        sides.min_by(|a, b| a.0.total_cmp(&b.0)).is_some_and(|s| s.1)
    }

    /// The middle of the side with the gate (art/farms.wgsl): the first of a farm's.
    fn gate(&self) -> DVec2 {
        let sides = self.sides();
        let near = sides.iter().min_by(|a, b| a.1.total_cmp(&b.1));
        let side = if self.land.is_empty() { near } else { sides.first() };
        side.map_or(DVec2::ZERO, |(n, d)| *n * *d)
    }

    /// `q` (own frame) brought in towards the middle until it is `room` inside.
    fn fit(&self, q: DVec2, room: f64) -> DVec2 {
        let over = self.sides().iter().map(|(n, d)| q.dot(*n) / (d - room).max(0.5)).fold(1.0, f64::max);
        q / over
    }

    /// How far a place is from its land.
    pub(super) fn distance(&self, p: DVec2) -> f64 {
        let a = unit(self.rect.yaw);
        let d = p - self.rect.c;
        (-self.inside(DVec2::new(d.dot(a), d.dot(a.perp())))).max(0.0)
    }

    fn in_use(&self) -> bool {
        self.state.level > 0
    }

    /// What grazes it, if it is pasture and not ploughed. The game's animal farms keep sheep.
    pub(super) fn stock(&self) -> Option<Stock> {
        match self.shown.purpose {
            Purpose::Pasture => Some(self.grass.unwrap_or(Stock::Sheep)),
            Purpose::Farmland => self.grass,
            _ => None,
        }
    }

    /// There is a flock on it: not before the game's animal farms are finished.
    pub(super) fn has_flock(&self) -> bool {
        self.stock().is_some() && self.is_shown() && (self.shown.purpose != Purpose::Pasture || self.is_whole())
    }

    /// Built up all the way, as drawn.
    pub(super) fn is_whole(&self) -> bool {
        self.shown.level >= 1.0
    }

    /// What is behind the house.
    pub(super) fn yard(&self) -> Option<&Parcel> {
        self.yard.as_deref()
    }

    fn spare_m2(&self) -> f64 {
        self.spare_land().map_or(0.0, |(r, _)| r.half.element_product() * 4.0 / (HOUSE_SCALE * HOUSE_SCALE))
    }

    /// What it is drawn as.
    pub(super) fn drawn_as(&self) -> Purpose {
        self.shown.purpose
    }

    /// In use, as drawn.
    pub(super) fn is_shown(&self) -> bool {
        self.shown.level > 0.0
    }

    /// Whether it is drawn as its state has it, and `ease` has nothing to do.
    fn is_at_rest(&self) -> bool {
        let same = self.shown.purpose == self.state.purpose && self.shown.level == self.state.drawn_level();
        let kept = self.shown.level <= 0.0 || self.shown.condition == f32::from(self.state.condition) / 100.0;
        same && kept && self.yard.as_ref().is_none_or(|y| y.is_at_rest() && (y.in_use() || y.is_shown()))
    }

    /// What is on it, its yard's things last.
    fn standing(&self) -> impl Iterator<Item = Standing<'_>> {
        let used = std::iter::once(self).chain(self.yard.as_deref()).filter(|p| p.is_shown());
        used.map(|p| Standing { pieces: &p.pieces, level: p.shown.level, condition: p.shown.condition, built: 1.0, under: p.yard().map(|y| (y.rect, y.shown.level)) })
    }

    /// Moves what is drawn on towards its state, `dt` seconds' worth. True if it changed. For
    /// a new purpose the old pieces are cleared away first.
    fn ease(&mut self, dt: f32) -> bool {
        let tended = self.yard.as_mut().is_some_and(|y| y.ease(dt));
        self.yard.take_if(|y| !y.in_use() && !y.is_shown());
        self.ease_own(dt) || tended
    }

    fn ease_own(&mut self, dt: f32) -> bool {
        let homes = self.shown.purpose.is_home() && self.state.purpose.is_home();
        let swapped = homes && self.shown.purpose != self.state.purpose && self.shown.level <= COTTAGE_AT + 0.01;
        if swapped {
            // The cottage is the same in both, and stays while the house is built.
            self.shown.purpose = self.state.purpose;
            self.build();
        }
        let same = self.shown.purpose == self.state.purpose;
        let goal = if same { self.state.drawn_level() } else { 0.0 };
        let mut moved = glide(&mut self.shown.level, goal, 0.06, dt) || swapped;
        let condition = f32::from(self.state.condition) / 100.0;
        if self.shown.level > 0.0 {
            if same {
                moved |= glide(&mut self.shown.condition, condition, 0.1, dt);
            }
        } else {
            self.shown.condition = condition; // nothing stands to show it
            // What was behind the last house goes first.
            if !same && self.yard.as_ref().is_none_or(|y| y.in_use()) {
                self.shown.purpose = self.state.purpose;
                self.build();
                moved = true;
            }
        }
        moved
    }

    /// The land that whatever house stands here leaves free behind it: the largest rect clear of
    /// everything a home ever has there, now or as a townhouse. Nothing if there is none.
    fn spare_land(&self) -> Option<(Rect, Vec<Rect>)> {
        let s = HOUSE_SCALE;
        let h = self.rect.half;
        let along = unit(self.rect.yaw);
        // As the yard's own boundary sees it, which strays with the land.
        let own = |p: DVec2| self.bent(DVec2::new((p - self.rect.c).dot(along), (p - self.rect.c).dot(along.perp())));
        let mut taken: Vec<(DVec2, DVec2)> = Vec::new();
        let mut walls = Vec::new();
        let mut behind = -h.y;
        for purpose in [Purpose::Residential, Purpose::Townhouse] {
            let mut out = Pieces::default();
            build_home(&mut out, &Self { shown: Shown { purpose, ..self.shown }, ..self.clone() });
            for b in out.houses.iter().filter(|b| b.kind == Kind::Building) {
                let r = Rect { c: b.pos, yaw: f64::from(b.yaw), half: DVec2::new(f64::from(b.length), f64::from(b.width)) * 0.5 };
                let corners = r.corners().map(own);
                let (lo, hi) = corners.iter().fold((DVec2::MAX, DVec2::MIN), |(lo, hi), q| (lo.min(*q), hi.max(*q)));
                if b.door && b.chimney {
                    behind = behind.max(hi.y + 2.0 * s);
                }
                walls.push(r);
                // A townhouse's timber is only there while it is built.
                if b.span.until != TIMBER_UNTIL {
                    taken.push((lo - s, hi + s));
                }
            }
        }
        let (lo, hi) = (DVec2::new(-h.x + 1.6 * s, behind), h - 1.8 * s);
        let edges = |of: fn(DVec2) -> f64| {
            let within = taken.iter().flat_map(|(a, b)| [of(*a), of(*b)]).filter(|v| *v > of(lo) && *v < of(hi));
            let mut all: Vec<f64> = within.chain([of(lo), of(hi)]).collect();
            all.sort_by(f64::total_cmp);
            all
        };
        let pairs = |all: Vec<f64>| -> Vec<(f64, f64)> {
            all.iter().enumerate().flat_map(|(i, a)| all[i + 1..].iter().map(move |b| (*a, *b))).collect()
        };
        let (xs, ys) = (pairs(edges(|q| q.x)), pairs(edges(|q| q.y)));
        let all = xs.iter().flat_map(|x| ys.iter().map(move |y| (DVec2::new(x.0, y.0), DVec2::new(x.1, y.1))));
        let free = all.filter(|(a, b)| {
            (*b - *a).min_element() > LEAST_YARD_M && taken.iter().all(|(c, d)| b.x <= c.x || d.x <= a.x || b.y <= c.y || d.y <= a.y)
        });
        let area = |(a, b): &(DVec2, DVec2)| (*b - *a).element_product();
        let (a, b) = free.max_by(|a, b| area(a).total_cmp(&area(b)))?;
        let c = (a + b) * 0.5;
        Some((Rect { c: self.rect.at(c.x, c.y), yaw: self.rect.yaw, half: (b - a) * 0.5 }, walls))
    }

    /// Lays out what is behind the house as its state has it.
    fn lay_yard(&mut self) {
        let Some((what, level)) = self.state.yard.filter(|_| self.state.purpose.is_home()) else {
            if let Some(y) = &mut self.yard {
                y.state.level = 0;
            }
            return;
        };
        if self.yard.is_none() {
            let Some((rect, walls)) = self.spare_land() else { return };
            let h = rect.half;
            // Its gate is towards the house.
            let corners = [DVec2::new(-h.x, -h.y), DVec2::new(h.x, -h.y), h, DVec2::new(-h.x, h.y)];
            let mut y = Self::new(rect, what.as_parcel().0, 0.0, self.cluster, self.seed ^ 0x9A5D);
            y.is_yard = true;
            y.walls = walls;
            y.land = corners.map(|q| (q, true)).to_vec();
            y.farm = what.as_parcel().1;
            y.build();
            self.yard = Some(Box::new(y));
        }
        if let Some(y) = &mut self.yard {
            let (purpose, farm) = what.as_parcel();
            y.farm = farm;
            y.state = ParcelState::sound(purpose, level.clamp(1, 100));
        }
    }

    fn build(&mut self) {
        let mut out = Pieces::default();
        match self.shown.purpose {
            Purpose::Brewery | Purpose::Blacksmith | Purpose::Workshop if self.is_yard => build_small_works(&mut out, self),
            Purpose::Residential | Purpose::Townhouse => build_home(&mut out, self),
            Purpose::Market => build_market(&mut out, self),
            Purpose::Square => build_square(&mut out, self),
            Purpose::Farmland => build_farmland(&mut out, self),
            Purpose::Pasture => {
                let land = self.land.iter().map(|(at, _)| (*at, true)).collect();
                build_farmland(&mut out, &Self { grass: self.stock(), farm: Farm::Pasture, land, ..self.clone() });
            }
            Purpose::Orchard => {
                // Behind a house the plot's own hedge does.
                let land = self.land.iter().map(|(at, ours)| (*at, *ours && !self.is_yard)).collect();
                build_farmland(&mut out, &Self { grass: None, farm: Farm::Orchard, land, ..self.clone() });
            }
            Purpose::Church => build_church(&mut out, &self.rect, self.seed),
            Purpose::Woodcutter => build_woodcutter(&mut out, self),
            Purpose::Huntsman => build_huntsman(&mut out, self),
            Purpose::Fishery => {
                if let Some((at, yaw)) = self.dock {
                    let stage = landing_stage(at, yaw, self.seed);
                    // Its shade, in which nothing grows up through the planks.
                    let half = [stage.length * 0.5, stage.width * 0.5];
                    out.plots.push(Plot { pos: at, yaw: stage.yaw, half, kind: PlotKind::Footprint, span: stage.span, amount: 1.0, look: 0, sides: Vec::new() });
                    out.houses.push(stage);
                }
            }
            Purpose::Bakery => build_bakery(&mut out, self),
            Purpose::Brewery => build_brewery(&mut out, self),
            Purpose::Alehouse => build_alehouse(&mut out, self),
            Purpose::Quarry => build_quarry(&mut out, self),
            Purpose::Workshop => build_workshop(&mut out, self),
            Purpose::Mine => build_mine(&mut out, self),
            Purpose::Blacksmith => build_blacksmith(&mut out, self),
            Purpose::Schoolhouse => build_schoolhouse(&mut out, self),
            Purpose::CiderPress => build_cider_press(&mut out, self),
            Purpose::Hall => build_guild_hall(&mut out, self),
            Purpose::Urban => {
                if let Some((_, [a, b])) = self.lane {
                    let lane = Rect { c: a.lerp(b, 0.5), yaw: angle(b - a), half: DVec2::new(a.distance(b) * 0.5, STREET_HALF_M) };
                    push_ground(&mut out, &lane, PlotKind::Paved, DVec2::ZERO, lane.half, 0.3);
                }
            }
        }
        let ground = |h: &House| Rect { c: h.pos, yaw: f64::from(h.yaw), half: DVec2::new(f64::from(h.length), f64::from(h.width)) * 0.5 };
        out.houses.retain(|h| !self.walls.iter().any(|w| w.overlaps(&ground(h), 0.0)));
        self.pieces = out;
    }
}

/// A street, drawn as far as anything in use along it needs.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Street {
    pub(super) points: Vec<DVec2>,
    over: Vec<bool>,
    /// The point it always reaches: the main street goes to the water, and over it.
    least: usize,
    /// A road leaves by it.
    way_out: bool,
    /// It goes into a field, for when that is urbanised. No road leaves by it.
    in_field: bool,
    /// The street it leaves, and the point it leaves it at.
    pub(super) leaves: Option<(usize, usize)>,
    /// The trodden bank beside it, with the point each stretch leads to.
    banks: Vec<(usize, Plot)>,
    reach: usize,
    /// How far it is drawn, in points: on its way to `reach`.
    drawn: f32,
}

impl Street {
    /// The last point it can be walked to, as drawn.
    pub(super) fn walked(&self) -> usize {
        self.drawn as usize
    }
}

/// A bridge that carries a street to its point `at`: timber at first, stone in a town.
#[derive(Debug, Clone, PartialEq)]
struct Crossing {
    street: usize,
    at: usize,
    pieces: Pieces,
    /// How far it is put up, as drawn.
    built: f32,
}

/// How far a settlement that grows by itself has grown when its last plot is taken.
const FULL_AT: f32 = 0.85;

/// A settlement in outline.
#[cfg_attr(not(feature = "ui"), allow(dead_code))]
pub struct Plan {
    pub green: Vec<DVec2>,
    pub streets: Vec<Vec<DVec2>>,
    /// The plots along the streets.
    pub plots: Vec<Vec<DVec2>>,
    /// The places for docks, with the way to each.
    pub docks: Vec<(Vec<DVec2>, Vec<DVec2>)>,
    pub fields: Vec<Vec<DVec2>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settlement {
    pub hearth: DVec2,
    streets: Vec<Street>,
    crossings: Vec<Crossing>,
    /// One per riverside street.
    promenades: Vec<Pieces>,
    /// The square, then the plots in their rows (`rows` of them), then the fields (`tilled`), then
    /// the small plots in those, if the game plays it.
    parcels: Vec<Parcel>,
    rows: usize,
    tilled: usize,
    /// How much of a town it is, 0 to 1: the share of its plots in use.
    size: f32,
    /// `size` as drawn.
    shown_size: f32,
    /// Roads are shown (`show_ways_out`).
    ways_out: bool,
    /// The big tree on the green.
    pub landmark_tree: Option<DVec2>,
    /// Points along the streams among it, with their half-widths.
    streams: Vec<(DVec2, f64)>,
    /// The game builds it up (`clear_for_game`): a path is worn to every field in use.
    pub(super) played: bool,
    /// Who lives here, if the game says. If not, a few to every home.
    pub(super) folk: Option<Vec<Folk>>,
    changes: Vec<Change>,
    /// Something changed while it was too far off to be drawn.
    pub(super) missed: bool,
}

impl Settlement {
    /// Changes one parcel; unknown ones are ignored. The picture follows as it is eased.
    pub fn set_parcel(&mut self, parcel: usize, state: ParcelState) {
        let Some(p) = self.parcels.get_mut(parcel) else { return };
        p.state = ParcelState { level: state.level.min(PALACE_LEVEL), condition: state.condition.min(100), ..state };
        p.lay_yard();
        self.join_up();
    }

    /// Empties it for the game to build up: a market about the well at the middle, plots along the streets
    /// and cornfields round them, all unused. Returns what can be built on, the nearest first.
    pub fn clear_for_game(&mut self) -> Vec<Site> {
        let rows = self.rows;
        self.played = true;
        for (i, p) in self.parcels.iter_mut().enumerate() {
            p.state = match i {
                0 => ParcelState::sound(Purpose::Square, GREEN_LEVEL),
                i if i <= rows => ParcelState::sound(Purpose::Residential, 0),
                _ => ParcelState::sound(Purpose::Farmland, 0),
            };
            if i == 0 {
                p.hall = None; // nobody has built one
                p.build();
            } else if i > rows {
                p.grass = None;
                p.farm = [Farm::Strips, Farm::Closes, Farm::Grain][(hash01(p.seed, 0, 96) * 3.0) as usize];
                p.build();
            }
        }
        self.landmark_tree = None; // it hides the market
        self.hold_market();
        self.join_up();
        self.settle();
        let mut order: Vec<usize> = (1..self.parcels.len()).collect();
        order.sort_by(|a, b| self.parcels[*a].taken.total_cmp(&self.parcels[*b].taken));
        let site = |parcel: usize| {
            let p = &self.parcels[parcel];
            let outline = if p.land.is_empty() {
                p.rect.corners().to_vec()
            } else {
                p.land.iter().map(|(q, _)| p.rect.at(q.x, q.y)).collect()
            };
            Site { parcel, kind: if parcel > rows { SiteKind::Field } else { SiteKind::Plot }, within: None, middle: p.rect.c, outline, spare_m2: if parcel > rows { 0.0 } else { p.spare_m2() } }
        };
        order.into_iter().map(site).collect()
    }

    /// Paves the green and sets up stalls along its sides, that sell towards the middle. They keep
    /// clear of every street, drawn or not, since the roads to other villages come in by those. Some
    /// make way for a royal granary, if there is one.
    fn hold_market(&mut self) {
        let s = HOUSE_SCALE;
        let (length, width) = (3.3 * s, 2.5 * s);
        let green = &self.parcels[0];
        let (on, seed) = (green.rect, green.seed);
        let half = on.half.max(DVec2::new(12.0, 6.5) * s);
        let row = half.y - width * 0.5 - 0.8 * s;
        let end = half.x - width * 0.5 - 0.8 * s;
        // Where each stands, how it is turned and the side it sells from.
        let along = (-3..=3).map(|k| f64::from(k) * 4.4 * s).filter(|x| x.abs() + length < end);
        let mut places: Vec<(DVec2, f64, f32)> = along.flat_map(|x| [(DVec2::new(x, -row), 0.0, 1.0), (DVec2::new(x, row), 0.0, -1.0)]).collect();
        for y in [-2.3 * s, 2.3 * s] {
            let turn = std::f64::consts::FRAC_PI_2;
            places.extend([(DVec2::new(-end, y), turn, -1.0), (DVec2::new(end, y), turn, 1.0)]);
        }
        let well: Vec<DVec2> = green.pieces.houses.iter().map(|h| h.pos).collect();
        let is_free = |at: DVec2| {
            let far = |p: &DVec2, m: f64| p.distance(at) > m;
            self.streets.iter().flat_map(|t| &t.points).all(|p| far(p, 3.6 * s))
                && self.streams.iter().all(|(p, hw)| far(p, hw + 4.0 * s))
                && self.parcels[1..].iter().all(|p| p.distance(at) > 2.0 * s)
                && well.iter().chain(&self.landmark_tree).all(|p| far(p, 4.2 * s))
                && far(&self.hearth, 5.5 * s)
        };
        let granary = self.granary_site();
        let mut stalls = Pieces::default();
        for (k, (at, turn, door_side)) in (0u32..).zip(places) {
            let r = |salt: u32| hash01(seed, k, 110 + salt) - 0.5;
            let at = at + DVec2::new(r(0), r(1)) * 0.7 * s;
            if !is_free(on.at(at.x, at.y)) {
                continue;
            }
            let v = Volume { x: at.x, y: at.y, turn: turn + r(2) * 0.16, length, width, wall: (2.05 + 0.3 * r(3)) * s, pitch: 0.3 };
            let in_its_way = granary.is_some_and(|g| g.overlaps(&Rect { c: on.at(v.x, v.y), yaw: on.yaw + v.turn, half: DVec2::new(length, width) * 0.5 }, 1.0 * s));
            let span = if in_its_way { Span { from: 0.0, until: GRANARY_FROM } } else { PLAIN.span };
            push_volume(&mut stalls, &on, &v, House { kind: Kind::Stall, door_side, span, seed: seed ^ (k + 1).wrapping_mul(0x85EB_CA77), ..PLAIN });
        }
        if let Some(at) = granary {
            push_granary(&mut stalls, &at, self.hearth, seed);
        }
        let green = &mut self.parcels[0].pieces;
        for p in green.plots.iter_mut().filter(|p| p.kind == PlotKind::Paved) {
            p.span = Span::from(0.0);
        }
        green.plots.extend(stalls.plots);
        green.houses.extend(stalls.houses);
    }

    /// Where on the green the royal granary has room, and how it is turned: clear of every street,
    /// of the well and the fire, and of what is played beside them.
    fn granary_site(&self) -> Option<Rect> {
        let s = HOUSE_SCALE;
        let green = &self.parcels[0];
        let on = green.rect;
        let well = green.pieces.houses.iter().find(|h| h.kind == Kind::Well).map(|h| h.pos);
        let game = well.map(|w| self.hearth - (w - self.hearth).normalize_or(DVec2::X) * 20.0);
        let steps: Vec<DVec2> = self.streets.iter().flat_map(|t| t.points.windows(2)).flat_map(|w| [w[0], w[0].lerp(w[1], 0.5), w[1]]).collect();
        let fits = |r: &Rect| {
            let far = |p: DVec2, m: f64| r.distance(p) > m;
            steps.iter().all(|p| far(*p, 2.4 * s))
                && self.streams.iter().all(|(p, hw)| far(*p, hw + 3.0 * s))
                && self.parcels[1..=self.rows].iter().all(|p| !p.rect.overlaps(r, 0.8 * s))
                && self.parcels[self.rows + 1..].iter().all(|p| r.corners().into_iter().all(|c| p.distance(c) > 0.8 * s))
                && well.into_iter().chain(self.landmark_tree).all(|p| far(p, 3.4 * s))
                && far(self.hearth, 4.0 * s)
                && game.is_none_or(|p| far(p, 2.6 * s))
        };
        let quarter = std::f64::consts::FRAC_PI_2;
        for size in GRANARY_SIZES {
            for turn in [0.0, quarter] {
                let half = size * 0.5 * s;
                let reach = on.half - if turn > 0.0 { DVec2::new(half.y, half.x) } else { half };
                let line = |most: f64| (0..=20).map(move |k| most * (1.0 - f64::from(k) * 0.1));
                let all = line(reach.y).flat_map(|y| line(reach.x).map(move |x| DVec2::new(x, y)));
                let all = all.map(|q| Rect { c: on.at(q.x, q.y), yaw: on.yaw + turn, half });
                // As near the fire as may be, so that it stands on the market and not behind it.
                let near = |a: &Rect, b: &Rect| a.c.distance(self.hearth).total_cmp(&b.c.distance(self.hearth));
                if let Some(r) = all.filter(|r| fits(r)).min_by(near) {
                    return Some(r);
                }
            }
        }
        None
    }

    /// Moves what is drawn on towards the state of the parcels, `dt` seconds' worth, so that a
    /// change shows as work being done and never at once. True if anything went on, whether or not
    /// it shows yet (`take_changes`).
    pub fn ease(&mut self, dt: f32) -> bool {
        let mut changes = std::mem::take(&mut self.changes);
        let was: Vec<(usize, Drawn)> =
            self.parcels.iter().enumerate().filter(|(_, p)| !p.is_at_rest()).map(|(k, p)| (k, Drawn::of(p.standing()))).collect();
        let (size, built) = (self.shown_size, self.crossings.iter().map(|c| c.built).collect::<Vec<_>>());
        let worn: Vec<f32> = self.streets.iter().map(|s| s.drawn).collect();
        let moved = self.step(dt);
        changes.extend(was.iter().filter_map(|(k, was)| Change::between(was, &Drawn::of(self.parcels[*k].standing()))));
        let shared = |pieces, level, built| Drawn::of(std::iter::once(Standing { pieces, level, condition: 1.0, built, under: None }));
        let crossings = self.crossings.iter().zip(built).map(|(c, was)| (&c.pieces, was, c.built));
        for (pieces, was, is) in crossings.chain(self.promenades.iter().map(|p| (p, 1.0, 1.0))) {
            if size != self.shown_size || was != is {
                changes.extend(Change::between(&shared(pieces, size, was), &shared(pieces, self.shown_size, is)));
            }
        }
        for (s, was) in self.streets.iter().zip(worn).filter(|(s, was)| s.drawn != *was) {
            let (from, to) = (was.min(s.drawn) as usize, was.max(s.drawn).ceil() as usize);
            let mut change = Change::along(&s.points[from..=to]);
            for (_, bank) in s.banks.iter().filter(|b| (from..=to + 1).contains(&b.0)) {
                if let Some(c) = &mut change {
                    c.take_in(bank.pos, f64::from(bank.half[0].hypot(bank.half[1])));
                }
            }
            changes.extend(change);
        }
        self.changes = changes;
        moved
    }

    /// Where what is drawn has changed since this was last asked.
    pub(super) fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    fn step(&mut self, dt: f32) -> bool {
        let mut moved = glide(&mut self.shown_size, self.size, 0.06, dt);
        for p in &mut self.parcels {
            moved |= p.ease(dt);
        }
        // A street goes no further than the bridge being built for it, nor starts before the
        // street it leaves has come to the corner.
        for k in 0..self.streets.len() {
            let corner = self.streets[k].leaves.is_none_or(|(on, at)| self.streets[on].drawn >= at as f32);
            let bridging = self.crossings.iter().filter(|c| c.street == k && c.built < 1.0);
            let open = bridging.map(|c| c.at - 1).min().unwrap_or(usize::MAX);
            let s = &mut self.streets[k];
            let goal = if corner { s.reach.min(open.max(s.drawn as usize)) } else { s.reach.min(s.drawn as usize) };
            moved |= glide(&mut s.drawn, goal as f32, 3.0, dt);
        }
        for c in &mut self.crossings {
            let s = &self.streets[c.street];
            let wanted = if s.reach >= c.at { s.drawn >= (c.at - 1) as f32 } else { s.drawn > (c.at - 1) as f32 };
            moved |= glide(&mut c.built, f32::from(u8::from(wanted)), 0.5, dt);
        }
        moved
    }

    /// Shows the parcels as they are now, with nothing left to do.
    pub fn settle(&mut self) {
        while self.step(1e9) {}
        self.changes.clear();
    }

    /// Sets every parcel's level as if the settlement had grown by itself to `density`, 0 to
    /// 1: from the middle outwards. Purposes and conditions stay as they are.
    pub fn grow(&mut self, density: f32) {
        for p in &mut self.parcels {
            let since = density - p.taken;
            p.state.level = if since < 0.0 { 0 } else { ((since * 100.0) as u8 + 1).min(100) };
        }
        self.join_up();
    }

    /// Works out what the parcels share: the size of the town, and how far each street goes.
    fn join_up(&mut self) {
        let town = |p: &&Parcel| p.in_use() && !matches!(p.state.purpose, Purpose::Farmland | Purpose::Pasture | Purpose::Orchard | Purpose::Quarry | Purpose::Mine);
        let small = &self.parcels[self.rows + self.tilled + 1..];
        let used = self.parcels[1..=self.rows].iter().chain(small).filter(town).count();
        self.size = FULL_AT * used.min(self.rows) as f32 / self.rows.max(1) as f32;
        let lived_in = self.parcels.iter().any(Parcel::in_use);
        for s in &mut self.streets {
            let least = if self.ways_out && s.way_out { s.points.len() - 1 } else { s.least };
            s.reach = if lived_in { least } else { 0 };
        }
        for (k, at) in self.parcels.iter().filter(|p| p.in_use()).filter_map(|p| p.street) {
            self.streets[k].reach = self.streets[k].reach.max(at);
        }
        let fields = self.parcels.iter().filter(|p| self.played && p.in_use());
        for (k, at) in fields.filter_map(|p| p.way_in) {
            self.streets[k].reach = self.streets[k].reach.max(at);
        }
        let urban = self.parcels.iter().filter(|p| p.in_use() && p.state.purpose == Purpose::Urban);
        for (k, _) in urban.filter_map(|p| p.lane) {
            self.streets[k].reach = self.streets[k].points.len() - 1;
        }
        // A side street is no use without the way to it; it always comes after its parent.
        for k in (0..self.streets.len()).rev() {
            if self.streets[k].reach == 0 {
                continue;
            }
            if let Some((parent, at)) = self.streets[k].leaves {
                self.streets[parent].reach = self.streets[parent].reach.max(at);
            }
        }
    }

    /// The worn stretches of each street, the last one as far as it has come.
    pub fn worn(&self) -> impl Iterator<Item = Vec<(DVec2, DVec2)>> + '_ {
        self.streets.iter().map(|s| {
            let steps = (1..=s.drawn.ceil() as usize).filter(|j| !s.over[*j]);
            let part = |j: usize| f64::from(s.drawn - (j - 1) as f32).min(1.0);
            steps.map(|j| (s.points[j - 1], s.points[j - 1].lerp(s.points[j], part(j)))).collect()
        })
    }

    /// Everything there is now, in clusters for culling.
    fn standing(&self) -> impl Iterator<Item = Vec<Standing<'_>>> + '_ {
        let clusters = self.parcels.chunk_by(|a, b| a.cluster == b.cluster);
        let parcels = clusters.map(|c| c.iter().flat_map(Parcel::standing).collect());
        let shared = |pieces, built| vec![Standing { pieces, level: self.shown_size, condition: 1.0, built, under: None }];
        let crossings = self.crossings.iter().filter(|c| c.built > 0.0).map(move |c| shared(&c.pieces, c.built));
        let promenades = self.promenades.iter().map(move |p| shared(p, 1.0));
        parcels.chain(crossings).chain(promenades)
    }

    /// The marks on the ground, in clusters. Where they overlap the last one shows.
    pub fn plots(&self) -> impl Iterator<Item = Vec<Plot>> + '_ {
        let banks = self.streets.iter().map(|s| {
            let come = |b: &(usize, Plot)| (s.drawn - (b.0 - 1) as f32).clamp(0.0, 1.0);
            s.banks.iter().map(|b| Plot { amount: come(b), ..b.1.clone() }).filter(|p| p.amount > 0.0).collect()
        });
        banks.chain(self.standing().map(|c| c.iter().flat_map(Standing::plots).collect()))
    }

    /// Where a farm of the kind numbered `kind` lies, the first by age.
    pub(super) fn farm_site(&self, kind: u32) -> Option<DVec2> {
        let farms = self.fields().iter();
        farms.filter(|p| p.state.purpose == Purpose::Farmland).find(|p| p.farm as u32 == kind).map(|p| p.rect.c)
    }

    /// The far ends of the streets, for roads to leave by.
    pub(super) fn road_ends(&self) -> Vec<(usize, DVec2)> {
        let ends = self.streets.iter().enumerate().filter(|(_, s)| s.points.len() > 3 && !s.in_field);
        ends.map(|(k, s)| (k, s.points[s.points.len() - 1])).collect()
    }

    /// Makes a street a way out: with roads shown it goes to its end whatever stands along it.
    pub(super) fn open_street(&mut self, street: usize) {
        self.streets[street].way_out = true;
        self.join_up();
    }

    /// Makes no street a way out any more.
    pub(super) fn close_streets(&mut self) {
        self.streets.iter_mut().for_each(|s| s.way_out = false);
        self.join_up();
    }

    /// Whether any of its parcels covers a place.
    pub(super) fn covers(&self, at: DVec2) -> bool {
        self.parcels.iter().any(|p| p.distance(at) <= 2.0)
    }

    /// Whether any land of another settlement runs into its own, as told by corners and middles.
    pub(super) fn meets(&self, other: &Self) -> bool {
        let near = |a: &Self, b: &Self| {
            let mut places = b.parcels.iter().flat_map(|p| p.rect.corners().into_iter().chain([p.rect.c]));
            places.any(|q| a.parcels.iter().any(|p| p.distance(q) <= 0.0))
        };
        near(self, other) || near(other, self)
    }

    /// What it would look like from above, for the player to choose where it goes.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub(super) fn plan(&self, world: &World, cell_m: f64, waters: &Waters) -> Plan {
        let plot = |k: usize| self.parcels[k].rect.corners().to_vec();
        let docks = self.dock_sites(world, cell_m, waters);
        let field = |p: &Parcel| p.land.iter().map(|(q, _)| p.rect.at(q.x, q.y)).collect();
        Plan {
            green: self.parcels[0].rect.corners().to_vec(),
            streets: self.streets.iter().map(|s| s.points.clone()).collect(),
            plots: (1..=self.rows).map(plot).collect(),
            docks: docks.iter().map(|d| (d.outline(), d.path().to_vec())).collect(),
            fields: self.fields().iter().map(field).collect(),
        }
    }

    /// How many plots along the streets there are, and how many fields.
    pub(super) fn room(&self) -> (usize, usize) {
        (self.rows, self.tilled)
    }

    fn fields(&self) -> &[Parcel] {
        &self.parcels[self.rows + 1..=self.rows + self.tilled]
    }

    /// Finds a lane for every field that has room for one with small plots along it, for when it is
    /// urbanised, and returns those plots. Fields without a way in (`tracks`) are left alone.
    pub(super) fn lay_small_plots(&mut self, world: &World, cell_m: f64) -> Vec<Site> {
        /// The fewest plots that are worth a lane.
        const LEAST: usize = 3;
        const WIDTH: f64 = 15.0 * HOUSE_SCALE;
        const BACK: f64 = STREET_HALF_M + VERGE_M;
        /// How far plots keep inside the edge of the field (m).
        const EDGE: f64 = 1.0;
        let land = Land { world, cell_m, streams: Vec::new() };
        let on_street: Vec<(usize, usize, DVec2)> =
            self.streets.iter().enumerate().flat_map(|(k, s)| s.points.iter().enumerate().map(move |(j, p)| (k, j, *p))).collect();
        let homes: Vec<Rect> = self.parcels[..=self.rows].iter().map(|p| p.rect).collect();
        let steps = |a: DVec2, b: DVec2, step: f64| {
            let n = (a.distance(b) / step).ceil().max(1.0);
            (0..=n as u32).map(move |k| a.lerp(b, f64::from(k) / n))
        };
        let fields: Vec<Parcel> = self.fields().to_vec();
        let ways: Vec<Option<Track>> = tracks(&land, &on_street, &self.streams, &homes, &fields, TRACK_M);
        let on_track: Vec<(usize, DVec2)> =
            ways.iter().enumerate().flat_map(|(n, w)| w.iter().flat_map(move |w| w.points.windows(2).map(move |l| (n, l[0], l[1])))).flat_map(|(n, a, b)| steps(a, b, 3.0).map(move |p| (n, p))).collect();
        let mut sites = Vec::new();
        for (n, field) in fields.iter().enumerate() {
            let of = self.rows + 1 + n;
            let Some(track) = &ways[n] else { continue };
            let gate = track.points[track.points.len() - 1];
            let (on, seed) = (field.rect, field.seed);
            let within = |p: DVec2| {
                let (a, d) = (unit(on.yaw), p - on.c);
                field.inside(DVec2::new(d.dot(a), d.dot(a.perp())))
            };
            let reach = on.half.length();
            let homes: Vec<Rect> = homes.iter().filter(|h| h.distance(on.c) < reach).copied().collect();
            let on_street: Vec<DVec2> = on_street.iter().map(|q| q.2).filter(|q| q.distance(on.c) < reach + 8.0).collect();
            // Of every line across it, the one with the most plots, then the shortest way to it.
            let mut best: Option<(usize, f64, [DVec2; 2], Vec<Rect>)> = None;
            let others: Vec<DVec2> = on_track.iter().filter(|(_, p)| on.distance(*p) < 8.0).map(|(_, p)| *p).collect();
            for turn in 0..8 {
                let dir = unit(on.yaw + f64::from(turn) * std::f64::consts::PI / 8.0);
                for off in [0.0, -14.0, 14.0, -28.0, 28.0] {
                    let line = |x: i32| on.c + dir.perp() * off + dir * f64::from(x) * 3.0;
                    let inside: Vec<i32> = (-50..=50).filter(|x| within(line(*x)) > 2.0).collect();
                    let [first, .., last] = inside[..] else { continue };
                    for (a, b) in [(line(first), line(last)), (line(last), line(first))] {
                        let long = a.distance(b);
                        let most = 2 * (long / WIDTH) as usize;
                        if most < LEAST.max(best.as_ref().map_or(0, |b| b.0)) {
                            continue;
                        }
                        let mut plots: Vec<Rect> = Vec::new();
                        for side in [-1.0, 1.0] {
                            let h = angle(b - a);
                            let out = unit(h + side * std::f64::consts::FRAC_PI_2);
                            let yaw = if side > 0.0 { h } else { h + std::f64::consts::PI };
                            let mut at = 0.0;
                            while at + WIDTH <= long {
                                let front = a.lerp(b, (at + WIDTH * 0.5) / long);
                                let fit = [30.0, 25.0, 20.0, 16.5].into_iter().find_map(|deep| {
                                    let half = DVec2::new(WIDTH, deep * HOUSE_SCALE) * 0.5;
                                    let r = Rect { c: front + out * (BACK + half.y), yaw, half };
                                    let clear = r.corners().into_iter().all(|q| within(q) > EDGE)
                                        && homes.iter().chain(&plots).all(|t| !t.overlaps(&r, 0.5))
                                        && on_street.iter().all(|q| r.distance(*q) > STREET_HALF_M)
                                        && others.iter().all(|q| r.distance(*q) > STREET_HALF_M)
                                        && steps(gate, a, 3.0).all(|q| r.distance(q) > STREET_HALF_M);
                                    let steep = land.gradient(r.c).length() > 0.32 || land.rise(&r) > PLOT_RISE_M;
                                    (clear && !steep && land.dry(&r)).then_some(r)
                                });
                                at += if fit.is_some() { WIDTH } else { 4.0 };
                                plots.extend(fit);
                            }
                        }
                        let far = gate.distance(a);
                        let better = best.as_ref().is_none_or(|b| (plots.len(), -far) > (b.0, -b.1));
                        if plots.len() >= LEAST && better {
                            best = Some((plots.len(), far, [a, b], plots));
                        }
                    }
                }
            }
            let Some((_, _, [a, b], plots)) = best else { continue };
            // It goes on as far as the last plot does.
            let along = (b - a).normalize();
            let end = plots.iter().flat_map(|r| r.corners()).map(|q| (q - a).dot(along)).fold(0.0, f64::max);
            let b = a + along * end.min(a.distance(b));
            let line: Vec<DVec2> = track.points.iter().copied().chain([a, b]).collect();
            let mut points: Vec<DVec2> = line.windows(2).flat_map(|w| steps(w[0], w[1], STREET_STEP_M)).collect();
            points.dedup_by(|a, b| a.distance(*b) < 0.5);
            let lane = self.streets.len();
            self.streets.push(Street {
                over: vec![false; points.len()],
                points,
                least: 0,
                way_out: false,
                in_field: true,
                leaves: Some(track.leaves),
                banks: Vec::new(),
                reach: 0,
                drawn: 0.0,
            });
            self.parcels[of].lane = Some((lane, [a, b]));
            let cluster = self.parcels.last().map_or(0, |p| p.cluster) + 1;
            for (k, rect) in (1u32..).zip(plots) {
                let mut p = Parcel::new(rect, Purpose::Residential, 1.0, cluster, seed ^ k.wrapping_mul(0x9E37_79B9));
                p.first = true;
                p.village = field.village;
                let points = &self.streets[lane].points;
                p.street = points.iter().rposition(|q| rect.distance(*q) < 8.0 * HOUSE_SCALE).map(|j| (lane, j));
                p.build();
                let outline = rect.corners().to_vec();
                sites.push(Site { parcel: self.parcels.len(), kind: SiteKind::Plot, within: Some(of), middle: rect.c, outline, spare_m2: p.spare_m2() });
                self.parcels.push(p);
            }
        }
        sites
    }

    /// Leaves the second field, and every fourth from there, to grass, for each kind of `stock`
    /// in turn.
    pub(super) fn lay_to_grass(&mut self, stock: &[Stock]) {
        let fields = self.parcels[self.rows + 1..=self.rows + self.tilled].iter_mut().skip(1).step_by(4);
        for (p, kind) in fields.zip(stock.iter().cycle()) {
            p.grass = Some(*kind);
            p.farm = Farm::Pasture;
            p.land.iter_mut().for_each(|(_, fenced)| *fenced = true);
            p.build();
        }
    }

    /// Whether the ways out are worn to where the roads begin.
    pub(super) fn show_ways_out(&mut self, on: bool) {
        if self.ways_out != on {
            self.ways_out = on;
            self.join_up();
        }
    }

    /// Changes when something drawn does that people live in, work at or walk round, and not
    /// with every step of the work on it.
    pub(super) fn ways_key(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut key = DefaultHasher::new();
        (self.hearth.x.to_bits(), self.hearth.y.to_bits()).hash(&mut key);
        self.streets.iter().for_each(|s| s.walked().hash(&mut key));
        self.parcels.iter().for_each(|p| (p.is_shown(), p.has_flock(), p.yard().is_some_and(Parcel::has_flock)).hash(&mut key));
        self.folk.hash(&mut key);
        for h in self.houses() {
            (h.pos.x.to_bits(), h.pos.y.to_bits(), h.kind as u32, h.is_up(), h.is_sound()).hash(&mut key);
        }
        key.finish()
    }

    /// Whether a parcel is by water.
    #[cfg(test)]
    pub fn by_water(&self, world: &World, cell_m: f64, parcel: usize) -> bool {
        self.to_water_m(world, cell_m, parcel, BY_WATER_M).is_some()
    }

    /// How many plots along the streets are.
    #[cfg(test)]
    pub fn plots_by_water(&self, world: &World, cell_m: f64) -> usize {
        (1..=self.rows).filter(|p| self.by_water(world, cell_m, *p)).count()
    }

    /// How far a parcel is from the nearest stream, lake or sea (m), if it is nearer than
    /// `within`.
    #[cfg(test)]
    fn to_water_m(&self, world: &World, cell_m: f64, parcel: usize, within: f64) -> Option<f64> {
        let r = &self.parcels.get(parcel)?.rect;
        let streams = self.streams.iter().map(|(p, hw)| r.distance(*p) - hw);
        let land = Land { world, cell_m, streams: Vec::new() };
        let reach = r.half.length() + within;
        // The first open water each way.
        let open = (0..24).filter_map(|k| {
            let way = unit(f64::from(k) * std::f64::consts::TAU / 24.0);
            let out = (1..=(reach / 8.0) as u32).map(|i| r.c + way * f64::from(i) * 8.0);
            out.into_iter().find(|p| land.freeboard(*p) < 0.0).map(|p| r.distance(p))
        });
        streams.chain(open).min_by(f64::total_cmp).filter(|d| *d < within)
    }

    pub(super) fn streams(&self) -> &[(DVec2, f64)] {
        &self.streams
    }

    pub(super) fn streets(&self) -> &[Street] {
        &self.streets
    }

    pub(super) fn parcels(&self) -> &[Parcel] {
        &self.parcels
    }

    pub fn houses(&self) -> impl Iterator<Item = House> + '_ {
        self.standing().flatten().flat_map(|on| on.houses())
    }

    /// Radius around the hearth that holds everything in the layout.
    pub fn radius(&self) -> f64 {
        let streets = self.streets.iter().flat_map(|s| &s.points).map(|p| p.distance(self.hearth));
        let parcels = self.parcels.iter().map(|p| p.rect.c.distance(self.hearth) + p.rect.half.length());
        streets.chain(parcels).fold(40.0, f64::max) + 30.0
    }
}

fn hash01(a: u32, b: u32, salt: u32) -> f64 {
    let mut h =
        a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ salt.wrapping_mul(0x27D4_EB2F);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    f64::from(h >> 8) / 16_777_216.0
}

pub(super) fn unit(a: f64) -> DVec2 {
    DVec2::new(a.cos(), a.sin())
}

pub(super) fn angle(v: DVec2) -> f64 {
    v.y.atan2(v.x)
}

/// An oriented rectangle: `x` along `yaw`, `y` across.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Rect {
    pub(super) c: DVec2,
    pub(super) yaw: f64,
    pub(super) half: DVec2,
}

impl Rect {
    /// World position of rect-local `(x, y)`.
    pub(super) fn at(&self, x: f64, y: f64) -> DVec2 {
        let a = unit(self.yaw);
        self.c + a * x + DVec2::new(-a.y, a.x) * y
    }

    /// Whether a place is on a house plot as its hedges really run, or within `room` of it.
    fn holds(&self, p: DVec2, room: f64) -> bool {
        let a = unit(self.yaw);
        let d = p - self.c;
        let q = DVec2::new(d.dot(a), d.dot(a.perp()));
        if (q.abs() - self.half).max_element() > room + 10.0 {
            return false;
        }
        let t = ((q.y + self.half.y) / 26.0).clamp(0.0, 1.0);
        let w = farm_warp(p) * 0.75 * t * t * (3.0 - 2.0 * t);
        let q = q + DVec2::new(w.dot(a), w.dot(a.perp()));
        (q.abs() - self.half).max_element() < room
    }

    /// Where the point `q` of a house plot really lies (own frame): its front is on the street,
    /// and the further back, the more it goes with the land. Undoes `croft_bent` in deco.wgsl.
    fn croft(&self, q: DVec2) -> DVec2 {
        let a = unit(self.yaw);
        (0..6).fold(q, |p, _| {
            let t = ((p.y + self.half.y) / 26.0).clamp(0.0, 1.0);
            let w = farm_warp(self.at(p.x, p.y)) * 0.75 * t * t * (3.0 - 2.0 * t);
            (q - DVec2::new(w.dot(a), w.dot(a.perp()))).lerp(p, 0.25)
        })
    }

    fn corners(&self) -> [DVec2; 4] {
        let h = self.half;
        [self.at(-h.x, -h.y), self.at(h.x, -h.y), self.at(h.x, h.y), self.at(-h.x, h.y)]
    }

    /// Separating axes; `slack` metres of overlap are let pass (neighbours on a bend).
    fn overlaps(&self, o: &Rect, slack: f64) -> bool {
        let (a, b) = (self.corners(), o.corners());
        for yaw in [self.yaw, o.yaw] {
            for axis in [unit(yaw), unit(yaw + std::f64::consts::FRAC_PI_2)] {
                let span = |c: &[DVec2; 4]| {
                    c.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                        let d = p.dot(axis);
                        (lo.min(d), hi.max(d))
                    })
                };
                let ((a0, a1), (b0, b1)) = (span(&a), span(&b));
                if a1 - slack <= b0 || b1 - slack <= a0 {
                    return false;
                }
            }
        }
        true
    }

    pub(super) fn distance(&self, p: DVec2) -> f64 {
        let d = p - self.c;
        let a = unit(self.yaw);
        let q = DVec2::new(d.dot(a), d.dot(DVec2::new(-a.y, a.x))).abs() - self.half;
        q.max(DVec2::ZERO).length()
    }
}

/// Dry bank kept between a stream's channel and anything built or walked (m).
pub(super) const BANK_M: f64 = 9.0;

/// From the channel's edge to the middle of a riverside street, and to the hearth (m).
const RIVERSIDE_M: f64 = 15.0;
const HEARTH_BACK_M: f64 = 38.0;
/// And from a shore to a hearth, with a street along the shore between them (m).
const HEARTH_FROM_SHORE_M: f64 = WATERFRONT_M + 65.0;
/// A plot no further than this (m) from a bank or a shore is by water.
#[cfg(test)]
const BY_WATER_M: f64 = 40.0;
/// A fishery's landing stage: its length, and how far a shore stands over the water there (m).
pub(super) const DOCK_LONG_M: f64 = 25.0;
const DOCK_OVER_M: f64 = 0.5;
/// How much of one that goes out from a shore is on the land (m).
const DOCK_ON_LAND_M: f64 = 3.0;
/// Kept between it and a bridge or another one, from middle to middle (m).
const DOCK_CLEAR_M: f64 = 8.0;
/// The same for a settlement that only touches the water at one edge.
const SET_BACK_M: f64 = 210.0;

/// The least half-channel that founds a settlement or gets a paved bank (m): a rill is
/// only stepped over.
pub(super) const MIN_STREAM_HALF_M: f64 = 1.6;

/// How far ground must stand above a lake or the sea beside it (m): to walk on, to build on.
pub(super) const SHORE_M: f64 = 0.6;
pub const BUILD_M: f64 = 1.3;

/// The widest half-channel a village can bridge, and the least room between bridges (m).
pub(super) const MAX_BRIDGE_HALF_M: f64 = 16.0;
const BRIDGE_GAP_M: f64 = 150.0;

/// The furthest a stream is drawn from where the network has it (m), either way: all that
/// `drawn_at` can add up to, and a little over.
const MOST_BEND_M: f64 = 33.0;

/// How far from the hearth the layout looks for streams (m): past the last field.
const REACH_M: f64 = 1_400.0;

/// The ground as the layout reads it: the 100 m sim grid, heights smoothed between cells, and
/// the streams where they are really drawn (they wander off the grid).
pub(super) struct Land<'a> {
    world: &'a World,
    cell_m: f64,
    pub(super) streams: Vec<Channel>,
}

/// A point on a drawn channel, with its half-width and direction there.
#[derive(Clone, Copy)]
pub(super) struct Channel {
    pub(super) p: DVec2,
    pub(super) hw: f64,
    pub(super) dir: DVec2,
}

impl Channel {
    /// Distance from the channel's edge.
    pub(super) fn edge(&self, p: DVec2) -> f64 {
        self.p.distance(p) - self.hw
    }

    /// Across the channel, towards the side `p` is on.
    pub(super) fn side(&self, p: DVec2) -> DVec2 {
        let n = DVec2::new(-self.dir.y, self.dir.x);
        if n.dot(p - self.p) < 0.0 { -n } else { n }
    }
}

/// Points along the channels where they are drawn, no more than 4 m apart.
pub(super) fn channel_points<'a>(rivers: impl IntoIterator<Item = &'a RiverSegment>) -> impl Iterator<Item = Channel> {
    // Most segments start where the last one ended.
    let mut last = ([f32::NAN; 2], DVec2::NAN);
    rivers.into_iter().flat_map(move |r| {
        let [a, b] = [r.p0, r.p1].map(|p| {
            if p != last.0 {
                let [x, y] = drawn_at(p);
                last = (p, DVec2::new(f64::from(x), f64::from(y)));
            }
            last.1
        });
        let hw = f64::from(r.half_width_m[0].max(r.half_width_m[1]));
        let n = (a.distance(b) / 4.0).ceil().max(1.0) as u32;
        let dir = (b - a).normalize_or(DVec2::X);
        (0..=n).map(move |i| Channel { p: a.lerp(b, f64::from(i) / f64::from(n)), hw, dir })
    })
}

/// The `channel_points` between two corners.
fn channels_within(rivers: &[RiverSegment], lo: DVec2, hi: DVec2) -> impl Iterator<Item = Channel> + '_ {
    let (from, to) = ((lo - MOST_BEND_M).as_vec2(), (hi + MOST_BEND_M).as_vec2());
    let near = move |r: &&RiverSegment| {
        let (a, b) = (Vec2::from(r.p0), Vec2::from(r.p1));
        a.max(b).cmpge(from).all() && a.min(b).cmple(to).all()
    };
    channel_points(rivers.iter().filter(near)).filter(move |c| c.p.cmpge(lo).all() && c.p.cmple(hi).all())
}

/// The `channel_points` less than `reach_m` from a place.
fn channels_near(rivers: &[RiverSegment], at: DVec2, reach_m: f64) -> impl Iterator<Item = Channel> + '_ {
    channels_within(rivers, at - reach_m, at + reach_m).filter(move |c| c.p.distance(at) < reach_m)
}

/// How far it is to the middle of the nearest stream (m).
pub fn nearest_stream_m(rivers: &[RiverSegment], at: DVec2) -> f64 {
    channel_points(rivers).map(|c| c.p.distance(at)).fold(f64::INFINITY, f64::min)
}

/// Where a hearth goes that is to be at `at`: there, unless that is too near a stream for a square,
/// or too near a shore for a street and plots by the water. None in the water.
pub fn stand_back(world: &World, cell_m: f64, rivers: &[RiverSegment], at: DVec2) -> Option<DVec2> {
    let at = river_site(world, cell_m, rivers, at, 0.0);
    let land = Land { world, cell_m, streams: channels_near(rivers, at, 900.0).collect() };
    if !land.walkable(at) {
        return None;
    }
    let shore = if land.open_water_near(at, 2) { Lie::new(&land, at).shore(at) } else { None };
    let Some(shore) = shore.filter(|s| s.distance(at) < HEARTH_FROM_SHORE_M) else { return Some(at) };
    let back = shore + (at - shore).normalize_or_zero() * HEARTH_FROM_SHORE_M;
    Some(if land.walkable(back) { back } else { at })
}

/// Those of the grid cells from `lo` to `hi` that a drawn channel runs through.
pub(super) fn channel_cells(rivers: &[RiverSegment], cell_m: f64, lo: [i64; 2], hi: [i64; 2]) -> std::collections::HashSet<(i64, i64)> {
    let corner = |c: [i64; 2]| DVec2::new(c[0] as f64, c[1] as f64) * cell_m;
    channels_within(rivers, corner(lo), corner(hi.map(|c| c + 1)))
        .map(|c| ((c.p.x / cell_m).floor() as i64, (c.p.y / cell_m).floor() as i64))
        .collect()
}

/// How much the people starting at a cell are drawn to water, 0 to 1.
pub fn water_pull(world_seed: u64, x: i64, y: i64) -> f64 {
    hash01(world_seed as u32 ^ (x as u32).rotate_left(16), y as u32, 70)
}

/// The hearth of a settlement founded near `near`. With little `pull` to water that is the
/// place itself, only clear enough of any stream for a square; with more it lies back from a stream, and with a strong one on the bank of the stream there, at the
/// place easiest to cross (narrow and straight, clear of any fork, with room and gentle
/// ground on both sides), or `near` itself where
/// there is no stream with room to settle on.
pub fn river_site(world: &World, cell_m: f64, rivers: &[RiverSegment], near: DVec2, pull: f64) -> DVec2 {
    let streams = channels_near(rivers, near, 900.0).collect();
    let land = Land { world, cell_m, streams };
    let near = match land.channel(near, 0.0) {
        Some(c) if c.edge(near) < HEARTH_BACK_M => c.p + c.side(near) * (c.hw + HEARTH_BACK_M),
        _ => near,
    };
    if pull < 0.3 {
        return near;
    }
    let back = if pull < 0.55 { SET_BACK_M } else { HEARTH_BACK_M };
    let banks = |c: &Channel| {
        let n = DVec2::new(-c.dir.y, c.dir.x);
        [n, -n].map(|n| c.p + n * (c.hw + back))
    };
    let grade = |p: DVec2, c: &Channel| {
        let out = (p - c.p).normalize_or_zero();
        [0.0, 60.0, 130.0].iter().map(|d| land.gradient(p + out * *d).length()).sum::<f64>() / 3.0
    };
    land.streams
        .iter()
        .filter(|c| (MIN_STREAM_HALF_M..MAX_BRIDGE_HALF_M).contains(&c.hw) && c.p.distance(near) < 600.0)
        .filter(|c| {
            // Room for a square on either bank, whichever way the water bends.
            banks(c).iter().all(|b| {
                land.free_of(*b, flags::IS_COAST)
                    && land.walkable(*b)
                    && land.streams.iter().all(|o| o.edge(*b) > HEARTH_BACK_M - 4.0)
            })
        })
        .filter_map(|c| {
            // The share of the ground about it that could be built on.
            let room = (0..24).filter(|k| {
                let p = c.p + unit(f64::from(*k) * 0.785) * (75.0 + 65.0 * f64::from(k / 8));
                land.freeboard(p) > BUILD_M
                    && land.free_of(p, flags::IS_COAST)
                    && land.gradient(p).length() < 0.3
                    && land.streams.iter().all(|o| o.edge(p) > 40.0)
            });
            let cramped = 1.0 - room.count() as f64 / 24.0;
            if cramped > 0.34 {
                return None; // no room there for a village
            }
            let [a, b] = banks(c);
            let (ga, gb) = (grade(a, c), grade(b, c));
            // How much of the water about it runs some other way: a fork, or a sharp bend.
            let (mut about, mut askew) = (0.0, 0.0);
            for o in land.streams.iter().filter(|o| o.p.distance(c.p) < 110.0) {
                about += 1.0;
                askew += 1.0 - o.dir.dot(c.dir).abs();
            }
            let cost = c.p.distance(near) / 250.0
                + (ga + gb) * 6.0
                + c.hw / 16.0
                + 5.0 * askew / about
                + 4.0 * cramped;
            Some((cost, if ga <= gb { a } else { b }))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(near, |s| s.1)
}

/// Uniform cubic B-spline weights (`bspline_w` in synth.wgsl).
fn bspline(f: f64) -> [f64; 4] {
    let g = 1.0 - f;
    [g * g * g, 3.0 * f * f * f - 6.0 * f * f + 4.0, 3.0 * g * g * g - 6.0 * g * g + 4.0, f * f * f].map(|w| w / 6.0)
}

/// Whether a cell holds open water: the sea, or a lake (which counts as land in the world data).
pub fn open_water(t: &Terrain, i: usize) -> bool {
    !t.is_land(i) || t.bathymetry_m[i] > 0.0
}

impl<'a> Land<'a> {
    /// The land with the streams that run between two corners.
    pub(super) fn within(world: &'a World, cell_m: f64, rivers: &[RiverSegment], lo: DVec2, hi: DVec2) -> Self {
        let streams = channels_within(rivers, lo, hi).collect();
        Self { world, cell_m, streams }
    }

    /// The same, from all the channels there are.
    pub(super) fn among(world: &'a World, cell_m: f64, channels: &[Channel], lo: DVec2, hi: DVec2) -> Self {
        let streams = channels.iter().filter(|c| c.p.cmpge(lo).all() && c.p.cmple(hi).all()).copied().collect();
        Self { world, cell_m, streams }
    }

    /// The point of the map whose ground is drawn at `p`: the CPU mirror of `sample_macro` in
    /// synth.wgsl, which bends the land near water so that shores wander.
    fn mapped(&self, p: DVec2) -> DVec2 {
        let t = &self.world.terrain;
        let q = p / self.cell_m - 0.5;
        let (x, y) = (q.x.floor(), q.y.floor());
        let (wx, wy) = (bspline(q.x - x), bspline(q.y - y));
        let mut share = 0.0;
        for (j, wy) in wy.iter().enumerate() {
            for (i, wx) in wx.iter().enumerate() {
                let c = t.index(x as i64 + i as i64 - 1, y as i64 + j as i64 - 1);
                if c.is_some_and(|c| t.bathymetry_m[c] > 0.0 || t.elevation_m[c] < t.sea_level_m) {
                    share += wx * wy;
                }
            }
        }
        if share <= 0.0 {
            return p;
        }
        let (mut w, mut lam) = (DVec2::ZERO, 300.0);
        for k in 0..4 {
            let at = |salt| f64::from(gnoise((p.x / lam) as f32, (p.y / lam) as f32, salt)) - 0.5;
            w += DVec2::new(at(43 + k * 2), at(44 + k * 2)) * lam * 0.55;
            lam *= 0.4;
        }
        let s = (share / 0.3).min(1.0);
        p + w * s * s * (3.0 - 2.0 * s)
    }

    fn cell(&self, p: DVec2) -> Option<usize> {
        self.cell_at(self.mapped(p))
    }

    /// `cell`, for a place already `mapped`; so are the others `_at`.
    fn cell_at(&self, p: DVec2) -> Option<usize> {
        self.world
            .terrain
            .index((p.x / self.cell_m).floor() as i64, (p.y / self.cell_m).floor() as i64)
    }

    fn free_of(&self, p: DVec2, no: u8) -> bool {
        self.free_of_at(self.mapped(p), no)
    }

    fn free_of_at(&self, p: DVec2, no: u8) -> bool {
        self.cell_at(p)
            .is_some_and(|i| self.world.terrain.is_land(i) && self.world.terrain.flags[i] & no == 0)
    }

    /// Dry land a street can run over; it takes a bridge to go on past a stream.
    pub(super) fn walkable(&self, p: DVec2) -> bool {
        self.stands(p, SHORE_M) && self.streams.iter().all(|c| c.edge(p) > BANK_M)
    }

    /// Land more than `over_m` above the water beside it.
    fn stands(&self, p: DVec2, over_m: f64) -> bool {
        let p = self.mapped(p);
        self.freeboard_at(p) > over_m && self.free_of_at(p, 0)
    }

    /// The height at `p`, if a road can run there.
    pub(super) fn dry_height(&self, p: DVec2) -> Option<f64> {
        let p = self.mapped(p);
        (self.freeboard_at(p) > SHORE_M).then(|| self.height_at(p))
    }

    /// Dry land to build on or till, all over a rectangle.
    fn dry(&self, r: &Rect) -> bool {
        let steps = (r.half / 10.0).ceil();
        let (nx, ny) = (steps.x as i32, steps.y as i32);
        let grid = (-nx..=nx).flat_map(|i| (-ny..=ny).map(move |j| (i, j)));
        grid.map(|(i, j)| r.at(r.half.x * f64::from(i) / steps.x, r.half.y * f64::from(j) / steps.y))
            .all(|p| self.stands(p, BUILD_M))
            && self.streams.iter().all(|c| r.distance(c.p) > c.hw + BANK_M)
    }

    /// How far the ground at `p` stands above the lake beside it, or the sea (m); below 0 under
    /// water. The CPU mirror of the ground and the lakes' shores in `macro_at` (synth.wgsl), so
    /// nothing is planned where water is drawn.
    pub(super) fn freeboard(&self, p: DVec2) -> f64 {
        self.freeboard_at(self.mapped(p))
    }

    fn freeboard_at(&self, p: DVec2) -> f64 {
        let t = &self.world.terrain;
        let sea = f64::from(t.sea_level_m);
        let q = p / self.cell_m - 0.5;
        let i0 = q.floor();
        let (wx, wy) = (bspline(q.x - i0.x), bspline(q.y - i0.y));
        let mut cells = [(0.0, 0.0, None); 16]; // weight, bed, the level if a lake
        let (mut ground, mut wet, mut level) = (0.0, 0.0, 0.0);
        for (k, cell) in cells.iter_mut().enumerate() {
            let (dx, dy) = (k % 4, k / 4);
            let Some(i) = t.index(i0.x as i64 + dx as i64 - 1, i0.y as i64 + dy as i64 - 1) else {
                return f64::NEG_INFINITY;
            };
            let (w, bed, water) = (wx[dx] * wy[dy], f64::from(t.elevation_m[i]), f64::from(t.water_level_m[i]));
            let lake = (t.bathymetry_m[i] > 0.0 && (water - sea).abs() >= 0.05).then_some(water);
            ground += w * lake.map_or(bed, |l| bed.max(l + 0.22));
            if let Some(l) = lake {
                wet += w;
                level += w * l;
            }
            *cell = (w, bed, lake);
        }
        if wet <= 0.01 {
            return ground - sea;
        }
        level /= wet;
        // Below 0 in the lake: where its depth outweighs the rise of the land about it.
        let shore: f64 = cells
            .iter()
            .map(|(w, bed, lake)| {
                w * match lake {
                    Some(l) => -(l - bed).clamp(6.0, 14.0),
                    None => (bed - level).clamp(1.5, 4.0),
                }
            })
            .sum();
        if shore < 0.0 { shore } else { ground - level.max(sea) }
    }

    pub(super) fn height(&self, p: DVec2) -> f64 {
        self.height_at(self.mapped(p))
    }

    fn height_at(&self, p: DVec2) -> f64 {
        let q = p / self.cell_m - 0.5;
        let (x, y) = (q.x.floor(), q.y.floor());
        let (fx, fy) = (q.x - x, q.y - y);
        let at = |dx: i64, dy: i64| {
            self.world
                .terrain
                .index(x as i64 + dx, y as i64 + dy)
                .map_or(0.0, |i| f64::from(self.world.terrain.elevation_m[i]))
        };
        (at(0, 0) * (1.0 - fx) + at(1, 0) * fx) * (1.0 - fy)
            + (at(0, 1) * (1.0 - fx) + at(1, 1) * fx) * fy
    }

    /// How far it is from the lowest corner of a rectangle up to the highest (m).
    fn rise(&self, r: &Rect) -> f64 {
        let h = r.corners().map(|c| self.height(c));
        h.into_iter().fold(f64::MIN, f64::max) - h.into_iter().fold(f64::MAX, f64::min)
    }

    /// Whether there is a lake or the sea within so many cells.
    fn open_water_near(&self, p: DVec2, cells: i64) -> bool {
        let t = &self.world.terrain;
        let c = (p / self.cell_m).floor();
        let mut near = (-cells..=cells).flat_map(|y| (-cells..=cells).map(move |x| (x, y)));
        near.any(|(x, y)| t.index(c.x as i64 + x, c.y as i64 + y).is_some_and(|i| open_water(t, i)))
    }

    /// The channel nearest `p`, of those at least `min_hw` half-wide.
    fn channel(&self, p: DVec2, min_hw: f64) -> Option<Channel> {
        self.streams
            .iter()
            .filter(|c| c.hw >= min_hw)
            .min_by(|a, b| a.edge(p).total_cmp(&b.edge(p)))
            .copied()
    }

    /// Where a street heading along `heading` at `p` would bridge the stream before it: the
    /// two bridgeheads, square across the channel.
    fn crossing(&self, p: DVec2, heading: f64) -> Option<Bridge> {
        let c = self.channel(p + unit(heading) * BANK_M, 0.0)?;
        let over = -c.side(p);
        let reach = c.hw + BANK_M + 3.0;
        let (a, b) = (c.p - over * reach, c.p + over * reach);
        let square = unit(heading).dot(over) > 0.4;
        let ok = square && c.hw < MAX_BRIDGE_HALF_M && c.edge(p) < 40.0;
        (ok && self.walkable(a) && self.walkable(b)).then_some(Bridge { a, b })
    }

    /// Uphill direction and steepness (m per m).
    fn gradient(&self, p: DVec2) -> DVec2 {
        let e = self.cell_m * 0.5;
        let (x, y) = (DVec2::new(e, 0.0), DVec2::new(0.0, e));
        DVec2::new(
            self.height(p + x) - self.height(p - x),
            self.height(p + y) - self.height(p - y),
        ) / (2.0 * e)
    }

    /// The water nearest `p`: a channel, or the centre of a wet cell within `max_cells`.
    fn nearest_water(&self, p: DVec2, max_cells: i64) -> Option<DVec2> {
        let t = &self.world.terrain;
        let c = (p / self.cell_m).floor();
        let mut best: Option<(f64, DVec2)> = self
            .streams
            .iter()
            .map(|c| (c.p.distance(p), c.p))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        for dy in -max_cells..=max_cells {
            for dx in -max_cells..=max_cells {
                let Some(i) = t.index(c.x as i64 + dx, c.y as i64 + dy) else {
                    continue;
                };
                if !open_water(t, i) {
                    continue;
                }
                let w = (c + DVec2::new(dx as f64 + 0.5, dy as f64 + 0.5)) * self.cell_m;
                let d = w.distance(p);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, w));
                }
            }
        }
        best.map(|b| b.1)
    }
}

/// Half the worn width of a street, and the verge between it and the plots (m).
const STREET_HALF_M: f64 = 3.45;
const VERGE_M: f64 = 1.6;

/// A bridge from bank to bank.
#[derive(Clone, Copy)]
struct Bridge {
    a: DVec2,
    b: DVec2,
}

/// What draws a street on.
#[derive(Clone, Copy)]
pub(super) enum Way {
    /// The easiest ground.
    Open,
    /// The easiest ground towards a place.
    To(DVec2),
    /// Along the bank of a stream at least this half-wide.
    Bank(f64),
    /// Along the shore of a lake or the sea.
    Shore,
}

/// A street as walked: `over[j]` is set where the step to point `j` is a bridge.
pub(super) struct Path {
    pub(super) points: Vec<DVec2>,
    over: Vec<bool>,
    way: Way,
    /// How much later its plots are taken than their distance says (m).
    late: f64,
    /// The street it leaves, and the point it leaves it at.
    pub(super) leaves: Option<(usize, usize)>,
}

impl Path {
    pub(super) fn new(from: DVec2, way: Way) -> Self {
        Self { points: vec![from], over: vec![false], way, late: 0.0, leaves: None }
    }

    pub(super) fn push(&mut self, p: DVec2, over: bool) {
        self.points.push(p);
        self.over.push(over);
    }

    /// The first point it climbs to too steeply, taking three steps together: the land is
    /// smoother than any two of its heights say. Bridges are level.
    fn steep_at(&self, land: &Land, most: f64) -> Option<usize> {
        let h: Vec<f64> = self.points.iter().map(|p| land.height(*p)).collect();
        (3..h.len()).find(|j| {
            let level = !self.over[j - 2..=*j].contains(&true);
            level && (h[*j] - h[j - 3]).abs() > most * length(&self.points[j - 3..=*j])
        })
    }

    /// Ends it at its `n`th point.
    fn cut(&mut self, n: usize) {
        self.points.truncate(n);
        self.over.truncate(n);
    }
}

/// The length of a street's steps (m).
pub(super) const STREET_STEP_M: f64 = 6.0 * HOUSE_SCALE;
/// Where a street that takes the easiest ground just before it is steeper than this, it is
/// planned with the whole hillside in view (`Lie::street`). None goes on where it is steeper than
/// the second.
const HILLY: f64 = 0.09;
const TOO_STEEP: f64 = 0.17;
/// The most a plot rises from its lowest corner to its highest (m).
const PLOT_RISE_M: f64 = 7.0;

/// Walks a street from `p`. Along a bank it keeps to the channel's bends; elsewhere at every
/// step it bends towards the easiest of a few headings (least climb, least turning). Where a
/// stream stops it, it bridges it if there is room for another bridge.
fn walk(
    land: &Land,
    p: DVec2,
    heading: f64,
    len: f64,
    way: Way,
    seed: u32,
    bridges: &mut Vec<Bridge>,
) -> Path {
    let step = STREET_STEP_M;
    let mut path = Path::new(p, way);
    let (mut p, mut heading, mut way) = (p, heading, way);
    for j in 0..(len / step) as u32 {
        let bank = match way {
            Way::Bank(hw) => {
                let c = land.channel(p, hw);
                if c.is_none_or(|c| c.edge(p) > RIVERSIDE_M * 3.0) {
                    break; // the stream has come to its end
                }
                c
            }
            _ => None,
        };
        if let Some(c) = bank {
            let t = if c.dir.dot(unit(heading)) < 0.0 { -c.dir } else { c.dir };
            let back = ((RIVERSIDE_M - c.edge(p)) * 0.07).clamp(-0.8, 0.8);
            heading = angle(t + c.side(p) * back);
        } else {
            let drift = (hash01(seed, j, 4) - 0.5) * 0.3;
            let cost = |turn: f64| {
                let h = heading + drift + turn;
                let q = p + unit(h) * step * 2.0;
                let climb = (land.height(q) - land.height(p)).abs() / (step * 2.0);
                let away = match way {
                    Way::To(g) => 1.0 - unit(h).dot((g - p).normalize_or_zero()),
                    _ => 0.0,
                };
                climb * 6.0 + turn.abs() * 0.5 + away * 1.5
            };
            let turn = [0.0, -0.12, 0.12, -0.24, 0.24]
                .into_iter()
                .min_by(|a, b| cost(*a).total_cmp(&cost(*b)))
                .unwrap_or(0.0);
            heading += drift + turn;
        }
        let next = p + unit(heading) * step;
        if land.walkable(next) {
            p = next;
            path.points.push(p);
            path.over.push(false);
            continue;
        }
        let mid = |b: &Bridge| b.a.lerp(b.b, 0.5);
        let Some(b) = land
            .crossing(p, heading)
            .filter(|b| bridges.iter().all(|o| mid(o).distance(mid(b)) > BRIDGE_GAP_M))
        else {
            break;
        };
        bridges.push(b);
        path.points.extend([b.a, b.b]);
        path.over.extend([false, true]);
        p = b.b;
        heading = angle(b.b - b.a);
        if let Way::To(_) = way {
            way = Way::Open; // that was the water it was going to
        }
    }
    path
}

/// Point and heading `at` metres along a path.
pub(super) fn along(path: &[DVec2], mut at: f64) -> Option<(DVec2, f64)> {
    for w in path.windows(2) {
        let d = w[1] - w[0];
        let l = d.length();
        if at <= l && l > 0.0 {
            return Some((w[0] + d * (at / l), angle(d)));
        }
        at -= l;
    }
    None
}

pub(super) fn length(path: &[DVec2]) -> f64 {
    path.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// A line that plots are laid out along, on some of its sides.
struct Frontage {
    points: Vec<DVec2>,
    sides: &'static [f64],
    /// Where the first plot may start, and how far back from the line plots stand (m).
    start: f64,
    back: f64,
    street: Option<usize>,
}

/// Length and width of the royal granary (m, before `HOUSE_SCALE`), the best first.
const GRANARY_SIZES: [DVec2; 2] = [DVec2::new(11.0, 6.0), DVec2::new(9.0, 5.4)];
/// Half the size of a square with room for it (m): long side across the way to water.
const SQUARE_HALF_M: DVec2 = DVec2::new(17.0 * HOUSE_SCALE, 10.0 * HOUSE_SCALE);

/// The whole plan of a settlement round `hearth`, grown to `DEFAULT_DENSITY`.
pub fn layout(
    world: &World,
    cell_m: f64,
    rivers: &[RiverSegment],
    hearth: DVec2,
    seed: u32,
) -> Settlement {
    let s = HOUSE_SCALE;
    let tau = std::f64::consts::TAU;
    let streams = channels_near(rivers, hearth, REACH_M).collect();
    let land = Land { world, cell_m, streams };

    // The way to water first; it goes on over a stream if it can.
    let water = land.nearest_water(hearth, 8).filter(|w| w.distance(hearth) < 450.0);
    let base = water.map_or(hash01(seed, 0, 1) * tau, |w| angle(w - hearth));
    let len = |k: u32| (130.0 + hash01(seed, k, 3) * 60.0) * s;
    let salt = |k: u32| seed ^ (k * 977 + 1);
    let mut bridges: Vec<Bridge> = Vec::new();
    let mut streets: Vec<Path> = Vec::new();
    let from_green = |heading: f64| hearth + unit(heading) * 7.0 * s;
    let to = water.map_or(Way::Open, Way::To);
    let first = len(0).max(water.map_or(0.0, |w| w.distance(hearth)));
    streets.push(walk(&land, from_green(base), base, first, to, salt(0), &mut bridges));
    let at_crossing = |b: &&Bridge| b.a.distance(hearth) < HEARTH_BACK_M * 2.0;
    if let Some(&main) = bridges.first().filter(at_crossing) {
        // Streets along both banks from the bridge, up and down stream; the far ones later.
        let c = land.channel(main.a.lerp(main.b, 0.5), 0.0).expect("a bridge has a stream");
        for (n, head) in [main.a, main.b].into_iter().enumerate() {
            let start = c.p + c.side(head) * (c.hw + RIVERSIDE_M);
            for (m, t) in [c.dir, -c.dir].into_iter().enumerate() {
                let k = (1 + n * 2 + m) as u32;
                let bank = Way::Bank(c.hw * 0.6);
                let mut path = walk(&land, start, angle(t), len(k), bank, salt(k), &mut bridges);
                path.late = n as f64 * 30.0 * s;
                path.leaves = streets[0].over.iter().position(|o| *o).map(|at| (0, at));
                streets.push(path);
            }
        }
        let heading = base + tau * 0.5 + (hash01(seed, 5, 2) - 0.5) * 0.7;
        streets.push(walk(&land, from_green(heading), heading, len(5), Way::Open, salt(5), &mut bridges));
    } else {
        let arms = 3 + seed % 2;
        for k in 1..arms {
            let bend = (hash01(seed, k, 2) - 0.5) * 0.5;
            let heading = base + f64::from(k) / f64::from(arms) * tau + bend;
            streets.push(walk(&land, from_green(heading), heading, len(k), Way::Open, salt(k), &mut bridges));
        }
    }
    // The land round about, looked at only where it is not simple.
    let lie = std::cell::OnceCell::new();
    let lie = || lie.get_or_init(|| Lie::new(&land, hearth));
    // Up a hillside a street needs planning. The one to a crossing near by is short, and so are
    // those along banks.
    let hilly = |p: &Path| matches!(p.way, Way::Open | Way::To(_)) && p.steep_at(&land, HILLY).is_some();
    let crosses = bridges.first().is_some_and(|b| at_crossing(&b));
    if streets.iter().skip(usize::from(crosses)).any(hilly) {
        let ways = lie().ways();
        let all = std::mem::take(&mut streets);
        for (k, path) in all.into_iter().enumerate() {
            if !hilly(&path) || (k == 0 && crosses) {
                streets.push(path);
                continue;
            }
            let heading = angle(path.points[1] - path.points[0]);
            if let Some(better) = lie().street(&ways, &streets, heading, len(k as u32)) {
                streets.push(better);
            }
        }
    }
    // Along the shore, both ways from where the hearth is nearest to it.
    let by_sea = land.open_water_near(hearth, 5);
    if let Some(at) = by_sea.then(|| lie().to_shore()).flatten().filter(|p| p.distance(hearth) < 330.0) {
        shore_streets(&land, lie(), at, &mut streets, &mut bridges, |k| (len(k) * 1.2, salt(k)));
    }
    for k in 0..streets.len() {
        // Nobody gets to one that leaves where another no longer goes.
        let lost = streets[k].leaves.is_some_and(|(from, at)| at >= streets[from].points.len());
        if let Some(n) = if lost { Some(0) } else { streets[k].steep_at(&land, TOO_STEEP).map(|j| j - 1) } {
            streets[k].cut(n);
        }
    }
    // Those that led nowhere, but for any that others leave.
    let kept: Vec<bool> = (0..streets.len()).map(|k| streets[k].points.len() >= 3).collect();
    for k in 0..streets.len() {
        while let Some((from, at)) = streets[k].leaves {
            if kept[from] {
                streets[k].leaves = Some((from, at.min(streets[from].points.len() - 1)));
                break;
            }
            streets[k].leaves = streets[from].leaves;
        }
    }
    let number: Vec<usize> = kept.iter().scan(0, |n, k| { let was = *n; *n += usize::from(*k); Some(was) }).collect();
    for path in &mut streets {
        path.leaves = path.leaves.map(|(from, at)| (number[from], at));
    }
    streets.retain(|p| p.points.len() >= 3);
    // A lane off each street that is not itself on a bank.
    for k in 0..streets.len() {
        let kh = k as u32;
        if matches!(streets[k].way, Way::Bank(_) | Way::Shore) {
            continue;
        }
        let at = length(&streets[k].points) * (0.45 + 0.2 * hash01(seed, kh, 20));
        let Some((p, h)) = along(&streets[k].points, at) else { continue };
        let side = if hash01(seed, kh, 21) < 0.5 { -1.0 } else { 1.0 };
        let heading = h + side * (1.35 + 0.3 * hash01(seed, kh, 22));
        let mut none = bridges.clone();
        let mut path = walk(&land, p, heading, 95.0 * s, Way::Open, seed ^ (kh * 977 + 501), &mut none);
        // It ends at a stream, or short of any other street.
        let clear = (3..path.points.len()).find(|&i| {
            path.over[i]
                || streets.iter().flat_map(|o| &o.points).any(|r| r.distance(path.points[i]) < 26.0 * s)
        });
        let n = clear.unwrap_or(path.points.len());
        let n = path.steep_at(&land, TOO_STEEP).map_or(n, |j| n.min(j - 1));
        path.cut(n);
        path.late = 40.0 * s;
        let near = |i: &usize| streets[k].points[*i].distance(p);
        let nearest = (0..streets[k].points.len()).min_by(|a, b| near(a).total_cmp(&near(b)));
        path.leaves = nearest.map(|i| (k, (i + 1).min(streets[k].points.len() - 1)));
        if n >= 5 && !path.over.contains(&true) {
            streets.push(path);
        }
    }
    let street_points: Vec<DVec2> = streets.iter().flat_map(|p| p.points.iter().copied()).collect();

    // The square, as big as there is dry ground for.
    let square = [1.0, 0.8, 0.6, 0.45]
        .map(|f| Rect { c: hearth, yaw: base + tau * 0.25, half: SQUARE_HALF_M * f });
    let square = square.into_iter().find(|r| land.dry(r)).unwrap_or(square[3]);

    // Plots: a row along each side of the square and down each side of each street, each plot
    // starting where the last one ended.
    let corners = square.corners();
    let mut fronts: Vec<Frontage> = Vec::new();
    for k in 0..4 {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        let on = (b - a).normalize() * 5.0 * s; // a plot may stand round the corner a little
        let points = vec![a - on, b + on];
        fronts.push(Frontage { points, sides: &[-1.0], start: 0.0, back: STREET_HALF_M, street: None });
    }
    // Those along the shore first: plots by the water are few.
    let shore = |k: &usize| matches!(streets[*k].way, Way::Shore);
    let (first, rest): (Vec<usize>, Vec<usize>) = (0..streets.len()).partition(shore);
    for k in first.into_iter().chain(rest) {
        let path = &streets[k];
        fronts.push(Frontage {
            points: path.points.clone(),
            sides: &[-1.0, 1.0],
            start: 5.0 * s,
            back: STREET_HALF_M + VERGE_M,
            street: Some(k),
        });
    }
    let mut parcels: Vec<Parcel> = Vec::new();
    let mut cluster = 0; // the square's
    let mut row = 0;
    for front in &fronts {
        let total = length(&front.points);
        for &side in front.sides {
            row += 1;
            let gable_on = hash01(seed, row, 30) < 0.4;
            let mut at = front.start;
            let mut in_row = 0;
            let mut i = row * 64;
            while at < total {
                i += 1;
                let width = (15.0 + 6.0 * hash01(seed, i, 31)) * s;
                let Some((p, h)) = along(&front.points, at + width * 0.5) else { break };
                let out = unit(h + side * std::f64::consts::FRAC_PI_2);
                // Rect-local +y points away from the street on either side.
                let yaw = if side > 0.0 { h } else { h + std::f64::consts::PI };
                let full = (30.0 + 14.0 * hash01(seed, i, 32)) * s;
                // As deep as the neighbours leave room for.
                let fit = [1.0, 0.75, 0.55].into_iter().find_map(|f| {
                    let half = DVec2::new(width, full * f) * 0.5;
                    let r = Rect { c: p + out * (front.back + half.y), yaw, half };
                    let steep = land.gradient(r.c).length() > 0.32 || land.rise(&r) > PLOT_RISE_M;
                    let clear = !parcels.iter().any(|t| t.rect.overlaps(&r, 2.0))
                        && !street_points.iter().any(|q| r.distance(*q) < STREET_HALF_M)
                        && !square.overlaps(&r, 0.0);
                    (clear && !steep && land.dry(&r)).then_some(r)
                });
                let Some(rect) = fit else {
                    at += 4.0 * s;
                    in_row = 0;
                    continue;
                };
                if in_row % 5 == 0 {
                    cluster += 1;
                }
                let ps = seed ^ (parcels.len() as u32 + 1).wrapping_mul(0x9E37_79B9);
                let mut parcel = Parcel::new(rect, Purpose::Residential, 0.0, cluster, ps);
                parcel.first = in_row == 0;
                parcel.gable_on = gable_on;
                parcel.street = front.street.and_then(|k| {
                    let last = front.points.iter().rposition(|q| rect.distance(*q) < 8.0 * s);
                    last.map(|j| (k, j))
                });
                parcels.push(parcel);
                in_row += 1;
                at += width;
            }
        }
    }

    // The order plots are taken in: near the green first, near water a little earlier.
    let mut order: Vec<(f64, usize)> = parcels
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let d = p.rect.c.distance(hearth);
            let late = p.street.map_or(0.0, |(k, _)| streets[k].late);
            (d * (0.8 + 0.4 * hash01(seed, i as u32, 33)) + late, i)
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = order.len().max(1) as f32;
    for (rank, &(_, i)) in order.iter().enumerate() {
        parcels[i].taken = rank as f32 / n * FULL_AT;
    }

    // The hall takes the highest of the plots on the square, the market the widest of the
    // others; the nearest plots stand in where too few front the square.
    let (mut central, others): (Vec<usize>, Vec<usize>) =
        order.iter().map(|o| o.1).partition(|i| parcels[*i].street.is_none());
    central.extend(others.into_iter().take(2_usize.saturating_sub(central.len())));
    let height = |i: &usize| land.height(parcels[*i].rect.c);
    let hall = central.iter().copied().max_by(|a, b| height(a).total_cmp(&height(b)));
    let width = |i: &usize| parcels[*i].rect.half.x;
    let market =
        central.into_iter().filter(|i| Some(*i) != hall).max_by(|a, b| width(a).total_cmp(&width(b)));
    if let Some(i) = market {
        parcels[i].state.purpose = Purpose::Market;
        parcels[i].shown.purpose = Purpose::Market;
        parcels[i].taken = 0.12; // there has to be somebody to trade with
    }
    let mut common = Parcel::new(square, Purpose::Square, 0.0, 0, seed);
    common.hall = hall.map(|i| parcels.remove(i).rect);
    parcels.insert(0, common);
    let rows = parcels.len() - 1;
    // The farms leave a way open past the end of each street, for roads.
    let mut kept_open = street_points.clone();
    for path in &streets {
        if let [.., a, b] = path.points[..] {
            let on = (b - a).normalize_or_zero();
            kept_open.extend((0..40).map(|k| b + on * f64::from(k) * 6.0));
        }
    }
    fields(&mut parcels, &land, hearth, &kept_open, cluster + 1, seed);
    for p in parcels.iter_mut().filter(|p| p.state.purpose == Purpose::Farmland) {
        p.way_in = way_in(&land, &p.rect, &streets);
    }
    for p in &mut parcels {
        p.village = seed;
        p.build();
    }

    let tilled = parcels.len() - 1 - rows;
    let mut out = Settlement {
        hearth,
        streets: Vec::new(),
        crossings: Vec::new(),
        promenades: promenades(&land, &streets, &bridges, seed),
        parcels,
        rows,
        tilled,
        size: 0.0,
        shown_size: 0.0,
        ways_out: false,
        landmark_tree: None,
        streams: Vec::new(),
        played: false,
        folk: None,
        changes: Vec::new(),
        missed: false,
    };
    let r = out.radius();
    out.streams = land.streams.iter().filter(|c| c.p.distance(hearth) < r).map(|c| (c.p, c.hw)).collect();
    for (k, path) in streets.iter().enumerate() {
        for j in (1..path.points.len()).filter(|j| path.over[*j]) {
            let pieces = bridge(path.points[j - 1], path.points[j], seed ^ j as u32);
            out.crossings.push(Crossing { street: k, at: j, pieces, built: 0.0 });
        }
        let last = path.points.len() - 1;
        out.streets.push(Street {
            points: path.points.clone(),
            over: path.over.clone(),
            least: if k == 0 { path.over.iter().position(|o| *o).unwrap_or(last) } else { 0 },
            way_out: false,
            in_field: false,
            leaves: path.leaves,
            banks: banks(&land, path),
            reach: 0,
            drawn: 0.0,
        });
    }

    // The big tree: on the edge of the green, away from the way to water.
    let a = base + std::f64::consts::PI + (hash01(seed, 3, 12) - 0.5) * 1.2;
    let tree = (0..12).map(|j| hearth + unit(a + f64::from(j) * 0.5) * 8.0 * s).find(|t| {
        out.parcels[1..].iter().all(|p| p.rect.distance(*t) > 4.0 * s)
            && street_points.iter().all(|q| q.distance(*t) > 5.0 * s)
    });
    out.landmark_tree = tree.filter(|t| land.walkable(*t));
    out.grow(DEFAULT_DENSITY);
    out.settle();
    out
}

/// Streets along the shore, both ways from `at`, and one from the hearth to there if none comes by.
/// `of` is the length of the `k`th street, and its seed.
fn shore_streets(land: &Land, lie: &Lie, at: DVec2, streets: &mut Vec<Path>, bridges: &mut Vec<Bridge>, of: impl Fn(u32) -> (f64, u32)) {
    const NEAR_M: f64 = 14.0;
    let near = |streets: &[Path]| {
        let on_line = |p: DVec2| lie.shore(p).is_some_and(|s| (s.distance(p) - WATERFRONT_M).abs() < NEAR_M);
        let points = streets.iter().enumerate().flat_map(|(k, s)| s.points.iter().enumerate().map(move |(j, p)| (k, j, *p)));
        // Not one that runs along the water itself.
        let points = points.filter(|(k, j, p)| *j > 0 && !matches!(streets[*k].way, Way::Bank(_)) && on_line(*p));
        points.min_by(|a, b| a.2.distance(at).total_cmp(&b.2.distance(at)))
    };
    let mut from = near(streets);
    if from.is_none() {
        let hearth = lie.hearth();
        let way = at - hearth;
        let start = hearth + way.normalize_or_zero() * 7.0 * HOUSE_SCALE;
        let mut path = walk(land, start, angle(way), way.length() + 60.0, Way::To(at), of(20).1, bridges);
        // It has got there once it goes away again.
        let nearest = (0..path.points.len()).min_by(|a, b| path.points[*a].distance(at).total_cmp(&path.points[*b].distance(at)));
        path.cut(nearest.map_or(1, |n| n + 1));
        streets.push(path);
        from = near(streets);
    }
    let Some((k, j, p)) = from else { return };
    for (n, left) in [true, false].into_iter().enumerate() {
        let mut path = lie.along_shore(land, p, left, of(21 + n as u32).0);
        path.leaves = Some((k, j));
        streets.push(path);
    }
}

/// The bridge from `a` to `b`, by the size of the town: timber, then stone.
fn bridge(a: DVec2, b: DVec2, seed: u32) -> Pieces {
    const STONE_AT: f32 = 0.5;
    let long = a.distance(b);
    let timber = House {
        kind: Kind::Bridge,
        pos: a.lerp(b, 0.5),
        yaw: angle(b - a) as f32,
        length: long as f32,
        width: 3.2 * HOUSE_SCALE as f32,
        wall_m: 0.8,
        wall: Wall::Boards,
        seed,
        // It carries the street until the stone one stands.
        span: Span { from: 0.0, until: STONE_AT + 0.27 },
        ..PLAIN
    };
    let stone = House { wall: Wall::Stone, wall_m: (long * 0.075) as f32, span: Span::from(STONE_AT), ..timber };
    let shade = Plot {
        pos: timber.pos,
        yaw: timber.yaw,
        half: [timber.length * 0.5, timber.width * 0.5],
        kind: PlotKind::Footprint,
        span: Span::from(-1.0),
        amount: 1.0,
        look: 0,
        sides: Vec::new(),
    };
    Pieces { houses: vec![timber, stone], plots: vec![shade] }
}

/// A fishery's landing stage: a bridge of `Wall::Timber`, that `jetty_sdf` in art/houses.wgsl draws.
fn landing_stage(at: DVec2, yaw: f64, seed: u32) -> House {
    House { kind: Kind::Bridge, pos: at, yaw: yaw as f32, length: DOCK_LONG_M as f32, width: 4.6, wall_m: 1.2, seed, span: Span::from(0.6), ..PLAIN }
}

/// A bridge that carries a road from `a` to `b` out in the country, and the shade under it:
/// timber over a stream, stone over a river.
pub(super) fn road_bridge(a: DVec2, b: DVec2, seed: u32) -> (House, Plot) {
    let p = bridge(a, b, seed);
    (p.houses[usize::from(a.distance(b) > 26.0)], p.plots[0].clone())
}

/// A seed for what stands at a place.
pub(super) fn hash_at(p: DVec2) -> u32 {
    (hash01(p.x as i64 as u32, p.y as i64 as u32, 90) * 4_294_967_295.0) as u32
}

/// A building of `length` x `width` at rect-local `(x, y)`, turned by `turn`.
struct Volume {
    x: f64,
    y: f64,
    turn: f64,
    length: f64,
    width: f64,
    wall: f64,
    /// Roof height per metre of width.
    pitch: f64,
}

fn push_volume(out: &mut Pieces, on: &Rect, v: &Volume, look: House) {
    let yaw = (on.yaw + v.turn) as f32;
    let pos = on.at(v.x, v.y);
    out.plots.push(Plot {
        pos,
        yaw,
        half: [(v.length * 0.5) as f32, (v.width * 0.5) as f32],
        kind: PlotKind::Footprint,
        span: look.span,
        amount: 1.0,
        look: 0,
        sides: Vec::new(),
    });
    out.houses.push(House {
        pos,
        yaw,
        length: v.length as f32,
        width: v.width as f32,
        wall_m: v.wall as f32,
        roof_m: (v.width * v.pitch) as f32,
        ..look
    });
}

fn push_ground(out: &mut Pieces, on: &Rect, kind: PlotKind, c: DVec2, half: DVec2, from: f32) {
    out.plots.push(Plot {
        pos: on.at(c.x, c.y),
        yaw: on.yaw as f32,
        half: [half.x as f32, half.y as f32],
        kind,
        span: Span::from(from),
        amount: 1.0,
        look: 0,
        sides: Vec::new(),
    });
}

const PLAIN: House = House {
    kind: Kind::Building,
    pos: DVec2::ZERO,
    yaw: 0.0,
    length: 0.0,
    width: 0.0,
    wall_m: 0.0,
    roof_m: 0.0,
    door_side: -1.0,
    roof: Roof::Thatch,
    wall: Wall::Timber,
    grown: Grown::Fruit,
    trim: Trim::NONE,
    hip: 0.0,
    age: 0.5,
    chimney: false,
    door: false,
    seed: 0,
    span: Span { from: 0.0, until: 2.0 },
    built: 1.0,
    ruin: 0.0,
};

/// Hedges down one side of a plot (`both` for the first in a row) and along its back.
fn hedge(out: &mut Pieces, on: &Rect, both: bool, from: f32, seed: u32) {
    let s = HOUSE_SCALE;
    let h = on.half;
    let mut run = |a: DVec2, b: DVec2, salt: u32| {
        let n = (a.distance(b) / (5.0 * s)).ceil().max(1.0);
        for j in 0..n as u32 {
            let hs = seed ^ (salt * 31 + j).wrapping_mul(0x85EB_CA77);
            let kind = hash01(hs, 1, 40);
            if kind < 0.16 {
                continue; // a gap
            }
            // Here and there it has grown out into a thicket.
            let grown = if kind > 0.84 { 1.9 } else { 1.0 };
            let end = |j: u32| on.croft(a.lerp(b, f64::from(j) / n));
            let (p, q) = (end(j), end(j + 1));
            let c = p.lerp(q, 0.5);
            out.houses.push(House {
                kind: Kind::Hedge,
                pos: on.at(c.x, c.y),
                yaw: (on.yaw + angle(q - p)) as f32,
                length: p.distance(q) as f32 + 0.6,
                width: ((1.0 + 0.6 * hash01(hs, 2, 40)) * s * grown) as f32,
                wall_m: ((0.8 + 0.7 * hash01(hs, 3, 40)) * s * grown) as f32,
                seed: hs,
                span: Span::from(from),
                ..PLAIN
            });
        }
    };
    let front = -h.y + 3.0 * s;
    run(DVec2::new(h.x, front), DVec2::new(h.x, h.y), 1);
    run(DVec2::new(h.x, h.y), DVec2::new(-h.x, h.y), 2);
    if both {
        run(DVec2::new(-h.x, h.y), DVec2::new(-h.x, front), 3);
    }
}

/// Sets down what was laid out square on a house plot, from the `from`th building and mark on, as
/// it was really built: gone with its plot, and turned a little by `turn`.
fn settle_in(out: &mut Pieces, on: &Rect, from: (usize, usize), turn: f64) {
    let Some(pos) = out.houses.get(from.0).map(|h| h.pos).or(out.plots.get(from.1).map(|p| p.pos)) else { return };
    let along = unit(on.yaw);
    let own = DVec2::new((pos - on.c).dot(along), (pos - on.c).dot(along.perp()));
    let to = on.croft(own);
    let to = on.at(to.x, to.y);
    let moved = |p: DVec2| to + unit(turn).rotate(p - pos);
    for h in &mut out.houses[from.0..] {
        h.pos = moved(h.pos);
        h.yaw += turn as f32;
    }
    for p in &mut out.plots[from.1..] {
        p.pos = moved(p.pos);
        p.yaw += turn as f32;
    }
}

/// The shape of a home as first built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Cottage,
    /// Small and low, its roof coming down all round.
    Cot,
    /// A hall with a wing across one end.
    Winged,
    /// A longhouse, people at one end and cattle at the other.
    Byre,
    /// The roof runs on down over a room along the back.
    Outshot,
}

/// Where a home has its outbuilding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Barn {
    None,
    /// Down one side of the yard.
    Side,
    /// Across the far end of the plot.
    Back,
    /// Down one side, set down anyhow.
    Skewed,
}

/// What a home is like, before its measurements: from its own seed, in the ways of its village.
struct HomePlan {
    form: Form,
    gable_on: bool,
    /// How far back from the front of its plot, past the least (m, before `HOUSE_SCALE`).
    back: f64,
    /// Turned out of line with the street (radians).
    askew: f64,
    barn: Barn,
    shed: bool,
    /// As first built, and as rebuilt taller.
    look: House,
    tall: House,
    pitch: f64,
    /// With a wing at the back.
    rear: bool,
}

/// One of a few by weight, `at` from 0 to 1.
fn pick<T: Copy>(at: f64, from: &[(T, f64)]) -> T {
    let mut left = at * from.iter().map(|f| f.1).sum::<f64>();
    for (what, w) in from {
        left -= w;
        if left < 0.0 {
            return *what;
        }
    }
    from[from.len() - 1].0
}

impl HomePlan {
    fn new(t: &Parcel) -> Self {
        let r = |k: u32| hash01(t.seed, k, 51);
        // What a village has to hand, and what it is used to.
        let way = |k: u32| hash01(t.village, k, 52);
        let stony = (way(0) * 0.7 - 0.25).clamp(0.04, 0.4);
        let leaning = |k: u32| 0.25 + 1.6 * way(k).powi(2);
        // Side on or gable on to the street: a row has its habit, and not all keep to it.
        let gable_on = if t.gable_on { t.rect.half.x < 5.2 * HOUSE_SCALE || r(23) < 0.6 } else { r(23) < 0.25 };
        let across = f64::from(u8::from(!gable_on));
        let form = pick(
            r(0),
            &[
                (Form::Cottage, 1.2),
                (Form::Cot, 0.7),
                (Form::Winged, 1.0 * across),
                (Form::Byre, 0.8 * across),
                (Form::Outshot, 0.8),
            ],
        );
        let wall = if r(1) < stony { Wall::Stone } else { Wall::Timber };
        let earth = if form == Form::Cot { 2.0 } else { 0.7 };
        let frame = |at: f64, earth: f64| {
            pick(at, &[(Frame::Square, leaning(1)), (Frame::Close, leaning(2)), (Frame::Crossed, leaning(3)), (Frame::Cob, leaning(4) * earth)])
        };
        // Most are limed white.
        let wash = u8::from(r(3) < 0.1 + 0.25 * way(5));
        let shutters = pick(r(4), &[(0, 2.0), (1, 1.0), (2, 0.3), (3, 0.3)]);
        let stone = wall == Wall::Stone;
        let trim = Trim {
            wash,
            frame: frame(r(2), earth),
            shade: (r(5) * 4.0) as u8 & 3,
            shutters,
            dormers: if form != Form::Cot && r(6) < 0.3 { 1 + u8::from(r(7) < 0.5) } else { 0 },
            stack: if stone || r(8) < 0.25 { 1 } else { 0 },
            porch: r(9) < 0.3,
            jetty: false,
            outshot: form == Form::Outshot,
        };
        let roof = Roof::Thatch;
        let hip = match form {
            Form::Cot => 0.7 + 0.3 * r(11),
            Form::Winged => 0.0,
            _ => [0.0, 0.0, 0.45, 0.6][(r(11) * 4.0) as usize & 3],
        };
        let look = House { roof, wall, hip: hip as f32, trim, ..PLAIN };
        let wall = if r(12) < stony { Wall::Stone } else { Wall::Timber };
        let framed = wall == Wall::Timber;
        let tall = House {
            wall,
            roof: if r(13) < 0.25 { Roof::Tile } else { Roof::Thatch },
            hip: if r(14) < 0.2 { 0.5 } else { 0.0 },
            trim: Trim {
                frame: frame(r(15), 0.3),
                shade: (r(16) * 4.0) as u8 & 3,
                dormers: (r(17) * 2.2) as u8,
                stack: if framed { (r(18) * 1.4) as u8 } else { 1 + u8::from(r(18) < 0.2) },
                jetty: framed && r(19) < 0.35,
                porch: r(20) < 0.25,
                ..trim
            },
            ..PLAIN
        };
        let barn = pick(r(24), &[(Barn::Side, 1.0), (Barn::Back, 1.0), (Barn::Skewed, 0.6), (Barn::None, 0.5)]);
        Self {
            form,
            gable_on,
            // Some stand well back behind a garden.
            back: if r(25) < 0.3 { 3.0 + 4.5 * r(26) } else { 1.6 * r(26) },
            askew: (r(27) - 0.5) * if r(28) < 0.3 { 0.5 } else { 0.16 },
            barn,
            shed: r(29) < 0.45,
            look,
            tall,
            pitch: 0.55 + 0.13 * r(21) + if form == Form::Cot { 0.08 } else { 0.0 },
            rear: matches!(form, Form::Cottage) && !gable_on && r(22) < 0.7,
        }
    }
}

/// What a household builds on its plot, in the order it builds it.
fn build_home(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (seed, on) = (t.seed, &t.rect);
    let quarter = std::f64::consts::FRAC_PI_2;
    let r = |k: u32| hash01(seed, k, 50);
    let h = t.rect.half;
    let plan = HomePlan::new(t);
    let flip = if r(0) < 0.5 { -1.0 } else { 1.0 };
    let age = r(1) as f32;

    push_ground(out, on, PlotKind::Toft, DVec2::ZERO, h, 0.0);
    hedge(out, on, t.first, 0.02, seed);

    let first = (out.houses.len(), out.plots.len());

    let town = t.shown.purpose == Purpose::Townhouse;
    let look = House {
        door_side: if plan.gable_on { flip as f32 } else { -1.0 },
        age,
        chimney: true,
        door: true,
        seed,
        ..plan.look
    };

    // The house: along the street, or gable end to it against one side of the plot.
    let most = if plan.gable_on { h.y } else { h.x * 2.0 - 2.0 * s };
    let (length, width, wall) = match plan.form {
        Form::Cot => ((6.4 + 1.4 * r(2)) * s, (4.5 + 0.5 * r(3)) * s, (2.4 + 0.3 * r(9)) * s),
        Form::Winged => ((10.5 + 1.8 * r(2)) * s, (4.8 + 0.6 * r(3)) * s, (2.7 + 0.4 * r(9)) * s),
        _ => ((7.8 + 3.6 * r(2)) * s, (4.8 + 1.0 * r(3)) * s, (2.6 + 0.7 * r(9)) * s),
    };
    let length = length.min(most);
    // As far back as leaves half the plot behind the house.
    let deep = if plan.gable_on { length } else { width };
    let setback = (1.2 * s + plan.back * s).min((h.y - deep).max(1.2 * s));
    let (turn, x, y) = if plan.gable_on {
        (quarter, flip * (h.x - width * 0.5 - 1.2 * s), -h.y + setback + length * 0.5)
    } else {
        // With a byre on the end it stands to one side of the plot.
        let off = if matches!(plan.form, Form::Byre) { 1.0 } else { r(5) };
        (0.0, flip * (h.x - length * 0.5 - 1.0 * s) * off, -h.y + setback + width * 0.5)
    };
    let back = y + if plan.gable_on { length } else { width } * 0.5;
    // In time a taller house stands in its place, and a townhouse always has it, under a plain
    // roof of red tiles.
    let rebuilt = if town { 0.65 } else if r(6) < 0.4 { 0.6 + 0.1 * r(7) as f32 } else { 2.0 };
    let cottage = Volume { x, y, turn, length, width, wall, pitch: plan.pitch };
    push_volume(out, on, &cottage, House { span: Span { from: 0.0, until: rebuilt }, ..look });
    const RED: u8 = 0;
    let new = House { age: age * 0.5, span: Span::from(rebuilt), door_side: look.door_side, chimney: true, door: true, seed, ..plan.tall };
    let new = if town { House { roof: Roof::Tile, hip: 0.0, trim: Trim { shade: RED, ..new.trim }, ..new } } else { new };
    let plain = |trim: Trim| Trim { dormers: 0, stack: 0, porch: false, jetty: false, outshot: false, ..trim };
    if rebuilt < 1.0 {
        let broad = width * (1.0 + 0.12 * r(30));
        let tall = Volume { wall: (3.7 + 0.8 * r(31)) * s, pitch: if town { 0.55 } else { 0.5 + 0.14 * r(32) }, width: broad, ..cottage };
        push_volume(out, on, &tall, new);
    }
    if town {
        // Its timber is brought first.
        for k in 0..2u32 {
            let stack = Volume { x: -flip * h.x * 0.4, y: back + (1.6 + 2.0 * f64::from(k)) * s, turn: 0.0, length: 4.6 * s, width: 1.3 * s, wall: s, pitch: 0.3 };
            let span = Span { from: 0.47 + 0.05 * k as f32, until: TIMBER_UNTIL };
            push_volume(out, on, &stack, House { wall: Wall::Boards, age: 0.1, seed: seed ^ (k + 2), span, ..PLAIN });
        }
    }
    let part = House { chimney: false, door: false, trim: plain(look.trim), ..look };
    // What is built on to it. A townhouse gets tiles on that too, last of all.
    let push_part = |out: &mut Pieces, v: &Volume, from: f32, look: House| {
        const TILED_AT: f32 = 0.78;
        let until = if town { TILED_AT } else { 2.0 };
        push_volume(out, on, v, House { span: Span { from, until }, ..look });
        if town {
            push_volume(out, on, v, House { roof: Roof::Tile, hip: 0.0, trim: Trim { shade: RED, ..look.trim }, span: Span::from(until), ..look });
        }
    };

    match plan.form {
        // A wing across one end, its gable to the street and a little forward of the rest.
        Form::Winged if length > 10.2 * s => {
            let ww = 3.7 * s;
            let wing = Volume {
                x: x + flip * (length * 0.5 - ww * 0.5),
                y: y + 0.1 * s,
                turn: quarter,
                length: width + (1.2 + 0.8 * r(33)) * s,
                width: ww,
                wall: wall * (1.1 + 0.25 * r(34)),
                pitch: plan.pitch + 0.1,
            };
            push_volume(out, on, &wing, House { hip: 0.0, span: Span { from: 0.16, until: rebuilt }, ..part });
            if rebuilt < 1.0 {
                // Rebuilt with the rest, in the same stuff.
                let wing = Volume { wall: 3.4 * s, length: wing.length + 0.12 * width, ..wing };
                let look = House { roof: new.roof, wall: new.wall, age: age * 0.5, hip: 0.0, trim: plain(new.trim), ..part };
                push_volume(out, on, &wing, House { span: Span::from(rebuilt + 0.02), ..look });
            }
        }
        // The cattle live under the same roof line, in a lower, rougher end.
        Form::Byre => {
            let room = most - length;
            if room > 2.8 * s {
                let long = room.min((4.0 + 2.0 * r(33)) * s);
                let byre = Volume {
                    x: x - flip * (length + long - 0.6 * s) * 0.5,
                    y: y + 0.15 * s,
                    length: long,
                    width: width * 0.9,
                    wall: wall * 0.84,
                    ..cottage
                };
                let wall = if look.wall == Wall::Stone { Wall::Stone } else { Wall::Boards };
                push_part(out, &byre, 0.1, House { wall, ..part });
            }
        }
        _ => {}
    }

    // A rear wing off one end, so the house turns round its yard.
    let room = h.y - back;
    if plan.rear && room > 9.0 * s {
        let ww = width * 0.82;
        let wl = (5.0 + 2.5 * r(12)) * s;
        let wing = Volume {
            x: x + flip * (length * 0.5 - ww * 0.5),
            y: back + wl * 0.5 - 0.6 * s,
            turn: quarter,
            length: wl,
            width: ww,
            wall: wall * 0.92,
            pitch: cottage.pitch,
        };
        push_part(out, &wing, 0.22, part);
    }
    // No two houses quite in line.
    settle_in(out, on, first, plan.askew);

    // The worn yard: from the street past the door to the back of the house.
    let depth = (back + 3.5 * s + h.y).min(h.y * 1.4);
    let yard = DVec2::new(h.x * 0.8, depth * 0.5);
    push_ground(out, on, PlotKind::Yard, DVec2::new(0.0, -h.y + yard.y), yard, 0.0);

    // An outbuilding: along the side of the yard away from the house's end, or across the back.
    let bw = (3.6 + 1.0 * r(13)) * s;
    let bl = (4.6 + 4.2 * r(14)) * s;
    let shed = House {
        wall: if look.wall == Wall::Stone && r(35) < 0.6 { Wall::Stone } else { Wall::Boards },
        door_side: -flip as f32,
        hip: if r(36) < 0.3 { 0.6 } else { 0.0 },
        seed: seed ^ 0x51,
        span: Span::from(0.08 + 0.12 * r(15) as f32),
        trim: Trim { shade: (r(37) * 4.0) as u8 & 3, outshot: r(38) < 0.3, ..plain(look.trim) },
        ..part
    };
    if room > 14.0 * s && plan.barn != Barn::None {
        let across = plan.barn == Barn::Back;
        // Across the back it leaves the other half to the garden.
        let bl = if across { bl.min((h.x - 1.6 * s).max(4.0 * s)) } else { bl };
        let (bx, by) = if across { (bl, bw) } else { (bw, bl) };
        let end = h.y - by * 0.5 - 1.3 * s;
        let barn = Volume {
            x: -flip * (h.x - bx * 0.5 - 1.3 * s),
            y: if across { end } else { (back + (3.5 + 6.0 * r(39)) * s + by * 0.5).min(end) },
            turn: if across { 0.0 } else { quarter },
            length: bl,
            width: bw,
            wall: (1.9 + 0.4 * r(40)) * s,
            pitch: 0.6,
        };
        let first = (out.houses.len(), out.plots.len());
        push_volume(out, on, &barn, shed);
        settle_in(out, on, first, (r(17) - 0.5) * if plan.barn == Barn::Skewed { 0.9 } else { 0.25 });
    }
    // A sty or a hen house close behind the house.
    if plan.shed && !plan.rear && room > 11.0 * s {
        let (length, width) = ((2.6 + 0.9 * r(41)) * s, 2.3 * s);
        let x = flip * (h.x - length * 0.5 - (1.2 + 2.0 * r(42)) * s);
        let sty = Volume { x, y: back + 2.3 * s, turn: 0.0, length, width, wall: 1.3 * s, pitch: 0.5 };
        let first = (out.houses.len(), out.plots.len());
        push_volume(out, on, &sty, House { hip: 0.0, seed: seed ^ 0x52, span: Span::from(0.14), trim: plain(look.trim), ..shed });
        settle_in(out, on, first, (r(43) - 0.5) * 0.8);
    }

    // A garden before a house that stands well back.
    if setback > 4.4 * s {
        let half = DVec2::new(h.x * 0.3, (setback - 2.4 * s) * 0.5);
        push_ground(out, on, PlotKind::Garden, DVec2::new(-flip * h.x * 0.55, -h.y + 1.3 * s + half.y), half, 0.04);
    }
    // Garden beds on the open side behind the house.
    if room > 11.0 * s {
        let half = DVec2::new(h.x * 0.4, (room - 6.0 * s).min(11.0 * s) * 0.5);
        let c = DVec2::new(flip * h.x * 0.42, h.y - half.y - 2.2 * s);
        let first = (out.houses.len(), out.plots.len());
        push_ground(out, on, PlotKind::Garden, c, half, 0.02);
        settle_in(out, on, first, (r(18) - 0.5) * 0.3);
    }
}

/// The common ground: a trodden green with a well, later paved, and the hall beside it.
fn build_square(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let on = &t.rect;
    push_ground(out, on, PlotKind::Green, DVec2::ZERO, on.half, 0.0);
    push_ground(out, on, PlotKind::Paved, DVec2::ZERO, on.half, 0.3);
    // Off to one side: the ways and the hearth keep the middle.
    let well = Volume { x: on.half.x * 0.55, y: 0.0, turn: 0.0, length: 2.9 * s, width: 2.9 * s, wall: 2.1 * s, pitch: 0.4 };
    push_volume(out, on, &well, House { kind: Kind::Well, seed: t.seed, span: Span::from(0.06), ..PLAIN });
    if let Some(hall) = &t.hall {
        build_hall(out, hall, t.seed);
    }
}

/// The hall: stone, slated, with a tower, on a walled green of its own.
fn build_hall(out: &mut Pieces, on: &Rect, seed: u32) {
    let h = on.half;
    push_ground(out, on, PlotKind::Toft, DVec2::ZERO, h, 0.0);
    hedge(out, on, true, 0.1, seed);
    push_nave(out, on, seed, 0.45);
}

/// A church: the same, on a house plot, its nave begun when the place is `at` built up.
fn build_nave(out: &mut Pieces, on: &Rect, seed: u32, at: f32) {
    push_ground(out, on, PlotKind::Toft, DVec2::ZERO, on.half, 0.0);
    hedge(out, on, true, 0.02, seed);
    let s = HOUSE_SCALE;
    push_ground(out, on, PlotKind::Yard, DVec2::new(0.0, -on.half.y + 3.0 * s), DVec2::new(2.5 * s, 3.0 * s), 0.0);
    push_nave(out, on, seed, at);
}

/// The level at which a church has been made into a cathedral.
pub const CATHEDRAL_LEVEL: u8 = 180;

/// A church, and the cathedral that is made out of it where it stands. A transept and a choir are built
/// on to it first, then a tower on either side of its door. A higher nave takes the place of the old one
/// between them, and last comes a spire over the crossing.
fn build_church(out: &mut Pieces, on: &Rect, seed: u32) {
    build_nave(out, on, seed, 0.05);
    for h in out.houses.iter_mut().filter(|h| h.kind == Kind::Building) {
        h.span.until = 1.5;
    }
    let s = HOUSE_SCALE;
    let h = on.half;
    let quarter = std::f64::consts::FRAC_PI_2;
    let look = House { roof: Roof::Slate, wall: Wall::Stone, age: 0.15, seed, ..PLAIN };
    let front = -h.y + 3.4 * s;
    let (wide, tower) = (7.0 * s, 3.5 * s);
    let choir = 3.2 * s;
    let long = (h.y * 2.0 - 4.6 * s - choir).min(19.0 * s);
    push_ground(out, on, PlotKind::Paved, DVec2::new(0.0, (front - h.y) * 0.5), DVec2::new(wide * 0.5 + tower, (front + h.y) * 0.5), 1.15);

    let cross = front + long * 0.66;
    let arm = (h.x - 0.6 * s).min(7.0 * s) - wide * 0.5;
    for (k, side) in [(0u32, -1.0), (1, 1.0)] {
        let transept = Volume { x: side * (wide + arm) * 0.5, y: cross, turn: 0.0, length: arm, width: 5.2 * s, wall: 6.2 * s, pitch: 0.95 };
        push_volume(out, on, &transept, House { seed: seed ^ (0x81 + k), span: Span::from(1.02 + 0.06 * k as f32), ..look });
        let west = Volume { x: side * (wide + tower) * 0.5, y: front + tower * 0.5, turn: 0.0, length: tower, width: tower, wall: 14.6 * s, pitch: 2.0 };
        push_volume(out, on, &west, House { hip: 1.0, seed: seed ^ (0x83 + k), span: Span::from(1.2 + 0.06 * k as f32), ..look });
    }
    let end = Volume { x: 0.0, y: front + long + choir * 0.5, turn: quarter, length: choir, width: 5.0 * s, wall: 5.6 * s, pitch: 0.8 };
    push_volume(out, on, &end, House { hip: 0.8, seed: seed ^ 0x85, span: Span::from(1.1), ..look });
    let nave = Volume { x: 0.0, y: front + long * 0.5, turn: quarter, length: long, width: wide, wall: 7.6 * s, pitch: 0.95 };
    push_volume(out, on, &nave, House { door: true, span: Span::from(1.42), ..look });
    let spire = Volume { x: 0.0, y: cross, turn: 0.0, length: 2.2 * s, width: 2.2 * s, wall: 15.0 * s, pitch: 3.0 };
    push_volume(out, on, &spire, House { hip: 1.0, seed: seed ^ 0x86, span: Span::from(1.58), ..look });
}

/// The level of the green of a village in the game, and that at which a royal granary stands on it.
pub const GREEN_LEVEL: u8 = 14;
pub const GRANARY_LEVEL: u8 = 70;
/// The level at which the first of it is built.
const GRANARY_FROM: f32 = 0.2;

/// The royal granary, on `at`: high blind walls of stone under tiles, a hoist under a gable of its own
/// on the side of the fire at `hearth`, and a smaller store against either end.
fn push_granary(out: &mut Pieces, at: &Rect, hearth: DVec2, seed: u32) {
    let s = HOUSE_SCALE;
    let front = if (hearth - at.c).dot(unit(at.yaw).perp()) < 0.0 { -1.0 } else { 1.0 };
    let h = at.half;
    let look = House { roof: Roof::Tile, wall: Wall::Stone, door_side: front as f32, age: 0.15, seed: blind(seed), ..PLAIN };
    let store = 1.9 * s;
    let hoist = 1.3 * s;
    let main = Volume { x: 0.0, y: -front * hoist * 0.5, turn: 0.0, length: (h.x - store) * 2.0, width: h.y * 2.0 - hoist, wall: 6.4 * s, pitch: 0.95 };
    push_volume(out, at, &main, House { hip: 0.35, trim: Trim { dormers: 2, ..Trim::NONE }, span: Span::from(GRANARY_FROM), ..look });
    let gable = Volume { x: 0.0, y: front * (h.y - hoist * 0.5), turn: std::f64::consts::FRAC_PI_2, length: hoist, width: 2.6 * s, wall: 6.8 * s, pitch: 0.9 };
    push_volume(out, at, &gable, House { wall: Wall::Boards, seed: seed ^ 0x91, span: Span::from(0.5), ..look });
    for (k, side) in [(0u32, -1.0), (1, 1.0)] {
        let end = Volume { x: side * (h.x - store * 0.5), y: main.y, turn: 0.0, length: store, width: main.width * 0.8, wall: 3.0 * s, pitch: 0.8 };
        push_volume(out, at, &end, House { door: false, seed: blind(seed ^ (0x92 + k)), span: Span::from(0.36 + 0.06 * k as f32), ..look });
    }
}

/// A long stone building with a tower at the end by the street, begun at level `at`.
fn push_nave(out: &mut Pieces, on: &Rect, seed: u32, at: f32) {
    let s = HOUSE_SCALE;
    let h = on.half;
    let look = House {
        roof: Roof::Slate,
        wall: Wall::Stone,
        age: 0.4,
        door: true,
        seed,
        span: Span::from(at),
        ..PLAIN
    };
    let turn = std::f64::consts::FRAC_PI_2;
    let length = (15.0 * s).min(h.y * 1.3);
    let width = 7.0 * s;
    let y = -h.y + 8.5 * s + length * 0.5;
    push_volume(out, on, &Volume { x: 0.0, y, turn, length, width, wall: 4.6 * s, pitch: 0.75 }, look);
    let tw = 5.0 * s;
    let y = y - length * 0.5 - tw * 0.4;
    let look = House { hip: 1.0, span: Span::from(at + 0.15), ..look };
    push_volume(out, on, &Volume { x: 0.0, y, turn, length: tw, width: tw * 0.98, wall: 15.0 * s, pitch: 1.5 }, look);
}

/// A woodcutter's: a low boarded hut by the street, and behind it an open shed and stacks of
/// timber, one after another.
fn build_woodcutter(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h, seed) = (&t.rect, t.rect.half, t.seed);
    let r = |k: u32| hash01(seed, k, 51);
    let flip = if r(0) < 0.5 { -1.0 } else { 1.0 };
    push_ground(out, on, PlotKind::Toft, DVec2::ZERO, h, 0.0);
    hedge(out, on, t.first, 0.02, seed);
    push_ground(out, on, PlotKind::Yard, DVec2::new(0.0, -h.y * 0.15), DVec2::new(h.x * 0.85, h.y * 0.8), 0.0);

    let (length, width) = (7.5 * s, 4.8 * s);
    let hut = Volume {
        x: flip * (h.x - length * 0.5 - 1.2 * s),
        y: -h.y + width * 0.5 + 2.0 * s,
        turn: 0.0,
        length,
        width,
        wall: 2.5 * s,
        pitch: 0.6,
    };
    let look = House { wall: Wall::Boards, age: 0.5, chimney: true, door: true, seed, ..PLAIN };
    push_volume(out, on, &hut, look);
    let back = hut.y + width * 0.5;
    let shed = Volume {
        x: -flip * (h.x - 2.6 * s),
        y: back + 5.5 * s,
        turn: std::f64::consts::FRAC_PI_2,
        length: 7.5 * s,
        width: 4.0 * s,
        wall: 2.6 * s,
        pitch: 0.4,
    };
    let look = House { kind: Kind::Arcade, wall: Wall::Boards, seed: seed ^ 0x51, span: Span::from(0.3), ..PLAIN };
    push_volume(out, on, &shed, look);
    for k in 0..4u32 {
        let stack = Volume {
            x: flip * h.x * 0.38 + (r(k + 2) - 0.5) * s,
            y: back + (2.6 + 2.5 * f64::from(k)) * s,
            turn: (r(k + 6) - 0.5) * 0.14,
            length: 4.6 * s,
            width: 1.3 * s,
            wall: 1.0 * s,
            pitch: 0.3,
        };
        if stack.y + s < h.y {
            let look = House { wall: Wall::Boards, age: 0.1, seed: seed ^ (k + 2), span: Span::from(0.5 + 0.1 * k as f32), ..PLAIN };
            push_volume(out, on, &stack, look);
        }
    }
}

/// A huntsman's: a hipped stone lodge, a tall narrow smokehouse and a fenced run.
fn build_huntsman(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h, seed) = (&t.rect, t.rect.half, t.seed);
    let r = |k: u32| hash01(seed, k, 52);
    let flip = if r(0) < 0.5 { -1.0 } else { 1.0 };
    push_ground(out, on, PlotKind::Toft, DVec2::ZERO, h, 0.0);
    hedge(out, on, t.first, 0.02, seed);
    push_ground(out, on, PlotKind::Yard, DVec2::new(0.0, -h.y * 0.35), DVec2::new(h.x * 0.8, h.y * 0.6), 0.0);

    let (length, width) = (9.0 * s, 5.4 * s);
    let lodge = Volume {
        x: flip * (h.x - length * 0.5 - 1.2 * s),
        y: -h.y + width * 0.5 + 2.0 * s,
        turn: 0.0,
        length,
        width,
        wall: 2.8 * s,
        pitch: 0.7,
    };
    let look = House { wall: Wall::Stone, hip: 0.6, age: 0.6, chimney: true, door: true, seed, ..PLAIN };
    push_volume(out, on, &lodge, look);
    let back = lodge.y + width * 0.5;
    let smokehouse = Volume {
        x: -flip * (h.x - 2.6 * s),
        y: back + 3.5 * s,
        turn: 0.0,
        length: 3.0 * s,
        width: 2.8 * s,
        wall: 4.2 * s,
        pitch: 0.9,
    };
    let look = House { wall: Wall::Boards, chimney: true, age: 0.8, seed: seed ^ 0x51, span: Span::from(0.4), ..PLAIN };
    push_volume(out, on, &smokehouse, look);
    // The run: posts and rails round a square of the plot's back.
    let half = (h.x * 0.45).min((h.y - back) * 0.4);
    let c = DVec2::new(flip * h.x * 0.38, (h.y - half - 1.5 * s).max(back + half + s));
    for k in 0..4 {
        let out_to = unit(f64::from(k) * std::f64::consts::FRAC_PI_2) * half;
        let at = c + out_to;
        out.houses.push(House {
            kind: Kind::Grown,
            grown: Grown::Fence,
            pos: on.at(at.x, at.y),
            yaw: (on.yaw + angle(out_to) + std::f64::consts::FRAC_PI_2) as f32,
            length: (half * 2.0) as f32,
            width: 0.5,
            wall_m: 2.2,
            seed: seed ^ (k as u32 + 3),
            span: Span::from(0.6),
            ..PLAIN
        });
    }
}

/// A plot with its hedge, and a yard worn over most of it.
fn push_croft(out: &mut Pieces, t: &Parcel) {
    let h = t.rect.half;
    push_ground(out, &t.rect, PlotKind::Toft, DVec2::ZERO, h, 0.0);
    hedge(out, &t.rect, t.first, 0.02, t.seed);
    push_ground(out, &t.rect, PlotKind::Yard, DVec2::new(0.0, -h.y * 0.15), DVec2::new(h.x * 0.9, h.y * 0.8), 0.0);
}

/// Whether there is room for a volume among what is on a plot already. Heaps run together.
fn has_room(out: &Pieces, on: &Rect, v: &Volume) -> bool {
    let r = Rect { c: on.at(v.x, v.y), yaw: on.yaw + v.turn, half: DVec2::new(v.length, v.width) * 0.5 };
    let others = out.houses.iter().filter(|h| h.ruin == 0.0 && !matches!(h.kind, Kind::Hedge | Kind::Grown));
    others.into_iter().all(|h| !r.overlaps(&Rect { c: h.pos, yaw: f64::from(h.yaw), half: DVec2::new(f64::from(h.length), f64::from(h.width)) * 0.5 }, 0.0))
}

/// Stacked timber, or with `Kind::Quay` dressed stone: about `long` by `wide`.
fn push_stack(out: &mut Pieces, on: &Rect, kind: Kind, at: DVec2, size: DVec2, seed: u32, from: f32) {
    let s = HOUSE_SCALE;
    let high = if kind == Kind::Quay { 0.8 + 0.5 * hash01(seed, 1, 58) } else { 1.0 };
    let v = Volume { x: at.x, y: at.y, turn: (hash01(seed, 0, 58) - 0.5) * 0.14, length: size.x, width: size.y, wall: high * s, pitch: 0.3 };
    if !has_room(out, on, &v) {
        return;
    }
    let wall = if kind == Kind::Quay { Wall::Stone } else { Wall::Boards };
    push_volume(out, on, &v, House { kind, wall, age: 0.1, seed, span: Span::from(from), ..PLAIN });
}

/// A seed near `seed` whose chimney smokes: `house_rnd(h, 8u)` of art/houses.wgsl, where
/// `vs_smoke` lights only some hearths.
fn lit(seed: u32) -> u32 {
    (0..64).map(|k| seed ^ k << 4).find(|n| hash01(n & 0xffff, 8, 201) >= 0.4).unwrap_or(seed)
}

/// The same, for a stack of masonry two storeys high: one that also gets no window from
/// `wall_paint` there, in any of its four faces.
fn blind(seed: u32) -> u32 {
    let is_blind = |n: u32| {
        let salt = 239 + (n & 0xffff);
        let faces = [(0, 0.35), (1, 0.35), (2, 0.62), (3, 0.62)];
        faces.iter().all(|(face, share)| [0, 16].iter().all(|storey| hash01(*storey, *face, salt) >= *share))
    };
    (0..4096).map(|k| seed ^ k << 4).find(|n| lit(*n) == *n && is_blind(*n)).unwrap_or(seed)
}

/// A brewery: a long brewhouse of two storeys, a square malt kiln whose tiled roof runs up to a
/// point, a malt store, and hops on their poles at the back.
/// PLACEHOLDER in part: there are no barrels to stand in the yard.
fn build_brewery(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h, seed) = (&t.rect, t.rect.half, t.seed);
    let flip = if hash01(seed, 0, 53) < 0.5 { -1.0 } else { 1.0 };
    push_croft(out, t);

    let (length, width) = (9.5 * s, 5.4 * s);
    let house = Volume { x: flip * (h.x - length * 0.5 - 1.2 * s), y: -h.y + width * 0.5 + 1.8 * s, turn: 0.0, length, width, wall: 3.9 * s, pitch: 0.6 };
    let look = House { wall: Wall::Stone, roof: Roof::Tile, age: 0.4, door: true, seed, ..PLAIN };
    push_volume(out, on, &house, look);
    let back = house.y + width * 0.5;
    let side = 4.0 * s;
    let kiln = Volume { x: -flip * (h.x - side * 0.5 - 1.4 * s), y: back + side * 0.5 + 0.3 * s, turn: 0.0, length: side, width: side, wall: 4.6 * s, pitch: 1.35 };
    push_volume(out, on, &kiln, House { hip: 1.0, chimney: true, door: false, seed: lit(seed ^ 0x51), span: Span::from(0.3), ..look });
    let store = Volume { x: flip * (h.x - 3.4 * s), y: back + 4.3 * s, turn: std::f64::consts::FRAC_PI_2, length: 5.6 * s, width: 3.8 * s, wall: 2.4 * s, pitch: 0.6 };
    push_volume(out, on, &store, House { wall: Wall::Boards, roof: Roof::Thatch, door: false, seed: seed ^ 0x52, span: Span::from(0.55), ..look });
    // Poles as near together as a garden's, along the back on the kiln's side.
    let first = kiln.y + side * 0.5 + 2.0 * s;
    let rows = ((h.y - 1.8 * s - first) / 3.8).floor().clamp(0.0, 4.0) as u32;
    for (j, i) in (0..=rows).flat_map(|j| (0..5u32).map(move |i| (j, i))) {
        let q = on.croft(DVec2::new(-flip * (h.x - 2.9 * s - f64::from(i) * 3.2), first + f64::from(j) * 3.8));
        let at = on.at(q.x, q.y);
        if !has_room(out, on, &Volume { x: q.x, y: q.y, turn: 0.0, length: 3.0, width: 3.0, wall: 0.0, pitch: 0.0 }) {
            continue;
        }
        let own = seed ^ (j * 8 + i + 1).wrapping_mul(0x85EB_CA77);
        let high = 7.0 + 1.5 * hash01(own, 0, 53) as f32;
        let hop = House { kind: Kind::Grown, grown: Grown::Hop, pos: at, yaw: on.yaw as f32, length: 2.3, width: 2.3, roof_m: high, seed: own, ..PLAIN };
        out.houses.push(House { span: Span::from(0.62 + 0.04 * j as f32), ..hop });
    }
}

/// A bakery: a shop under tiles by the street with a stall for the loaves, the bakehouse behind it
/// with a broad low oven of stone at its end whose stack always smokes, a flour store, and firewood.
/// PLACEHOLDER in part: the oven is a squat hipped house, and the counter a market stall.
fn build_bakery(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h, seed) = (&t.rect, t.rect.half, t.seed);
    let flip = if hash01(seed, 0, 61) < 0.5 { -1.0 } else { 1.0 };
    push_croft(out, t);

    let court = 3.6 * s;
    push_ground(out, on, PlotKind::Paved, DVec2::new(0.0, -h.y + court * 0.5), DVec2::new(h.x - 1.0 * s, court * 0.5), 0.3);
    let (length, width) = (8.0 * s, 5.2 * s);
    let shop = Volume { x: flip * (h.x - length * 0.5 - 1.2 * s), y: -h.y + court + width * 0.5, turn: 0.0, length, width, wall: 3.6 * s, pitch: 0.75 };
    let look = House { roof: Roof::Tile, age: 0.3, door: true, seed, ..PLAIN };
    push_volume(out, on, &shop, look);
    // The oven stands against the gable, so that its fire is outside the timbered shop.
    let wide = 3.4 * s;
    let oven = Volume { x: shop.x - flip * (length + wide) * 0.5, y: shop.y + 0.4 * s, turn: 0.0, length: wide, width: wide, wall: 1.9 * s, pitch: 0.7 };
    push_volume(out, on, &oven, House { hip: 1.0, wall: Wall::Stone, chimney: true, door: false, seed: lit(seed ^ 0x51), span: Span::from(0.3), ..look });
    let stall = Volume { x: shop.x, y: -h.y + 1.7 * s, turn: 0.0, length: 4.2 * s, width: 2.2 * s, wall: 2.0 * s, pitch: 0.3 };
    push_volume(out, on, &stall, House { kind: Kind::Stall, door_side: -1.0, seed: seed ^ 0x52, span: Span::from(0.8), ..PLAIN });
    let back = shop.y + width * 0.5;
    let store = Volume { x: flip * (h.x - 3.2 * s), y: back + 3.6 * s, turn: std::f64::consts::FRAC_PI_2, length: 4.8 * s, width: 3.6 * s, wall: 2.3 * s, pitch: 0.7 };
    push_volume(out, on, &store, House { wall: Wall::Boards, roof: Roof::Thatch, door: false, seed: seed ^ 0x53, span: Span::from(0.5), ..look });
    for k in 0..2u32 {
        let at = DVec2::new(oven.x, back + (1.5 + 2.0 * f64::from(k)) * s);
        push_stack(out, on, Kind::Building, at, DVec2::new(3.0, 1.1) * s, seed ^ (k + 2), 0.6 + 0.1 * k as f32);
    }
}

/// An alehouse: a long timbered inn of two storeys across the plot, back from the street behind a
/// paved court, where ale is sold under awnings; stables behind.
/// PLACEHOLDER in part: the awnings are market stalls, for want of benches and a sign.
fn build_alehouse(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h, seed) = (&t.rect, t.rect.half, t.seed);
    let r = |k: u32| hash01(seed, k, 54);
    let flip = if r(0) < 0.5 { -1.0 } else { 1.0 };
    push_croft(out, t);

    let court = 5.4 * s;
    push_ground(out, on, PlotKind::Paved, DVec2::new(0.0, -h.y + court * 0.5), DVec2::new(h.x - 0.8 * s, court * 0.5), 0.4);
    let (length, width) = ((h.x * 2.0 - 3.0 * s).min(14.0 * s), 6.0 * s);
    let inn = Volume { x: 0.0, y: -h.y + court + width * 0.5, turn: 0.0, length, width, wall: 4.8 * s, pitch: 0.6 };
    let look = House { roof: Roof::Tile, hip: 0.4, age: 0.35, chimney: true, door: true, seed: lit(seed), ..PLAIN };
    push_volume(out, on, &inn, look);
    let back = inn.y + width * 0.5;
    let stable = Volume { x: flip * (h.x - 3.2 * s), y: back + 3.2 * s, turn: std::f64::consts::FRAC_PI_2, length: 5.0 * s, width: 3.8 * s, wall: 2.6 * s, pitch: 0.5 };
    push_volume(out, on, &stable, House { kind: Kind::Arcade, wall: Wall::Boards, seed: seed ^ 0x51, span: Span::from(0.4), ..PLAIN });
    // Either side of the door, facing whoever comes.
    for (k, side) in [(0u32, -1.0), (1, 1.0)] {
        let x = side * (h.x * 0.5 + 0.4 * s);
        let v = Volume { x, y: -h.y + 2.5 * s, turn: (r(k + 1) - 0.5) * 0.16, length: 4.0 * s, width: 2.5 * s, wall: 2.0 * s, pitch: 0.3 };
        let own = seed ^ (k + 1).wrapping_mul(0x85EB_CA77);
        push_volume(out, on, &v, House { kind: Kind::Stall, door_side: -1.0, seed: own, span: Span::from(0.65 + 0.15 * k as f32), ..PLAIN });
    }
}

/// A workshop: the crafters' open shop along the street with their rooms above it, a boarded
/// workroom behind, and stacks of the timber and stone they work.
fn build_workshop(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h, seed) = (&t.rect, t.rect.half, t.seed);
    let flip = if hash01(seed, 0, 55) < 0.5 { -1.0 } else { 1.0 };
    push_croft(out, t);

    let (length, width) = ((h.x * 2.0 - 3.0 * s).min(11.5 * s), 5.6 * s);
    let shop = Volume { x: 0.0, y: -h.y + width * 0.5 + 1.6 * s, turn: 0.0, length, width, wall: 4.9 * s, pitch: 0.55 };
    push_volume(out, on, &shop, House { kind: Kind::Arcade, roof: Roof::Slate, age: 0.3, seed, ..PLAIN });
    let back = shop.y + width * 0.5;
    let long = (7.0 * s).min(h.y - back - 1.6 * s);
    let room = Volume { x: flip * (h.x - 3.5 * s), y: back + 0.4 * s + long * 0.5, turn: std::f64::consts::FRAC_PI_2, length: long, width: 4.4 * s, wall: 2.8 * s, pitch: 0.6 };
    let look = House { wall: Wall::Boards, roof: Roof::Slate, age: 0.4, chimney: true, door: true, door_side: flip as f32, seed: seed ^ 0x51, span: Span::from(0.35), ..PLAIN };
    push_volume(out, on, &room, look);
    for k in 0..4u32 {
        let at = DVec2::new(-flip * h.x * 0.45, back + (1.7 + 2.2 * f64::from(k)) * s);
        if at.y + 1.6 * s < h.y {
            let kind = if k % 2 == 0 { Kind::Building } else { Kind::Quay };
            push_stack(out, on, kind, at, DVec2::new(4.2, 1.3) * s, seed ^ (k + 2), 0.55 + 0.1 * k as f32);
        }
    }
}

/// A cider press. PLACEHOLDER: made of parts there are already, and the press itself is not there.
fn build_cider_press(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h, seed) = (&t.rect, t.rect.half, t.seed);
    let flip = if hash01(seed, 0, 59) < 0.5 { -1.0 } else { 1.0 };
    push_croft(out, t);

    let (length, width) = (8.4 * s, 5.0 * s);
    let barn = Volume { x: flip * (h.x - length * 0.5 - 1.2 * s), y: -h.y + width * 0.5 + 1.8 * s, turn: 0.0, length, width, wall: 3.0 * s, pitch: 0.8 };
    let look = House { wall: Wall::Boards, roof: Roof::Thatch, age: 0.5, door: true, seed, ..PLAIN };
    push_volume(out, on, &barn, look);
    let back = barn.y + width * 0.5;
    let shed = Volume { x: -flip * (h.x - 3.2 * s), y: back + 2.4 * s, turn: std::f64::consts::FRAC_PI_2, length: 5.4 * s, width: 4.2 * s, wall: 2.6 * s, pitch: 0.5 };
    push_volume(out, on, &shed, House { kind: Kind::Arcade, door: false, seed: seed ^ 0x71, span: Span::from(0.35), ..look });
    push_stack(out, on, Kind::Building, DVec2::new(flip * h.x * 0.3, back + 1.5 * s), DVec2::new(3.2, 1.2) * s, seed ^ 7, 0.6);
    // Apple trees along the back.
    for (j, i) in (0..2u32).flat_map(|j| (0..4u32).map(move |i| (j, i))) {
        let own = seed ^ (j * 8 + i + 1).wrapping_mul(0x85EB_CA77);
        let w = 5.0 + hash01(own, 0, 59);
        let y = h.y - 4.2 - f64::from(j) * 7.0;
        let q = on.croft(DVec2::new((f64::from(i) - 1.5) * 7.0, y));
        let room = Volume { x: q.x, y: q.y, turn: 0.0, length: w, width: w, wall: 0.0, pitch: 0.0 };
        let its = Rect { c: on.at(q.x, q.y), yaw: on.yaw, half: DVec2::splat(w * 0.5) };
        let within = its.corners().into_iter().all(|c| t.distance(c) < 0.5);
        let crowded = out.houses.iter().any(|o| o.kind == Kind::Grown && o.pos.distance(its.c) < w * 1.5);
        if y < back + 1.0 || !within || crowded || !has_room(out, on, &room) {
            continue;
        }
        let tree = House { kind: Kind::Grown, grown: Grown::Fruit, pos: on.at(q.x, q.y), yaw: on.yaw as f32, length: w as f32, width: w as f32, wall_m: 2.4, roof_m: w as f32 * 0.86, seed: own, ..PLAIN };
        out.houses.push(House { span: Span::from(0.05 + 0.03 * i as f32), ..tree });
    }
}

/// A schoolhouse. PLACEHOLDER: made of parts there are already.
fn build_schoolhouse(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h, seed) = (&t.rect, t.rect.half, t.seed);
    let flip = if hash01(seed, 0, 57) < 0.5 { -1.0 } else { 1.0 };
    push_croft(out, t);

    let yard = 4.6 * s;
    push_ground(out, on, PlotKind::Paved, DVec2::new(0.0, -h.y + yard * 0.5), DVec2::new(h.x - 1.2 * s, yard * 0.5), 0.3);
    let wide = 2.6 * s;
    let (length, width) = ((h.x * 2.0 - 3.0 * s - wide).min(11.0 * s), 5.6 * s);
    let hall = Volume { x: -flip * wide * 0.5, y: -h.y + yard + width * 0.5, turn: 0.0, length, width, wall: 3.4 * s, pitch: 0.85 };
    let look = House { roof: Roof::Slate, age: 0.3, chimney: true, door: true, seed: lit(seed), ..PLAIN };
    push_volume(out, on, &hall, look);
    let tower = Volume { x: hall.x + flip * (length + wide) * 0.5, y: hall.y, turn: 0.0, length: wide, width: wide, wall: 6.6 * s, pitch: 1.3 };
    push_volume(out, on, &tower, House { hip: 1.0, wall: Wall::Stone, chimney: false, door: false, seed: seed ^ 0x61, span: Span::from(0.45), ..look });
    let shed = Volume { x: -flip * (h.x - 3.0 * s), y: hall.y + width * 0.5 + 3.4 * s, turn: 0.0, length: 4.0 * s, width: 3.0 * s, wall: 2.0 * s, pitch: 0.5 };
    push_volume(out, on, &shed, House { wall: Wall::Boards, door: false, chimney: false, age: 0.8, seed: seed ^ 0x62, span: Span::from(0.65), ..look });
}

/// The level at which a guild hall is finished. From there on it grows into a town hall.
pub const HALL_LEVEL: u8 = 56;
/// The same for a governor's hall, which a town hall grows into.
pub const GOVERNORS_LEVEL: u8 = 120;
/// The same for the hall of a kingdom's capital, which is a royal hall first and then a palace.
pub const ROYAL_LEVEL: u8 = 150;
pub const PALACE_LEVEL: u8 = 180;

/// A tall tiled hall behind a paved court. As a town hall it has two wings behind it, an arcade on
/// either side of the door and a bell tower over it: one more at each quarter of the way there.
/// A governor's has a range across the back as well, which closes the yard between the wings.
/// A royal hall has a taller tower and a turret at either end of its front, and in a palace the
/// hall between them is of stone under slate, with turrets at the back too.
fn build_guild_hall(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h, seed) = (&t.rect, t.rect.half, t.seed);
    push_croft(out, t);

    let court = 4.4 * s;
    push_ground(out, on, PlotKind::Paved, DVec2::new(0.0, -h.y + court * 0.5), DVec2::new(h.x - 1.0 * s, court * 0.5), 0.3);
    let (length, width) = ((h.x * 2.0 - 3.0 * s).min(12.0 * s), 6.0 * s);
    let hall = Volume { x: 0.0, y: -h.y + court + width * 0.5, turn: 0.0, length, width, wall: 4.8 * s, pitch: 0.75 };
    let trim = Trim { frame: Frame::Close, dormers: 2, stack: 2, ..Trim::NONE };
    let look = House { roof: Roof::Tile, trim, age: 0.2, chimney: true, door: true, seed: lit(seed), ..PLAIN };
    push_volume(out, on, &hall, House { span: Span { from: 0.0, until: 1.6 }, ..look });
    let stone = House { wall: Wall::Stone, roof: Roof::Slate, trim: Trim { dormers: 3, stack: 2, ..Trim::NONE }, ..look };
    push_volume(out, on, &Volume { wall: 5.6 * s, pitch: 0.9, ..hall }, House { span: Span::from(1.55), ..stone });

    let (front, back) = (hall.y - width * 0.5, hall.y + width * 0.5);
    let long = (4.8 * s).min(h.y - back - 1.0 * s);
    let wide = 3.8 * s;
    let between = length - wide * 2.0;
    for (k, side) in [(0u32, -1.0), (1, 1.0)] {
        let own = seed ^ (k + 1).wrapping_mul(0x85EB_CA77);
        let wing = Volume { x: side * (length - wide) * 0.5, y: back + long * 0.5, turn: std::f64::consts::FRAC_PI_2, length: long, width: wide, wall: 3.6 * s, pitch: 0.75 };
        push_volume(out, on, &wing, House { chimney: false, door: false, seed: own, span: Span::from(0.55 + 0.11 * k as f32), trim: Trim::NONE, ..look });
        let porch = 2.6 * s;
        let arcade = Volume { x: side * (length + porch) * 0.25, y: front - 1.1 * s, turn: 0.0, length: (length - porch) * 0.5, width: 2.2 * s, wall: 2.6 * s, pitch: 0.5 };
        push_volume(out, on, &arcade, House { kind: Kind::Arcade, roof: Roof::Tile, age: 0.2, seed: own ^ 0x71, span: Span::from(0.77), ..PLAIN });
    }
    let wide = 2.6 * s;
    let tower = Volume { x: 0.0, y: front - wide * 0.5, turn: 0.0, length: wide, width: wide, wall: 9.4 * s, pitch: 1.5 };
    let spire = House { hip: 1.0, roof: Roof::Slate, chimney: false, seed: seed ^ 0x72, span: Span { from: 0.88, until: 1.3 }, trim: Trim::NONE, ..look };
    push_volume(out, on, &tower, spire);
    let spire = House { wall: Wall::Stone, ..spire };
    push_volume(out, on, &Volume { wall: 12.0 * s, pitch: 2.2, ..tower }, House { span: Span::from(1.25), ..spire });
    let wide = 1.35 * s;
    for (k, side) in [(0u32, -1.0), (1, 1.0)] {
        let turret = Volume { x: side * (length + wide) * 0.5, y: front + wide * 0.5, turn: 0.0, length: wide, width: wide, wall: 7.4 * s, pitch: 1.9 };
        let look = House { door: false, seed: seed ^ (0x74 + k), span: Span::from(1.28), ..spire };
        push_volume(out, on, &turret, look);
        push_volume(out, on, &Volume { y: back + long - wide * 0.5, wall: 6.2 * s, ..turret }, House { seed: seed ^ (0x76 + k), span: Span::from(1.57), ..look });
    }
    let deep = 3.4 * s;
    let range = Volume { x: 0.0, y: back + long - deep * 0.5, turn: 0.0, length: between, width: deep, wall: 3.0 * s, pitch: 0.75 };
    push_volume(out, on, &range, House { chimney: false, door: false, seed: seed ^ 0x73, span: Span::from(1.05), trim: Trim::NONE, ..look });
}

/// A blacksmith's: a low slated forge of stone with a stack that stands well over it and always
/// smokes, an open shed for shoeing, and a charcoal store.
/// PLACEHOLDER in part: there is no anvil, nor any glow from the fire.
fn build_blacksmith(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h, seed) = (&t.rect, t.rect.half, t.seed);
    let flip = if hash01(seed, 0, 56) < 0.5 { -1.0 } else { 1.0 };
    push_croft(out, t);

    let (length, width) = (7.6 * s, 5.4 * s);
    let forge = Volume { x: flip * (h.x - length * 0.5 - 1.2 * s), y: -h.y + width * 0.5 + 1.8 * s, turn: 0.0, length, width, wall: 2.7 * s, pitch: 0.62 };
    let look = House { wall: Wall::Stone, roof: Roof::Slate, age: 0.7, door: true, seed, ..PLAIN };
    push_volume(out, on, &forge, look);
    let wide = 2.1 * s;
    let stack = Volume { x: forge.x - flip * (length + wide) * 0.5, y: forge.y, turn: 0.0, length: wide, width: wide, wall: 8.8 * s, pitch: 0.25 };
    push_volume(out, on, &stack, House { hip: 1.0, chimney: true, door: false, seed: blind(seed ^ 0x51), span: Span::from(0.2), ..look });
    let back = forge.y + width * 0.5;
    let shed = Volume { x: -flip * (h.x - 3.0 * s), y: back + 2.6 * s, turn: std::f64::consts::FRAC_PI_2, length: 6.0 * s, width: 4.2 * s, wall: 2.8 * s, pitch: 0.45 };
    push_volume(out, on, &shed, House { kind: Kind::Arcade, wall: Wall::Boards, roof: Roof::Slate, seed: seed ^ 0x52, span: Span::from(0.45), ..PLAIN });
    let store = Volume { x: flip * (h.x - 3.0 * s), y: back + 3.6 * s, turn: 0.0, length: 3.8 * s, width: 3.0 * s, wall: 2.0 * s, pitch: 0.5 };
    push_volume(out, on, &store, House { wall: Wall::Boards, door: false, age: 1.0, seed: seed ^ 0x53, span: Span::from(0.6), ..look });
    push_stack(out, on, Kind::Building, DVec2::new(flip * h.x * 0.1, back + 1.6 * s), DVec2::new(3.4, 1.2) * s, seed ^ 5, 0.75);
}

/// A workshop behind a townhouse: one low building along the back, with what its trade needs at one
/// end, and stacks before it. A brewhouse has its kiln there, a smithy its smoking stack, and a craft
/// shop is open to the yard.
fn build_small_works(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h, seed) = (&t.rect, t.rect.half, t.seed);
    let flip = if hash01(seed, 0, 60) < 0.5 { -1.0 } else { 1.0 };
    push_ground(out, on, PlotKind::Yard, DVec2::ZERO, h * 0.95, 0.0);

    let edge = 0.7 * s;
    let (wide, high, pitch) = match t.shown.purpose {
        Purpose::Brewery => (3.0 * s, 3.4 * s, 1.3),
        Purpose::Blacksmith => (1.6 * s, 6.4 * s, 0.25),
        _ => (0.0, 0.0, 0.0),
    };
    let (length, width) = ((h.x * 2.0 - 2.0 * edge - wide).min(6.6 * s), 4.0 * s);
    let y = h.y - edge - width * 0.5;
    let shop = Volume { x: flip * (h.x - edge - length * 0.5), y, turn: 0.0, length, width, wall: 2.5 * s, pitch: 0.6 };
    let end = Volume { x: shop.x - flip * (length + wide) * 0.5, y, turn: 0.0, length: wide, width: wide, wall: high, pitch };
    let look = House { wall: Wall::Stone, roof: Roof::Slate, age: 0.5, door: true, door_side: -1.0, seed, ..PLAIN };
    let at_end = House { hip: 1.0, chimney: true, door: false, span: Span::from(0.4), ..look };
    match t.shown.purpose {
        Purpose::Brewery => {
            push_volume(out, on, &shop, House { roof: Roof::Tile, ..look });
            push_volume(out, on, &end, House { roof: Roof::Tile, seed: lit(seed ^ 0x51), ..at_end });
        }
        Purpose::Blacksmith => {
            push_volume(out, on, &shop, look);
            push_volume(out, on, &end, House { seed: blind(seed ^ 0x51), ..at_end });
        }
        _ => push_volume(out, on, &shop, House { kind: Kind::Arcade, wall: Wall::Boards, roof: Roof::Slate, age: 0.3, door_side: -1.0, seed, ..PLAIN }),
    }
    let stone = t.shown.purpose == Purpose::Workshop;
    for k in 0..3u32 {
        let at = DVec2::new(-flip * (h.x - edge - 1.6 * s - 3.6 * s * f64::from(k)), y - width * 0.5 - 1.4 * s);
        if at.x.abs() + 1.5 * s < h.x && at.y - s > -h.y {
            let kind = if stone && k == 1 { Kind::Quay } else { Kind::Building };
            push_stack(out, on, kind, at, DVec2::new(2.8, 1.1) * s, seed ^ (k + 2), 0.6 + 0.1 * k as f32);
        }
    }
}

/// Room for works on a parcel, whose front (-y) is where one comes in: the plot within its
/// hedges, or the most that fits in a field's fence.
fn works_room(t: &Parcel) -> Rect {
    if t.land.is_empty() {
        return Rect { half: t.rect.half - 1.6 * HOUSE_SCALE, ..t.rect };
    }
    // (Of the ground alone: what stood on it before is on its way out.)
    let bare = Parcel { pieces: Pieces::default(), ..t.clone() }.grazing();
    let g = t.gate();
    let turns = (0..4).map(|k| f64::from(k) * std::f64::consts::FRAC_PI_2);
    let turn = turns.max_by(|a, b| unit(*a).perp().dot(-g).total_cmp(&unit(*b).perp().dot(-g))).unwrap_or(0.0);
    let half = if unit(turn).x.abs() > 0.5 { bare.half } else { DVec2::new(bare.half.y, bare.half.x) };
    Rect { yaw: bare.yaw + turn, half, ..bare }
}

/// The ground of works: fenced grass on open land, a plot like any other among the houses.
fn push_works_ground(out: &mut Pieces, t: &Parcel, on: &Rect) {
    if t.land.is_empty() {
        return push_croft(out, t);
    }
    let land = t.land.iter().map(|(at, _)| (*at, true)).collect();
    build_farmland(out, &Parcel { grass: Some(Stock::Sheep), farm: Farm::Pasture, land, ..t.clone() });
    push_ground(out, on, PlotKind::Yard, DVec2::ZERO, on.half * 1.15, 0.0);
}

/// Heaps of broken stone run together, about `wide` across. PLACEHOLDER: each is the rubble of a
/// building that never stood.
fn spoil(out: &mut Pieces, on: &Rect, at: DVec2, wide: f64, seed: u32, from: f32) {
    for k in 0..5u32 {
        let r = |n: u32| hash01(seed, k * 4 + n, 59);
        let off = unit(f64::from(k) * 2.5 + r(0)) * wide * if k == 0 { 0.0 } else { 0.27 };
        let size = wide * (0.42 + 0.16 * r(1));
        let v = Volume { x: at.x + off.x, y: at.y + off.y, turn: r(2) * 3.0, length: size * 1.15, width: size, wall: 0.4, pitch: 0.03 };
        if has_room(out, on, &v) {
            let look = House { wall: Wall::Stone, roof: Roof::Slate, ruin: 0.6, seed: seed ^ (k + 1).wrapping_mul(0x85EB_CA77), ..PLAIN };
            push_volume(out, on, &v, House { span: Span::from(from + 0.04 * k as f32), ..look });
        }
    }
}

/// A quarry: steps of rock round the back of a trodden floor, higher and higher, a hut and an open
/// shed at the front, and dressed stone in stacks.
/// PLACEHOLDER: the rock is the masonry of a quay, and stands on the ground: nothing can be dug
/// out of it yet.
fn build_quarry(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let seed = t.seed;
    let r = |k: u32| hash01(seed, k, 57);
    let on = &works_room(t);
    let h = on.half;
    let flip = if r(0) < 0.5 { -1.0 } else { 1.0 };
    push_works_ground(out, t, on);

    // Each step a ring of blocks round the back, from the inmost and lowest.
    const DEEP: f64 = 4.6;
    let steps = (((h.min_element() - 8.0) / DEEP) as u32).clamp(1, 3);
    for k in 0..steps {
        let radii = h - DEEP * (f64::from(steps - k) - 0.5);
        let ring = |a: f64| DVec2::new(a.cos(), a.sin()) * radii;
        let n = (radii.element_sum() * 1.7 / 6.0).round().max(4.0) as u32;
        // The higher, the less far round.
        let less = 0.03 + 0.05 * f64::from(k);
        let a = |i: u32| std::f64::consts::PI * (less * (0.4 + r(k + 1)) + (1.0 - less * 1.6) * f64::from(i) / f64::from(n));
        for i in 0..n {
            let own = seed ^ (k * 32 + i + 1).wrapping_mul(0x85EB_CA77);
            let (p, q) = (ring(a(i)), ring(a(i + 1)));
            let c = p.lerp(q, 0.5);
            // Lower towards its ends, where one walks out, and no two blocks split alike.
            let middle = ((a(i) + a(i + 1)) * 0.5).sin();
            let high = (1.8 + 2.7 * f64::from(k)) * (0.5 + 0.5 * middle) * (0.65 + 0.75 * hash01(own, 1, 57));
            let c = c * (1.0 - 1.8 * hash01(own, 3, 57) / radii.max_element());
            let turn = angle(q - p) + (hash01(own, 4, 57) - 0.5) * 0.5;
            let v = Volume { x: c.x, y: c.y, turn, length: p.distance(q) + 0.8, width: DEEP + 0.4, wall: high, pitch: 0.0 };
            let from = 0.08 + 0.22 * k as f32 + 0.2 * hash01(own, 2, 57) as f32;
            push_volume(out, on, &v, House { kind: Kind::Quay, wall: Wall::Stone, seed: own, span: Span::from(from), ..PLAIN });
        }
    }

    let front = -h.y + 2.4 * s;
    let hut = Volume { x: flip * (h.x - 3.2 * s), y: front, turn: 0.0, length: 6.0 * s, width: 4.2 * s, wall: 2.4 * s, pitch: 0.6 };
    push_volume(out, on, &hut, House { wall: Wall::Boards, chimney: true, door: true, seed, ..PLAIN });
    if h.x > 7.0 * s {
        let shed = Volume { x: -flip * (h.x - 2.8 * s), y: front, turn: 0.0, length: 5.0 * s, width: 3.6 * s, wall: 2.6 * s, pitch: 0.4 };
        push_volume(out, on, &shed, House { kind: Kind::Arcade, wall: Wall::Boards, seed: seed ^ 0x51, span: Span::from(0.35), ..PLAIN });
    }
    let inner = h - DEEP * f64::from(steps) - 1.5 * s;
    if inner.min_element() > 4.0 * s {
        spoil(out, on, DVec2::new(-flip * inner.x * 0.35, inner.y * 0.4), (inner.min_element() * 0.8).min(6.0 * s), seed ^ 9, 0.4);
    }
    // Stacks on the floor, clear of the way in.
    for k in 0..4u32 {
        let x = (f64::from(k % 2) - 0.5) * 4.4 * s;
        let y = front + (3.6 + 2.4 * f64::from(k / 2)) * s;
        if x.abs() + 1.6 * s < inner.x && y < inner.y * 0.6 {
            push_stack(out, on, Kind::Quay, DVec2::new(x, y), DVec2::new(2.8, 1.5) * s, seed ^ (k + 2), 0.5 + 0.1 * k as f32);
        }
    }
}

/// A mine: the shaft under its windlass, a tall boarded headhouse over it, a slated store for the
/// ore, pit props in stacks and spoil in heaps.
/// PLACEHOLDER: the shaft is a well writ large, and no tunnel leads into a hill.
fn build_mine(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let seed = t.seed;
    let flip = if hash01(seed, 0, 60) < 0.5 { -1.0 } else { 1.0 };
    let on = &works_room(t);
    let h = on.half;
    push_works_ground(out, t, on);

    let store = Volume { x: flip * (h.x - 3.9 * s), y: -h.y + 2.6 * s, turn: 0.0, length: 7.4 * s, width: 4.6 * s, wall: 2.6 * s, pitch: 0.55 };
    let look = House { wall: Wall::Stone, roof: Roof::Slate, age: 0.6, chimney: true, door: true, seed, ..PLAIN };
    push_volume(out, on, &store, look);
    let wide = 4.6 * s;
    let shaft = Volume { x: -flip * (h.x * 0.45).min(6.0 * s), y: 0.0, turn: 0.0, length: wide, width: wide, wall: 2.9 * s, pitch: 0.4 };
    push_volume(out, on, &shaft, House { kind: Kind::Well, seed: seed ^ 0x51, span: Span::from(0.1), ..PLAIN });
    let head = Volume { x: shaft.x + flip * 4.6 * s, y: 0.6 * s, turn: 0.0, length: 3.8 * s, width: 3.6 * s, wall: 7.0 * s, pitch: 0.9 };
    push_volume(out, on, &head, House { wall: Wall::Boards, hip: 0.6, chimney: false, door: false, seed: seed ^ 0x52, span: Span::from(0.3), ..look });
    for k in 0..3u32 {
        let at = DVec2::new(-flip * (h.x - 2.8 * s), -h.y + (1.2 + 2.0 * f64::from(k)) * s);
        if at.y + s < shaft.y - wide * 0.5 {
            push_stack(out, on, Kind::Building, at, DVec2::new(4.6, 1.3) * s, seed ^ (k + 2), 0.45 + 0.1 * k as f32);
        }
    }
    let back = wide * 0.5 + 1.2 * s;
    for k in 0..3u32 {
        let across = (f64::from(k) - 1.0) * h.x * 0.52;
        let size = (h.y - back).min(h.x * 0.6).min(8.0 * s) * (0.8 + 0.2 * hash01(seed, k, 60));
        if size > 2.0 * s {
            spoil(out, on, DVec2::new(across, h.y - size * 0.7), size, seed ^ (k + 11), 0.35 + 0.1 * k as f32);
        }
    }
}

/// A market: stalls down both sides of an open way, then paving, then a covered hall at the
/// back.
fn build_market(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h) = (&t.rect, t.rect.half);
    push_ground(out, on, PlotKind::Green, DVec2::ZERO, h, 0.0);
    push_ground(out, on, PlotKind::Paved, DVec2::ZERO, h - 0.6 * s, 0.3);
    let deep = 6.4 * s;
    let hall = Volume {
        x: 0.0,
        y: h.y - deep * 0.5 - 1.6 * s,
        turn: 0.0,
        length: (h.x * 2.0 - 3.0 * s).min(14.0 * s),
        width: deep,
        wall: 4.9 * s,
        pitch: 0.55,
    };
    let look = House {
        kind: Kind::Arcade,
        roof: Roof::Tile,
        age: 0.3,
        seed: t.seed,
        span: Span::from(0.45),
        ..PLAIN
    };
    push_volume(out, on, &hall, look);

    let (length, width, gap) = (3.3 * s, 2.5 * s, 4.4 * s);
    let room = hall.y - deep * 0.5 - 1.2 * s + h.y;
    let n = ((room / gap) as u32).clamp(1, 12);
    for k in 0..n * 2 {
        let r = |salt: u32| hash01(t.seed, k, 80 + salt);
        let side = if k % 2 == 0 { -1.0 } else { 1.0 };
        let stall = Volume {
            x: side * (h.x - width * 0.5 - 1.4 * s) + (r(0) - 0.5) * 0.8 * s,
            y: -h.y + (f64::from(k / 2) + 0.5) * gap + (r(1) - 0.5) * 0.8 * s,
            turn: std::f64::consts::FRAC_PI_2 + (r(2) - 0.5) * 0.16,
            length,
            width,
            wall: (1.9 + 0.3 * r(3)) * s,
            pitch: 0.3,
        };
        let look = House {
            kind: Kind::Stall,
            door_side: side as f32,
            seed: t.seed ^ (k + 1).wrapping_mul(0x85EB_CA77),
            // The ones by the street come first; here and there a pitch stays empty.
            span: Span::from(if k > 3 && r(4) < 0.18 { 2.0 } else { 0.5 * k as f32 / (n * 2) as f32 }),
            ..PLAIN
        };
        push_volume(out, on, &stall, look);
    }
}

/// A side of a shape whose corners go round it from `a` to `b`, about the origin: the way it
/// faces and how far off it is.
fn side(a: DVec2, b: DVec2) -> (DVec2, f64) {
    let n = -(b - a).normalize_or(DVec2::X).perp();
    let d = n.dot(a);
    if d < 0.0 { (-n, -d) } else { (n, d) }
}

/// `vnoise` of noise.wgsl.
fn vnoise(q: DVec2, salt: u32) -> f64 {
    let (i, f) = (q.floor(), q - q.floor());
    let s = f * f * (3.0 - 2.0 * f);
    let at = |x: i32, y: i32| hash01((i.x as i32 + x) as u32, (i.y as i32 + y) as u32, salt);
    let (a, b) = (at(0, 0) + (at(1, 0) - at(0, 0)) * s.x, at(0, 1) + (at(1, 1) - at(0, 1)) * s.x);
    a + (b - a) * s.y
}

/// How far the boundaries of the land stray at a place: `farm_warp` in deco.wgsl.
fn farm_warp(p: DVec2) -> DVec2 {
    let n = |lam: f64, salt: u32| DVec2::new(vnoise(p / lam, salt), vnoise(p / lam, salt + 1)) - 0.5;
    n(46.0, 401) * 15.0 + n(13.0, 403) * 3.6
}

impl Parcel {
    /// Where a place on it (own frame) lies to its outline as that strays.
    fn bent(&self, q: DVec2) -> DVec2 {
        let a = unit(self.rect.yaw);
        let w = farm_warp(self.rect.at(q.x, q.y));
        q + DVec2::new(w.dot(a), w.dot(a.perp()))
    }

    /// Just inside its gate, and just outside.
    pub(super) fn through_gate(&self) -> [DVec2; 2] {
        let gate = self.gate();
        let out = gate.normalize_or(DVec2::NEG_Y) * 5.0;
        [gate - out, gate + out].map(|q| {
            let q = self.unbent(q);
            self.rect.at(q.x, q.y)
        })
    }

    /// The largest rect of the shape of its own that lies within its fence, about its middle or,
    /// where there is a barn, to one side of that.
    pub(super) fn grazing(&self) -> Rect {
        let barns = self.pieces.houses.iter().filter(|h| h.kind == Kind::Building);
        let barns: Vec<Rect> = barns
            .map(|h| Rect { c: h.pos, yaw: f64::from(h.yaw), half: DVec2::new(f64::from(h.length), f64::from(h.width)) * 0.5 })
            .collect();
        let sized = |k: u32, (x, y): (i32, i32)| {
            let off = self.rect.half * DVec2::new(f64::from(x), f64::from(y)) * 0.1;
            Rect { c: self.rect.at(off.x, off.y), half: self.rect.half * (f64::from(k) / 20.0), yaw: self.rect.yaw }
        };
        let within = |r: &Rect| {
            let off = DVec2::from_angle(-self.rect.yaw).rotate(r.c - self.rect.c);
            (0..32).all(|i| {
                let d = DVec2::from_angle(f64::from(i) * std::f64::consts::TAU / 32.0);
                let q = off + d * (r.half.x / d.x.abs().max(1e-9)).min(r.half.y / d.y.abs().max(1e-9));
                self.inside(self.bent(q)) > 0.0 && self.is_free(q, 1.0)
            }) && !barns.iter().any(|b| b.overlaps(r, -2.0))
        };
        let mut about = vec![(0, 0)];
        if !barns.is_empty() {
            about.extend((-5..=5).flat_map(|x| (-5..=5).map(move |y| (x, y))));
        }
        let all = (4..=20).rev().flat_map(|k| about.iter().map(move |o| sized(k, *o)));
        all.into_iter().find(within).unwrap_or_else(|| sized(4, (0, 0)))
    }

    /// The place that `bent` takes to `q`.
    fn unbent(&self, q: DVec2) -> DVec2 {
        (0..6).fold(q, |p, _| (p + (q - self.bent(p))).lerp(p, 0.25))
    }
}

/// Spacing along and across the rows, and the headland left round them (m, as drawn). Keep in
/// step with art/farms.wgsl, which draws the same plants from further off.
const ORCHARD_M: [f32; 2] = [11.0, 12.0];
const VINE_M: [f32; 2] = [9.0, 5.0];
const HOP_M: [f32; 2] = [6.0, 7.0];
const HEADLAND_M: f32 = 7.0;

/// The lattice a farm is planted on (`planted_spot` in art/farms.wgsl): each spot's number and
/// place.
fn planted(h: DVec2, gap: [f32; 2]) -> impl Iterator<Item = (u32, u32, f64, f64)> {
    let most = |h: f64, gap: f32| ((h as f32 - HEADLAND_M) * 2.0 / gap).floor().max(0.0);
    let at = move |i: u32, n: f32, gap: f32| f64::from((i as f32 - 0.5 * n) * gap);
    let (nx, ny) = (most(h.x, gap[0]), most(h.y, gap[1]));
    (0..=nx as u32).flat_map(move |i| (0..=ny as u32).map(move |j| (i, j, at(i, nx, gap[0]), at(j, ny, gap[1]))))
}

/// Farmland, worked in its own way (`Farm`): the ground is drawn by art/farms.wgsl, what stands
/// on it by art/farm_plants.wgsl. Among the houses a field keeps its hedge.
fn build_farmland(out: &mut Pieces, t: &Parcel) {
    let s = HOUSE_SCALE;
    let (on, h) = (&t.rect, t.rect.half);
    let r = |k: u32| hash01(t.seed, k, 90);
    let small = t.street.is_some();
    let byte = (r(20) * 256.0) as u32;
    let reaped = 3 + (r(21) * 10.0) as u32;
    if t.is_yard {
        // It goes with the land, as its fence does.
        let ground = match t.farm {
            Farm::Garden => Some(PlotKind::Garden),
            Farm::Pasture => Some(PlotKind::Green),
            _ => None,
        };
        if let Some(kind) = ground {
            push_ground(out, on, kind, t.unbent(DVec2::ZERO), h - 2.5, 0.0);
        }
    } else {
        push_ground(out, on, PlotKind::Field, DVec2::ZERO, h, 0.0);
    }
    if let Some(p) = out.plots.last_mut().filter(|p| p.kind == PlotKind::Field) {
        p.look = t.farm as u32 | byte << 4 | reaped << 12;
        p.sides = t.sides().iter().map(|(n, d)| [angle(*n) as f32, *d as f32 - if small { 4.0 } else { 0.0 }]).collect();
        if small {
            let first = (0..p.sides.len()).min_by(|a, b| p.sides[*a][1].total_cmp(&p.sides[*b][1])).unwrap_or(0);
            p.sides.rotate_left(first);
        }
    }
    if small {
        hedge(out, on, t.first, 0.02, t.seed);
    }

    // The farm's buildings, at one end or the other of its long side.
    let end = if r(0) < 0.5 { -1.0 } else { 1.0 };
    let wide = h.x > h.y;
    let place = |far: f64, across: f64| if wide { (far, across) } else { (across, far) };
    let far = h.max_element();
    let fit = |(x, y): (f64, f64), room: f64| {
        let q = t.drawn_in(t.fit(DVec2::new(x, y), room), room);
        (q.x, q.y)
    };
    let barn_at = fit(place(-end * far, (r(22) - 0.5) * h.min_element()), 7.5 * s);
    let ricks = fit(place(end * far, (r(5) - 0.5) * h.min_element()), 7.5 * s);
    let rick_at = |k: u32| {
        let (x, y) = place(0.0, (f64::from(k) - 1.0) * 4.6 * s);
        (ricks.0 + x, ricks.1 + y + (r(k + 5) - 0.5) * s)
    };
    // A flock has its pasture to itself, but for the barn of the game's animal farms.
    let has_barn = !t.is_yard && (t.grass.is_none() || t.shown.purpose == Purpose::Pasture) && !matches!(t.farm, Farm::Garden | Farm::Dye | Farm::Meadow);
    let has_ricks = t.grass.is_none()
        && matches!(t.farm, Farm::Strips | Farm::Closes | Farm::Pasture)
        && DVec2::from(ricks).distance(barn_at.into()) > 13.0 * s;
    let clear = |x: f64, y: f64, room: f64| {
        let off = |(a, b): (f64, f64), m: f64| (x - a).abs().max((y - b).abs()) > m * s + room;
        // In true rows on land whose edges stray.
        let q = DVec2::new(x, y);
        t.inside(t.bent(q)) > if t.is_yard { 3.0 } else { 5.0 } && t.is_free(q, room + 2.0) && (!has_barn || off(barn_at, 5.5)) && (!has_ricks || (0..3).all(|k| off(rick_at(k), 2.2)))
    };

    // What is planted and put up.
    let variety = (byte & 15) as f32 / 15.0;
    let mut put = |x: f64, y: f64, turn: f64, size: [f64; 4], grown: Grown, from: f32| {
        if !t.is_free(DVec2::new(x, y), 1.0) {
            return;
        }
        let seed = t.seed ^ (out.houses.len() as u32 + 1).wrapping_mul(0x85EB_CA77);
        out.houses.push(House {
            kind: Kind::Grown,
            pos: on.at(x, y),
            yaw: (on.yaw + turn) as f32,
            length: size[0] as f32,
            width: size[1] as f32,
            wall_m: size[2] as f32,
            roof_m: size[3] as f32,
            age: variety,
            grown,
            seed,
            span: Span::from(from),
            ..PLAIN
        });
    };
    let front = -h.x + 2.0 * h.x * f64::from(reaped) / 15.0;
    // Set down by eye: a lattice with every piece a little off it, and some left out.
    let strewn = |gap: [f32; 2], salt: u32| {
        planted(h, gap).filter_map(move |(i, j, x, y)| {
            let k = |n: u32| hash01(i * 64 + j, n, salt ^ t.seed);
            (k(1) > 0.14).then(|| (x + (k(2) - 0.5) * 3.0, y + (k(3) - 0.5) * 3.0, k(4)))
        })
    };
    let fence = t.farm.is_fenced();
    let mut hedges = Vec::new();
    match t.farm {
        Farm::Strips | Farm::Closes => {
            if r(24) < 0.55 {
                let (x, y) = fit((h.x * (r(25) - 0.5), h.y * (r(26) - 0.5)), 6.0);
                put(x, y, r(27) * 6.0, [3.4, 3.2, 0.0, 5.0], Grown::Scarecrow, 0.05);
            }
        }
        Farm::Grain => {
            for (x, y, a) in strewn([10.0, 9.0], 96).filter(|p| p.0 < front - 6.0 && clear(p.0, p.1, 1.0)) {
                put(x, y, a * 6.0, [2.5, 2.5, 0.0, 2.7 + 0.5 * a], Grown::Stook, 0.1);
            }
        }
        Farm::Meadow => {
            for (x, y, a) in strewn([17.0, 14.0], 97).filter(|p| p.0 < front - 6.0 && clear(p.0, p.1, 0.0)) {
                let w = 4.2 + 1.6 * a;
                put(x, y, a * 6.0, [w, w, 0.0, 3.0 + 1.2 * a], Grown::Hay, 0.1);
            }
        }
        Farm::Orchard => {
            // Behind a house they stand closer, and nearer to the edge.
            let (within, gap) = if t.is_yard { (h + 3.0, [8.0, 8.5]) } else { (h, ORCHARD_M) };
            for (i, j, x, y) in planted(within, gap) {
                if hash01(i, j, 330 + byte) > 0.07 && clear(x, y, 3.0) {
                    let w = if t.is_yard { 5.0 } else { 6.6 } + 1.9 * hash01(i, j, 98);
                    put(x, y, 0.0, [w, w, 2.4, w * 0.86], Grown::Fruit, 0.02);
                }
            }
            for k in 0..if t.is_yard { 0 } else { (r(28) * 5.0) as u32 } {
                let (x, y) = fit((0.0, -h.y), 5.0);
                put(x + f64::from(k) * 3.4 - 6.0, y, std::f64::consts::PI, [2.0, 2.0, 0.9, 1.7], Grown::Hive, 0.1);
            }
        }
        Farm::Vineyard => {
            for (_, j, x, y) in planted(h, VINE_M).filter(|p| clear(p.2, p.3, 2.0)) {
                // Row by row out of step, or the stakes would line up across them.
                let x = x + (hash01(j, byte, 94) - 0.5) * 6.0;
                put(x, y, 0.0, [f64::from(VINE_M[0]), 1.8, 0.9, 2.0], Grown::Vine, 0.02);
            }
        }
        Farm::Hops => {
            for (i, j, x, y) in planted(h, HOP_M).filter(|p| clear(p.2, p.3, 1.5)) {
                put(x, y, 0.0, [2.3, 2.3, 0.0, 8.5 + 1.5 * hash01(i, j, 99)], Grown::Hop, 0.02);
            }
        }
        Farm::Pasture => {
            // A tree or two left for the shade.
            for k in 0..if t.grass.is_some() { 0 } else { 1 + (r(29) * 2.0) as u32 } {
                let (x, y) = (h.x * (r(30 + k) - 0.5) * 1.3, h.y * (r(33 + k) - 0.5) * 1.2);
                if clear(x, y, 5.0) {
                    let w = 11.0 + 4.0 * r(36 + k);
                    put(x, y, 0.0, [w, w, 4.4, w * 0.85], Grown::Fruit, 0.0);
                }
            }
        }
        Farm::Garden => {
            put(0.0, 0.0, r(27) * 6.0, [3.4, 3.2, 0.0, 5.0], Grown::Scarecrow, 0.05);
            // Beans up their poles, a row to a bed.
            for k in 0..4u32 {
                let (x, y) = (15.0 * ((r(40 + k) * 3.0).floor() - 1.0) + 3.0, 9.0 * ((r(44 + k) * 3.0).floor() - 1.0) + 4.5);
                for i in 0..4 {
                    let x = x + f64::from(i) * 2.6;
                    if t.inside(t.bent(DVec2::new(x, y))) > 3.0 {
                        put(x, y, 0.0, [1.3, 1.3, 0.0, 4.2], Grown::Hop, 0.08);
                    }
                }
            }
            for k in 0..if t.is_yard { 0 } else { (r(28) * 4.0) as u32 } {
                let (x, y) = fit((0.0, h.y), 5.0);
                put(x + f64::from(k) * 3.4 - 5.0, y, 0.0, [2.0, 2.0, 0.9, 1.7], Grown::Hive, 0.1);
            }
        }
        Farm::Dye => {}
    }
    // The boundary: a fence all round, or a hedge along what was hedged, set out along the line as
    // it strays. Along a house plot, that plot's own hedge is the boundary.
    let gate = t.gate();
    for (k, &(a, ours)) in t.land.iter().enumerate() {
        if !ours {
            continue;
        }
        let b = t.land[(k + 1) % t.land.len()].0;
        let n = (a.distance(b) / if fence { 9.0 } else { 8.0 }).round().max(1.0) as u32;
        let post = |j: u32| t.unbent(a.lerp(b, f64::from(j) / f64::from(n)));
        for j in 0..n {
            let (p, q) = (post(j), post(j + 1));
            let (c, long) = (p.lerp(q, 0.5), p.distance(q));
            let hs = t.seed ^ (k as u32 * 97 + j + 1).wrapping_mul(0x27D4_EB2F);
            let kind = hash01(hs, 1, 40);
            // Nor does it run in between two house plots.
            let near = t.against.iter().filter(|r| r.holds(on.at(c.x, c.y), 6.0)).count();
            if c.distance(gate) < 9.0 || near > 1 || !t.is_free(c, 1.0) || (!fence && kind < 0.12) {
                continue;
            }
            if fence {
                put(c.x, c.y, angle(q - p), [long, 0.5, 2.2, 0.0], Grown::Fence, 0.0);
            } else {
                hedges.push(House {
                    kind: Kind::Hedge,
                    pos: on.at(c.x, c.y),
                    yaw: (on.yaw + angle(q - p)) as f32,
                    length: long as f32 + 0.8,
                    width: ((1.1 + 0.7 * hash01(hs, 2, 40)) * s * if kind > 0.86 { 1.6 } else { 1.0 }) as f32,
                    wall_m: ((0.8 + 0.9 * hash01(hs, 3, 40)) * s * if kind > 0.86 { 1.8 } else { 1.0 }) as f32,
                    seed: hs,
                    span: Span::from(0.02),
                    ..PLAIN
                });
            }
        }
    }
    out.houses.append(&mut hedges);

    let look = House { wall: Wall::Boards, seed: t.seed, ..PLAIN };
    if has_ricks {
        for k in 0..3u32 {
            let width = (3.0 + 0.8 * r(k + 1)) * s;
            let (x, y) = rick_at(k);
            let rick = Volume { x, y, turn: r(k + 9), length: width * 1.1, width, wall: 0.9 * s, pitch: 0.6 };
            let look = House { hip: 1.0, age: 0.1, seed: t.seed ^ (k + 1), span: Span::from(0.25 + 0.1 * k as f32), ..look };
            push_volume(out, on, &rick, look);
        }
    }
    if has_barn {
        // Each farm builds in its own way: long or short, boards or stone, thatch or tile.
        // Along the side it stands by.
        let by = DVec2::new(barn_at.0, barn_at.1);
        let near = t.sides().into_iter().min_by(|a, b| (a.1 - by.dot(a.0)).total_cmp(&(b.1 - by.dot(b.0))));
        let turn = near.map_or(0.0, |(n, _)| angle(n.perp()));
        let length = ((8.0 + 4.0 * r(50)) * s).min(h.min_element() * 1.4);
        let barn = Volume {
            x: barn_at.0,
            y: barn_at.1,
            turn,
            length,
            width: (4.8 + 1.1 * r(51)) * s,
            wall: (2.4 + 0.7 * r(52)) * s,
            pitch: 0.56 + 0.14 * r(53),
        };
        let look = House {
            door_side: end as f32,
            age: 0.2 + 0.7 * r(54) as f32,
            roof: if r(55) < 0.15 { Roof::Tile } else { Roof::Thatch },
            wall: if r(56) < 0.3 { Wall::Stone } else { Wall::Boards },
            hip: [0.0, 0.0, 0.5][(r(57) * 3.0) as usize],
            span: Span::from(0.35 + 0.25 * r(58) as f32),
            ..look
        };
        let yard = DVec2::splat(8.0 * s).min(h);
        push_ground(out, on, PlotKind::Yard, by, yard, look.span.from);
        push_volume(out, on, &barn, look);
    }
}

/// The ground between a street and any stream it runs beside, worn by the same feet, so that
/// path, bank and water run into each other.
fn banks(land: &Land, path: &Path) -> Vec<(usize, Plot)> {
    const BESIDE_M: f64 = 24.0;
    const WATER_M: f64 = 2.5; // left to the stream's own margin and its reeds
    let stretch = |j: usize| {
        let (a, b) = (path.points[j - 1], path.points[j]);
        let m = a.lerp(b, 0.5);
        let c = land.channel(m, 0.0)?;
        let depth = c.edge(m) - WATER_M;
        let along = (b - a).normalize_or_zero();
        if path.over[j] || depth < 3.0 || c.edge(m) > BESIDE_M || along.dot(c.dir).abs() < 0.75 {
            return None;
        }
        let to_water = -c.side(m);
        let across = DVec2::new(-along.y, along.x);
        let (along, across) = if across.dot(to_water) > 0.0 { (along, across) } else { (-along, -across) };
        let half = [(a.distance(b) * 0.5 + 3.0) as f32, (depth * 0.5) as f32];
        let pos = m + across * depth * 0.5;
        Some((j, Plot { pos, yaw: angle(along) as f32, half, kind: PlotKind::Bank, span: Span::from(0.0), amount: 1.0, look: 0, sides: Vec::new() }))
    };
    (1..path.points.len()).filter_map(stretch).collect()
}

/// Paves the riverside streets and the bank down to the water, in the middle of a town, with a
/// low stone edge. It spreads out from the bridge as the town grows.
fn promenades(land: &Land, streets: &[Path], bridges: &[Bridge], seed: u32) -> Vec<Pieces> {
    const EDGE_M: f64 = 4.5; // of the paving, from the channel's
    let s = HOUSE_SCALE;
    let reach = 75.0 * s;
    let mut all = Vec::new();
    for (k, path) in streets.iter().enumerate() {
        let Way::Bank(hw) = path.way else { continue };
        let mut out = Pieces::default();
        for (j, w) in path.points.windows(2).enumerate() {
            let m = w[0].lerp(w[1], 0.5);
            let d = m.distance(path.points[0]);
            let Some(c) = land.channel(m, hw.max(MIN_STREAM_HALF_M)).filter(|_| d < reach) else { continue };
            let n = c.side(m);
            let depth = c.edge(m) - STREET_HALF_M - EDGE_M;
            let on_bridge = bridges.iter().any(|b| b.a.lerp(b.b, 0.5).distance(c.p) < 6.0 * s);
            let edge = c.p + n * (c.hw + EDGE_M);
            // It leaves off where a side stream comes in, or a bend is too sharp for it.
            let along = angle(w[1] - w[0]);
            let long = w[0].distance(w[1]);
            let wall = Rect { c: edge, yaw: along, half: DVec2::new(long * 0.5 + 0.9, 0.55) };
            let clear = land
                .streams
                .iter()
                .all(|o| wall.distance(o.p) > o.hw + 1.0 && o.edge(m) > BANK_M);
            if path.over[j + 1] || depth < 1.0 || on_bridge || !clear {
                continue;
            }
            let yaw = along as f32;
            let span = Span::from((0.5 + 0.35 * d / reach) as f32);
            // Street and bank are one surface.
            let half = depth * 0.5 + STREET_HALF_M;
            out.plots.push(Plot {
                pos: c.p + n * (c.hw + EDGE_M + half),
                yaw,
                half: [(long * 0.5 + 3.5) as f32, (half + 0.6) as f32],
                kind: PlotKind::Paved,
                span,
                amount: 1.0,
                look: 0,
                sides: Vec::new(),
            });
            out.houses.push(House {
                kind: Kind::Quay,
                pos: edge,
                yaw,
                length: (long + 1.8) as f32,
                width: 1.1,
                wall_m: 1.2,
                wall: Wall::Stone,
                seed: seed ^ (k as u32 * 64 + j as u32),
                span,
                ..PLAIN
            });
        }
        all.push(out);
    }
    all
}

/// The nearest point of a street that a field is reached from without wading: the street, and
/// the point of it.
fn way_in(land: &Land, field: &Rect, streets: &[Path]) -> Option<(usize, usize)> {
    let points = streets.iter().enumerate().flat_map(|(k, s)| s.points.iter().enumerate().map(move |(j, p)| (k, j, *p)));
    let mut by: Vec<_> = points.map(|(k, j, p)| (field.distance(p), k, j, p)).filter(|p| p.0 < 160.0).collect();
    by.sort_by(|a, b| a.0.total_cmp(&b.0));
    let dry = |p: DVec2| {
        let n = (p.distance(field.c) / 5.0).ceil();
        (0..=n as u32).all(|i| land.walkable(p.lerp(field.c, f64::from(i) / n)))
    };
    by.into_iter().take(12).find(|(_, _, _, p)| dry(*p)).map(|(_, k, j, _)| (k, j))
}

/// The longest way to a field from a street (m).
const TRACK_M: f64 = 330.0;

/// The way from a street to the edge of a field.
struct Track {
    /// The street, and the point of it.
    leaves: (usize, usize),
    /// From there on, only where it bends.
    points: Vec<DVec2>,
}

/// The way to each field from the streets, whose points are `from`, if there is one that is not too
/// long: over dry ground, round the house plots, and sooner along the edge of a farm than through it.
fn tracks(land: &Land, from: &[(usize, usize, DVec2)], streams: &[(DVec2, f64)], homes: &[Rect], fields: &[Parcel], most_m: f64) -> Vec<Option<Track>> {
    use std::cmp::Reverse;
    use std::collections::{BinaryHeap, HashMap, HashSet};
    type Cell = (i32, i32);
    const CELL: f64 = 4.0;
    /// How much further a step in the midst of a farm counts for.
    const THROUGH: f64 = 4.0;
    /// How much of a farm is its edge (m), and the room a track has beside house plots.
    const EDGE_M: f64 = 7.0;
    const CLEAR_M: f64 = 2.6;
    let Some(origin) = from.first().map(|f| f.2) else { return Vec::new() };
    let cell = |p: DVec2| ((p - origin) / CELL).round().as_ivec2().into();
    let middle = |c: Cell| origin + DVec2::new(f64::from(c.0), f64::from(c.1)) * CELL;
    let mut wet: HashSet<Cell> = HashSet::new();
    for (p, hw) in streams {
        let n = ((hw + 3.0) / CELL).ceil() as i32;
        let (x, y) = cell(*p);
        let round = (-n..=n).flat_map(|i| (-n..=n).map(move |j| (x + i, y + j)));
        wet.extend(round.filter(|c| middle(*c).distance(*p) < hw + 3.0));
    }
    // How far inside a field a place is.
    let depth = |f: &Parcel, p: DVec2| {
        let (a, d) = (unit(f.rect.yaw), p - f.rect.c);
        f.inside(DVec2::new(d.dot(a), d.dot(a.perp())))
    };
    // What a metre there counts for, if one can go there.
    let cost = |c: Cell| {
        let p = middle(c);
        let open = !wet.contains(&c) && land.walkable(p) && land.gradient(p).length() < 0.32 && homes.iter().all(|h| h.distance(p) > CLEAR_M);
        open.then(|| if fields.iter().any(|f| f.rect.distance(p) == 0.0 && depth(f, p) > EDGE_M) { THROUGH } else { 1.0 })
    };
    let mut costs: HashMap<Cell, Option<f64>> = HashMap::new();
    // How far it is to a cell, and the one before it.
    let mut best: HashMap<Cell, (f64, Cell)> = HashMap::new();
    let mut starts: HashMap<Cell, usize> = HashMap::new();
    let mut open = BinaryHeap::new();
    for (k, (_, j, p)) in from.iter().enumerate() {
        let c = cell(*p);
        if *j > 0 && !starts.contains_key(&c) {
            starts.insert(c, k);
            best.insert(c, (0.0, c));
            open.push((Reverse(0u64), c));
        }
    }
    while let Some((Reverse(d), c)) = open.pop() {
        let far = best[&c].0;
        if d > (far * 1e3) as u64 {
            continue;
        }
        for (x, y) in [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, 1), (-1, -1), (1, -1)] {
            let to = (c.0 + x, c.1 + y);
            let Some(each) = *costs.entry(to).or_insert_with(|| cost(to)) else { continue };
            let far = far + each * CELL * f64::from(x * x + y * y).sqrt();
            if far < most_m && best.get(&to).is_none_or(|b| far < b.0) {
                best.insert(to, (far, c));
                open.push((Reverse((far * 1e3) as u64), to));
            }
        }
    }
    let track = |f: &Parcel| {
        // The nearest place just inside it.
        let reach = (f.rect.half.length() / CELL).ceil() as i32;
        let (x, y) = cell(f.rect.c);
        let round = (-reach..=reach).flat_map(|i| (-reach..=reach).map(move |j| (x + i, y + j)));
        let edge = round.filter_map(|c| Some((c, best.get(&c)?.0))).filter(|(c, _)| (0.5..EDGE_M).contains(&depth(f, middle(*c))));
        let (gate, _) = edge.min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))?;
        let mut cells = vec![gate];
        while let Some((_, before)) = best.get(&cells[cells.len() - 1]).filter(|b| b.1 != cells[cells.len() - 1]) {
            cells.push(*before);
        }
        cells.reverse();
        let (street, at, start) = from[starts[&cells[0]]];
        // As straight as it can be without going where it would not.
        let easy = |a: usize, b: usize| {
            let (p, q) = (middle(cells[a]), middle(cells[b]));
            let n = (p.distance(q) / 2.0).ceil();
            let each = |k: u32| costs.get(&cell(p.lerp(q, f64::from(k) / n))).copied().flatten();
            let most = (a + 1..=b).filter_map(|k| costs[&cells[k]]).fold(1.0, f64::max);
            (1..=n as u32).all(|k| each(k).is_some_and(|c| c <= most))
        };
        let mut points = vec![start];
        let mut now = 0;
        while now + 1 < cells.len() {
            now = (now + 1..cells.len()).rev().find(|k| easy(now, *k)).unwrap_or(now + 1);
            points.push(middle(cells[now]));
        }
        Some(Track { leaves: (street, at), points })
    };
    fields.iter().map(track).collect()
}

/// How well each way of working it suits the ground at `c`, whose slope is `tan`: corn on the
/// level, vines on warm slopes, hay by the water, gardens and fruit by the houses. Every village
/// has its own leaning, so one is known for its orchards and the next for its lavender.
fn suits(land: &Land, c: DVec2, tan: f64, from_hearth: f64, seed: u32) -> [f64; 10] {
    let warm = land.cell(c).map_or(10.0, |i| f64::from(land.world.terrain.temperature_c[i]));
    let wet = land.channel(c, 0.0).is_some_and(|w| w.edge(c) < 110.0);
    let near = (1.0 - from_hearth / (260.0 * HOUSE_SCALE)).clamp(0.0, 1.0);
    let level = (1.0 - tan / 0.2).clamp(0.1, 1.0);
    let ok = |yes: bool| f64::from(u8::from(yes));
    let mut w = [
        2.4 * level,
        1.8 * level,
        1.6 * level,
        0.6 + 1.6 * ok(wet),
        0.7 + 1.0 * near,
        ok(warm > 7.0) * (0.5 + 9.0 * tan),
        0.8 + 5.0 * tan,
        0.3 + 1.6 * near,
        0.7 * level,
        ok(warm > 5.0) * 0.7,
    ];
    for (k, w) in w.iter_mut().enumerate() {
        *w *= 0.35 + 1.9 * hash01(seed, k as u32, 63).powi(2);
    }
    w
}

/// The part of a shape on the near side of a line `d` from `c` along `n`.
fn clip(shape: &[DVec2], c: DVec2, n: DVec2, d: f64) -> Vec<DVec2> {
    let over = |p: DVec2| (p - c).dot(n) - d;
    let mut out = Vec::with_capacity(shape.len() + 1);
    for (k, &a) in shape.iter().enumerate() {
        let b = shape[(k + 1) % shape.len()];
        let (oa, ob) = (over(a), over(b));
        if oa <= 0.0 {
            out.push(a);
        }
        if (oa < 0.0 && ob > 0.0) || (oa > 0.0 && ob < 0.0) {
            out.push(a.lerp(b, oa / (oa - ob)));
        }
    }
    out
}

/// Farms take up the open land round the plots between them. Each has the ground nearer to it
/// than to any other, cut back from streets, plots, water and steep places, so neighbours meet
/// along one boundary and the farmland is as irregular as what it lies among. Rows run along
/// the contour; the nearest farms come first.
fn fields(
    parcels: &mut Vec<Parcel>,
    land: &Land,
    hearth: DVec2,
    street_points: &[DVec2],
    first_cluster: u32,
    seed: u32,
) {
    const MOST: usize = 30;
    /// The furthest a farm reaches from its middle (m).
    const REACH: f64 = 105.0;
    /// Room for the boundary to stray in (`farm_warp`).
    const STRAY: f64 = 8.0;
    const MOST_SIDES: usize = 15;
    /// How far it reaches in under house plots, from behind and from beside: enough that the
    /// straight sides leave nothing over behind a row of plots that are not in line.
    const UNDER: DVec2 = DVec2::new(10.0, 22.0);
    let s = HOUSE_SCALE;

    // What farms keep off, and how far.
    let mut taken_up: Vec<(DVec2, f64)> = Vec::new();
    for w in street_points.windows(2) {
        let n = if w[0].distance(w[1]) < 40.0 { (w[0].distance(w[1]) / 6.0).ceil().max(1.0) } else { 1.0 };
        taken_up.extend((0..n as u32).map(|k| (w[0].lerp(w[1], f64::from(k) / n), 5.0 + STRAY)));
    }
    taken_up.extend(street_points.last().map(|p| (*p, 5.0 + STRAY)));
    let plots: Vec<Rect> = parcels.iter().flat_map(|p| std::iter::once(p.rect).chain(p.hall)).collect();
    // Those with hedges, which farms run right up to.
    let hedged: Vec<Rect> = parcels
        .iter()
        .flat_map(|p| (p.state.purpose == Purpose::Residential).then_some(p.rect).into_iter().chain(p.hall))
        .collect();
    for r in &plots {
        let (c, out) = if hedged.iter().any(|h| h.c == r.c) {
            let (x, y) = (r.half.x - UNDER.x.min(r.half.x * 0.6), r.half.y - UNDER.y.min(r.half.y * 1.2));
            ([r.at(-x, -r.half.y), r.at(x, -r.half.y), r.at(x, y), r.at(-x, y)], 0.5)
        } else {
            (r.corners(), 2.0 + STRAY)
        };
        for k in 0..4 {
            let n = (c[k].distance(c[(k + 1) % 4]) / 6.0).ceil();
            taken_up.extend((0..n as u32).map(|j| (c[k].lerp(c[(k + 1) % 4], f64::from(j) / n), out)));
        }
    }
    taken_up.extend(land.streams.iter().map(|c| (c.p, c.hw + BANK_M + STRAY * 0.5)));
    let tillable = |p: DVec2| land.stands(p, BUILD_M) && land.gradient(p).length() < 0.32;

    // Middles, spread outwards from the green in sunflower order, near enough to each other that
    // their land meets.
    let mut middles: Vec<DVec2> = Vec::new();
    for i in 0..900u32 {
        if middles.len() >= MOST {
            break;
        }
        let d = (30.0 + 9.0 * f64::from(i).sqrt()) * s;
        let c = hearth + unit(f64::from(i) * 2.399_963 + f64::from(seed % 628) * 0.01) * d;
        let apart = 84.0 + 52.0 * hash01(seed, i, 60);
        if middles.iter().all(|m| m.distance(c) > apart)
            && plots.iter().all(|r| r.distance(c) > 24.0)
            && taken_up.iter().all(|(p, room)| p.distance(c) > room + 14.0)
            && tillable(c)
        {
            middles.push(c);
        }
    }

    let mut n = 0;
    let mut had = [0u32; 10];
    let mut made: Vec<(DVec2, usize)> = Vec::new(); // the middles that became farms
    for (i, &c) in middles.iter().enumerate() {
        let i = i as u32;
        let r = |k: u32| hash01(seed ^ i.wrapping_mul(0x9E37_79B1), k, 64);
        let turned = r(0) * 6.3;
        let mut shape: Vec<DVec2> = (0..7)
            .map(|k| c + unit(turned + f64::from(k) * std::f64::consts::TAU / 7.0) * REACH * (0.8 + 0.2 * r(k + 1)))
            .collect();
        for o in middles.iter().filter(|o| **o != c && o.distance(c) < 2.0 * REACH) {
            let to = *o - c;
            shape = clip(&shape, c, to.normalize(), to.length() * 0.5);
        }
        // Cut back from the nearest thing in the way, then the next that still is.
        let mut off: Vec<(DVec2, f64)> =
            taken_up.iter().filter(|(p, room)| p.distance(c) < REACH + room).copied().collect();
        let steps = -9..=9;
        let grid = steps.clone().flat_map(|x| steps.clone().map(move |y| c + DVec2::new(f64::from(x), f64::from(y)) * 12.0));
        off.extend(grid.filter(|p| p.distance(c) < REACH + STRAY && !tillable(*p)).map(|p| (p, STRAY)));
        off.sort_by(|a, b| (a.0.distance(c) - a.1).total_cmp(&(b.0.distance(c) - b.1)));
        for (p, room) in off {
            let inward = |q: DVec2| (0..shape.len()).all(|k| {
                let (a, b) = (shape[k], shape[(k + 1) % shape.len()]);
                let (n, d) = side(a - c, b - c);
                (q - c).dot(n) - d < room * 0.7
            });
            if shape.len() >= 3 && inward(p) {
                shape = clip(&shape, c, (p - c).normalize(), (p.distance(c) - room).max(1.0));
            }
        }
        // Corners that all but coincide are one.
        shape.dedup_by(|a, b| a.distance(*b) < 1.5);
        if shape.len() < 3 || shape.len() > MOST_SIDES {
            continue;
        }
        let origin = c;
        let (mut area, mut mid) = (0.0, DVec2::ZERO);
        for (k, a) in shape.iter().enumerate() {
            let (a, b) = (*a - origin, shape[(k + 1) % shape.len()] - origin);
            area += a.perp_dot(b) * 0.5;
            mid += (a + b) * a.perp_dot(b) / 6.0;
        }
        if area < 2_200.0 {
            continue;
        }
        let c = origin + mid / area;
        let narrow = (0..shape.len()).map(|k| side(shape[k] - c, shape[(k + 1) % shape.len()] - c).1).fold(f64::MAX, f64::min);
        let against: Vec<Rect> =
            hedged.iter().filter(|r| r.distance(c) < REACH * 1.5).copied().collect();
        if narrow < 15.0 || against.iter().any(|r| r.holds(c, 16.0)) {
            continue;
        }

        // The more of one kind there are, the less another is wanted; and nobody keeps a kitchen
        // garden the size of a cornfield.
        let g = land.gradient(c);
        let mut w = suits(land, c, g.length(), c.distance(hearth), seed);
        w.iter_mut().zip(had).for_each(|(w, had)| *w /= f64::from(1 + had));
        w[Farm::Garden as usize] *= (1.6 - area / 6_000.0).clamp(0.05, 1.6);
        w[Farm::Grain as usize] *= (area / 7_000.0).min(1.6);
        w[Farm::Closes as usize] *= (area / 7_000.0).min(1.6);
        let mut at = r(20) * w.iter().sum::<f64>();
        let kind = w.iter().position(|w| {
            at -= w;
            at < 0.0
        });
        let kind = kind.unwrap_or(0);

        // Nearly flat land has no contour to follow: there rows run along the longest side.
        let long = (0..shape.len()).map(|k| shape[(k + 1) % shape.len()] - shape[k]).max_by(|a, b| a.length().total_cmp(&b.length()));
        let contour = angle(DVec2::new(-g.y, g.x));
        let yaw = if g.length() > 0.05 { contour } else { angle(long.unwrap_or(DVec2::X)) };
        let along = unit(yaw);
        let own: Vec<DVec2> = shape.iter().map(|p| *p - c).map(|p| DVec2::new(p.dot(along), p.dot(along.perp()))).collect();
        let half = own.iter().fold(DVec2::ZERO, |h, p| h.max(p.abs()));

        had[kind] += 1;
        // By itself a village works the nearest first.
        let taken = 0.03 + 0.029 * n as f32;
        let ps = seed ^ (i + 1).wrapping_mul(0x27D4_EB2F);
        let mut p = Parcel::new(Rect { c, yaw, half }, Purpose::Farmland, taken, first_cluster + n, ps);
        p.farm = Farm::ALL[kind];
        // Whoever came first set the hedge two share, or left only a balk. Beasts and gardens are
        // fenced all round, but no boundary is put up twice.
        p.land = (0..own.len())
            .map(|k| {
                let m = shape[k].lerp(shape[(k + 1) % shape.len()], 0.5);
                let mut shared = made.iter().filter(|(o, _)| (o.distance(m) - origin.distance(m)).abs() < 1.0).peekable();
                let ours = if p.farm.is_fenced() {
                    !shared.any(|(_, at)| parcels[*at].puts_up(m))
                } else {
                    shared.peek().is_none() && hash01(ps, k as u32, 65) < 0.72
                };
                (own[k], ours)
            })
            .collect();
        made.push((origin, parcels.len()));
        // The gate is where one can get to it.
        let sides = p.sides();
        let ends = |k: usize| shape[k].lerp(shape[(k + 1) % shape.len()], 0.5);
        let shut = |k: usize| against.iter().any(|r| r.holds(ends(k), 6.0));
        let gate = (0..sides.len()).min_by(|a, b| shut(*a).cmp(&shut(*b)).then(sides[*a].1.total_cmp(&sides[*b].1)));
        p.land.rotate_left(gate.unwrap_or(0));
        p.against = against;
        parcels.push(p);
        n += 1;
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Planned and checked once; every test gets its own copy.
    pub fn sample() -> Settlement {
        static PLANNED: std::sync::OnceLock<Settlement> = std::sync::OnceLock::new();
        PLANNED.get_or_init(planned).clone()
    }

    fn planned() -> Settlement {
        let w = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default())
            .unwrap();
        let s = &w.manifest.starts[0];
        let scale = super::super::ScaleConfig::default();
        let rivers = super::super::extract_river_network(&w, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        // Drawn to water, whatever this start's own pull is: the most to get wrong.
        let (x, y) = (s.x as i64, s.y as i64);
        let snapped = super::super::hearth_site(&w, &scale, &rivers, x, y, 1.0, 0.0, |_, _| true);
        let hearth = DVec2::new(snapped.x, snapped.z);
        let a = layout(&w, scale.cell_m, &rivers, hearth, 7);
        assert_eq!(a, layout(&w, scale.cell_m, &rivers, hearth, 7), "same seed, same plan");
        assert!(!a.crossings.is_empty(), "it stands at a crossing");
        let wet: Vec<Channel> = channel_points(&rivers).collect();
        let built = a.parcels.iter().map(|p| &p.pieces).chain(&a.promenades);
        for h in built.flat_map(|p| &p.houses) {
            let r = Rect {
                c: h.pos,
                yaw: f64::from(h.yaw),
                half: DVec2::new(f64::from(h.length), f64::from(h.width)) * 0.5,
            };
            assert!(wet.iter().all(|c| r.distance(c.p) > c.hw), "{:?} in a stream", h.kind);
        }
        a
    }

    /// The settlements of a world, as the viewer lays them out.
    pub fn towns_of(w: &World, scale: &super::super::ScaleConfig, rivers: &[RiverSegment]) -> Vec<Settlement> {
        let sites = w.manifest.starts.iter().enumerate().map(|(k, s)| {
            let p = super::super::snap_dry_hearth_site(w, scale, rivers, s.x as i64, s.y as i64);
            layout(w, scale.cell_m, rivers, DVec2::new(p.x, p.z), k as u32)
        });
        sites.collect()
    }

    #[test]
    fn parcels_do_not_overlap_and_growth_only_adds() {
        let mut a = sample();
        let rects: Vec<Rect> = a.parcels[..=a.rows].iter().flat_map(|p| std::iter::once(p.rect).chain(p.hall)).collect();
        assert!(a.rows >= 12, "only {} plots", a.rows);
        for (i, r) in rects.iter().enumerate() {
            assert!(!rects[i + 1..].iter().any(|o| o.overlaps(r, 2.1)), "parcels overlap");
        }
        // Farms keep to their own land, however it is shaped.
        let farms: Vec<&Parcel> = a.parcels.iter().filter(|p| !p.land.is_empty()).collect();
        assert!(farms.len() >= 8, "only {} farms", farms.len());
        for (i, f) in farms.iter().enumerate() {
            for (x, y) in (0..=20).flat_map(|x| (0..=20).map(move |y| (x, y))) {
                let q = DVec2::new(f64::from(x) / 10.0 - 1.0, f64::from(y) / 10.0 - 1.0) * f.rect.half;
                if f.inside(q) > 0.5 {
                    let p = f.rect.at(q.x, q.y);
                    assert!(farms[i + 1..].iter().all(|o| o.distance(p) > 0.0), "farms overlap");
                }
            }
        }
        // They end at the hedges of house plots, with nothing over between, and build on none.
        let homes: Vec<Rect> = a.parcels[..=a.rows].iter().filter(|p| p.state.purpose == Purpose::Residential).map(|p| p.rect).collect();
        for h in farms.iter().flat_map(|f| &f.pieces.houses) {
            assert!(!homes.iter().any(|r| r.holds(h.pos, 0.0)), "{:?} of a farm on a plot", h.kind);
        }
        let on_farm = |p: DVec2| {
            farms.iter().any(|f| {
                let (d, along) = (p - f.rect.c, unit(f.rect.yaw));
                f.inside(f.bent(DVec2::new(d.dot(along), d.dot(along.perp())))) > 0.0
            })
        };
        let (mut met, mut near) = (0, 0);
        for (r, x) in homes.iter().flat_map(|r| (-4..=4).map(move |x| (r, f64::from(x) / 5.0 * r.half.x))) {
            let behind = |m: f64| {
                let q = r.croft(DVec2::new(x, r.half.y + m));
                r.at(q.x, q.y)
            };
            if on_farm(behind(16.0)) && !homes.iter().any(|o| o.holds(behind(8.0), 0.0)) {
                near += 1;
                met += u32::from(on_farm(behind(1.5)));
            }
        }
        println!("{met} of {near} places behind houses meet the farm there");
        assert!(near > 20 && met * 10 >= near * 9, "{met} of {near}");
        let of = |p: Purpose| a.parcels.iter().filter(|q| q.state.purpose == p).count();
        assert_eq!((of(Purpose::Square), of(Purpose::Market)), (1, 1));
        assert!(of(Purpose::Farmland) > 0);
        // Homes only ever increase: a rebuilt house takes over the moment the old one goes.
        let counts: Vec<usize> = (0..=50)
            .map(|k| {
                a.grow(k as f32 / 50.0);
                a.settle();
                a.houses().filter(|h| h.door && h.chimney).count()
            })
            .collect();
        assert!(counts.windows(2).all(|w| w[0] <= w[1]), "{counts:?}");
        assert!(counts[50] > counts[10]);
    }

    /// For the game a village starts bare, and any plot can take any of its buildings.
    #[test]
    fn the_game_builds_on_a_bare_village() {
        let mut a = sample();
        let sites = a.clear_for_game();
        assert_eq!(sites.len(), a.parcels.len() - 1, "all but the green");
        assert_eq!(a.landmark_tree, None);
        assert!(sites.iter().filter(|s| s.is_field()).count() >= 8);
        assert!(a.houses().all(|h| matches!(h.kind, Kind::Well | Kind::Bridge | Kind::Quay | Kind::Stall)));
        let stalls: Vec<House> = a.houses().filter(|h| h.kind == Kind::Stall).collect();
        assert!(stalls.len() >= 3, "{} stalls in the middle", stalls.len());
        for h in &stalls {
            assert!(h.is_up());
            assert!(a.streets.iter().flat_map(|s| &s.points).all(|p| p.distance(h.pos) > 6.0), "a stall in the way");
            assert!(a.parcels[1..].iter().all(|p| p.distance(h.pos) > 3.0), "a stall on a plot");
        }
        for s in &sites {
            assert!(s.outline.len() >= 3);
            assert!(a.parcels[s.parcel].distance(s.middle) == 0.0);
        }
        for s in sites.iter().filter(|s| !s.is_field()) {
            for purpose in [Purpose::Church, Purpose::Woodcutter, Purpose::Huntsman] {
                a.set_parcel(s.parcel, ParcelState::sound(purpose, 100));
                a.settle();
                let p = &a.parcels[s.parcel];
                for h in p.pieces.houses.iter().filter(|h| h.kind != Kind::Hedge) {
                    assert!(p.rect.distance(h.pos) == 0.0, "{purpose:?}: {:?} off its plot", h.kind);
                }
                let up = |h: &&House| h.kind == Kind::Building && h.at(&Standing { pieces: &p.pieces, level: 1.0, condition: 1.0, built: 1.0, under: None }).is_up();
                assert!(p.pieces.houses.iter().filter(up).count() >= 2, "{purpose:?} is finished");
            }
        }
    }

    /// What a parcel has on it at a level and condition, but for hedges and fences.
    fn stands(a: &mut Settlement, parcel: usize, state: ParcelState) -> Vec<House> {
        a.set_parcel(parcel, state);
        a.settle();
        let p = &a.parcels[parcel];
        let on = Standing { pieces: &p.pieces, level: p.shown.level, condition: p.shown.condition, built: 1.0, under: None };
        let there = p.pieces.houses.iter().filter(|h| p.shown.level > 0.0 && h.span.holds(on.level)).map(|h| h.at(&on));
        there.filter(|h| h.kind != Kind::Hedge && !(h.kind == Kind::Grown && h.grown == Grown::Fence)).collect()
    }

    /// The townsfolk's buildings, wherever the game may put them: each keeps to its parcel, is built
    /// up piece by piece, and falls to ruin.
    #[test]
    fn townsfolk_buildings_stand_on_their_parcels_and_fall_to_ruin() {
        let mut a = sample();
        let sites = a.clear_for_game();
        let on_plots = [Purpose::Townhouse, Purpose::Brewery, Purpose::Alehouse, Purpose::Workshop, Purpose::Blacksmith, Purpose::Schoolhouse, Purpose::CiderPress, Purpose::Bakery, Purpose::Hall, Purpose::Quarry, Purpose::Mine];
        let ground = |h: &House| Rect { c: h.pos, yaw: f64::from(h.yaw), half: DVec2::new(f64::from(h.length), f64::from(h.width)) * 0.5 };
        let mut wrong = Vec::new();
        for s in &sites {
            let all = if s.is_field() { &on_plots[9..] } else { &on_plots[..] };
            for &purpose in all {
                let mut check = |ok: bool, what: &str| {
                    if !ok {
                        wrong.push(format!("{purpose:?} on {} (field {}): {what}", s.parcel, s.is_field()));
                    }
                };
                let grown = [0, 1, 30, 60, 100].map(|l| stands(&mut a, s.parcel, ParcelState::sound(purpose, l)).len());
                check(grown[0] == 0 && grown[1] > 0, "not pegged out");
                // (A townhouse takes the place of a cottage.)
                let adds = grown.windows(2).all(|w| w[0] <= w[1]) && grown[4] >= 3;
                check(purpose == Purpose::Townhouse || adds, &format!("grows {grown:?}"));
                if purpose == Purpose::Hall {
                    let more = [GOVERNORS_LEVEL, ROYAL_LEVEL, PALACE_LEVEL].map(|l| stands(&mut a, s.parcel, ParcelState::sound(purpose, l)));
                    check(more.each_ref().map(Vec::len) == [1, 3, 5].map(|n| grown[4] + n), "a hall that lacks a range or turrets");
                    check(more.iter().flatten().all(House::is_up), "a hall not finished");
                }
                let most = if purpose == Purpose::Hall { PALACE_LEVEL } else { 100 };
                let done = stands(&mut a, s.parcel, ParcelState::sound(purpose, most));
                check(done.iter().all(House::is_up), "not finished");
                let p = &a.parcels[s.parcel];
                for (k, h) in done.iter().enumerate() {
                    let off = ground(h).corners().into_iter().map(|c| p.distance(c)).fold(0.0, f64::max);
                    // (Homes stand a little askew, some over their hedge, and their barns more so.)
                    let barn = purpose == Purpose::Townhouse && h.door && !h.chimney;
                    check(barn || off < if purpose == Purpose::Townhouse { 4.0 } else { 1.0 }, &format!("{:?} is {off:.1} m off it", h.kind));
                    // The rock of a quarry is all of a piece, and a house has its wings.
                    let hit = done[k + 1..].iter().find(|o| (h.kind != Kind::Quay || o.kind != Kind::Quay) && (h.ruin == 0.0 || o.ruin == 0.0) && ground(h).overlaps(&ground(o), 1.0));
                    if let Some(o) = hit.filter(|_| purpose != Purpose::Townhouse) {
                        check(false, &format!("{:?} {:.0}x{:.0} runs into {:?} {:.0}x{:.0}", h.kind, h.length, h.width, o.kind, o.length, o.width));
                    }
                }
                let ruin = stands(&mut a, s.parcel, ParcelState { condition: 25, ..ParcelState::sound(purpose, most) });
                check(ruin.len() == done.len(), "a ruin is all still there");
                check(ruin.iter().all(|h| h.ruin > 0.45 && !h.is_sound()), "sound as a ruin");
                stands(&mut a, s.parcel, ParcelState::sound(purpose, 0));
            }
        }
        assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
    }

    #[test]
    fn a_church_becomes_a_cathedral_on_its_own_plot() {
        let mut a = sample();
        let sites = a.clear_for_game();
        let ground = |h: &House| Rect { c: h.pos, yaw: f64::from(h.yaw), half: DVec2::new(f64::from(h.length), f64::from(h.width)) * 0.5 };
        for s in sites.iter().filter(|s| !s.is_field()) {
            let church = stands(&mut a, s.parcel, ParcelState::sound(Purpose::Church, 100));
            assert_eq!(church.len(), 2);
            assert!(church.iter().all(House::is_up));
            let under_way = stands(&mut a, s.parcel, ParcelState::sound(Purpose::Church, 125));
            assert!(under_way.len() > 2 && church.iter().all(|h| under_way.contains(h)), "it is used while it is built on to");
            let done = stands(&mut a, s.parcel, ParcelState::sound(Purpose::Church, CATHEDRAL_LEVEL));
            assert_eq!(done.len(), 7);
            assert!(done.iter().all(House::is_up) && !church.iter().any(|h| done.contains(h)));
            let p = &a.parcels[s.parcel];
            for h in &done {
                assert!(h.length > 1.0 && h.width > 1.0, "{} by {}", h.length, h.width);
                let off = ground(h).corners().into_iter().map(|c| p.distance(c)).fold(0.0, f64::max);
                assert!(off < 1.0, "{off:.1} m off plot {}", s.parcel);
            }
        }
    }

    #[test]
    fn a_royal_granary_has_room_on_every_green() {
        let w = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let scale = super::super::ScaleConfig::default();
        let rivers = super::super::extract_river_network(&w, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        let mut seen = 0;
        for mut a in towns_of(&w, &scale, &rivers).into_iter().filter(|t| t.parcels[0].rect.half == SQUARE_HALF_M) {
            a.clear_for_game();
            let before = stands(&mut a, 0, ParcelState::sound(Purpose::Square, GREEN_LEVEL));
            let done = stands(&mut a, 0, ParcelState::sound(Purpose::Square, GRANARY_LEVEL));
            let new: Vec<&House> = done.iter().filter(|h| h.kind == Kind::Building).collect();
            assert!(new.len() == 4 && done.iter().all(House::is_up), "{} of it", new.len());
            let stalls = |all: &[House]| all.iter().filter(|h| h.kind == Kind::Stall).count();
            assert!(stalls(&done) >= 3 && stalls(&done) <= stalls(&before), "{} of {} stalls", stalls(&done), stalls(&before));
            for h in new {
                let r = Rect { c: h.pos, yaw: f64::from(h.yaw), half: DVec2::new(f64::from(h.length), f64::from(h.width)) * 0.5 };
                assert!(r.distance(a.hearth) > 7.0, "on the fire");
                assert!(a.streets.iter().flat_map(|t| &t.points).all(|p| r.distance(*p) > STREET_HALF_M), "in a street");
            }
            assert_eq!(stands(&mut a, 0, ParcelState::sound(Purpose::Square, GREEN_LEVEL)), before);
            seen += 1;
        }
        assert!(seen >= 4, "only {seen} greens");
    }

    /// The seeds that light a hearth or leave out windows go by the shader's own numbers.
    #[test]
    fn chosen_seeds_match_the_shader() {
        for seed in (0..2000u32).map(|k| k.wrapping_mul(0x9E37_79B9)) {
            assert!(hash01(lit(seed) & 0xffff, 8, 201) >= 0.4);
            assert_eq!(blind(seed) >> 16, seed >> 16);
        }
        let houses = include_str!("../../art/houses.wgsl");
        assert!(houses.contains("return hash2(vec2<i32>(i32(h.seed.x & 0xffffu), i32(k)), 201u);"));
        assert!(houses.contains("let salt = 230u + (h.seed.x & 0xffffu);\n    let long_wall"));
        assert!(houses.contains("vec2<i32>(i32(bay + level * 16.0), i32(face)), salt + 9u) < select(0.35, 0.62, long_wall)"));
        assert!(include_str!("prop_fields.wgsl").contains("house_rnd(h, 8u) < 0.4"));
    }

    /// A cottage stays until the townhouse is begun, and then makes way for two storeys.
    /// Behind homes, wherever there is the room: clear of all a home has there, now or later, inside
    /// its hedges, and gone with the house.
    #[test]
    fn yards_lie_behind_homes_and_go_with_them() {
        let mut a = sample();
        let sites = a.clear_for_game();
        let ground = |h: &House| Rect { c: h.pos, yaw: f64::from(h.yaw), half: DVec2::new(f64::from(h.length), f64::from(h.width)) * 0.5 };
        let mut land: Vec<f64> = sites.iter().filter(|s| !s.is_field()).map(|s| s.spare_m2).collect();
        land.sort_by(f64::total_cmp);
        println!("{:?} m² to spare", land.iter().map(|l| l.round()).collect::<Vec<_>>());
        let least = f64::from(sim::town::yard::LEAST_LAND);
        let large = land.iter().filter(|l| **l >= least).count();
        assert!(large * 4 > land.len() && large < land.len(), "{large} of {} have room", land.len());
        assert!(sites.iter().filter(|s| s.is_field()).all(|s| s.spare_m2 == 0.0));
        for s in sites.iter().filter(|s| s.spare_m2 >= least) {
            for (what, level) in [(Purpose::Residential, 45), (Purpose::Townhouse, 100)] {
                for behind in Behind::ALL {
                    let state = ParcelState { yard: Some((behind, 100)), ..ParcelState::sound(what, level) };
                    a.set_parcel(s.parcel, state);
                    a.settle();
                    let p = &a.parcels[s.parcel];
                    let y = p.yard().expect("a yard");
                    let things: Vec<&House> = y.pieces.houses.iter().filter(|h| h.grown != Grown::Fence).collect();
                    assert!(behind != Behind::FruitTrees || things.len() >= 2, "{} trees on {:.0} m²", things.len(), s.spare_m2);
                    assert_eq!(y.has_flock(), behind == Behind::Pen);
                    let walls = y.pieces.houses.iter().filter(|h| matches!(h.kind, Kind::Building | Kind::Arcade)).count();
                    let least = match behind {
                        Behind::Brewhouse | Behind::Smithy => 3,
                        Behind::CraftShop => 2,
                        _ => 0,
                    };
                    assert!(walls >= least && (least > 0 || walls == 0), "{behind:?} is {walls} buildings on {}", s.parcel);
                    for h in &y.pieces.houses {
                        assert!(p.rect.holds(h.pos, 1.0), "{:?} {:?} off its plot", h.kind, h.grown);
                        assert!(p.pieces.houses.iter().filter(|o| o.kind == Kind::Building).all(|o| !ground(o).overlaps(&ground(h), 0.3)), "{:?} in a house on {}", h.grown, s.parcel);
                    }
                }
            }
            a.set_parcel(s.parcel, ParcelState::sound(Purpose::Church, 100));
            a.settle();
            assert!(a.parcels[s.parcel].yard().is_none());
            assert_eq!(a.parcels[s.parcel].drawn_as(), Purpose::Church);
            a.set_parcel(s.parcel, ParcelState { yard: Some((Behind::Pen, 100)), ..ParcelState::sound(Purpose::Residential, 45) });
            a.settle();
            assert_eq!(a.parcels[s.parcel].drawn_as(), Purpose::Residential);
            a.set_parcel(s.parcel, ParcelState::sound(Purpose::Residential, 0));
            a.settle();
        }
    }

    /// What the renderer draws anew is only what `take_changes` says: nothing else may differ.
    #[test]
    fn all_that_changes_is_told() {
        let mut a = sample();
        let sites = a.clear_for_game();
        a.take_changes();
        let plots: Vec<usize> = sites.iter().filter(|s| !s.is_field()).map(|s| s.parcel).collect();
        let field = sites.iter().find(|s| s.is_field()).unwrap().parcel;
        let home = |level| ParcelState { yard: Some((Behind::Pen, 60)), ..ParcelState::sound(Purpose::Residential, level) };
        let orders = [
            (plots[0], home(45)),
            (plots[1], ParcelState::sound(Purpose::Church, 100)),
            (plots[plots.len() - 1], ParcelState::sound(Purpose::Residential, 45)),
            (field, ParcelState::sound(Purpose::Farmland, 100)),
            (plots[0], ParcelState::sound(Purpose::Townhouse, 100)),
            (plots[1], ParcelState { condition: 20, ..ParcelState::sound(Purpose::Church, 100) }),
            (plots[1], ParcelState::sound(Purpose::Alehouse, 50)),
            (plots[0], ParcelState::sound(Purpose::Residential, 0)),
        ];
        let (mut told, mut quiet) = (0, 0);
        for (parcel, state) in orders {
            a.set_parcel(parcel, state);
            loop {
                let (houses, marks) = (a.houses().collect::<Vec<_>>(), a.plots().flatten().collect::<Vec<_>>());
                let worn: Vec<_> = a.worn().flatten().collect();
                let went_on = a.ease(1.0 / 20.0);
                let changes = a.take_changes();
                let holds = |p: DVec2, marks: bool| {
                    changes.iter().any(|c| p.cmpge(c.lo - 1e-6).all() && p.cmple(c.hi + 1e-6).all() && (c.marks || !marks))
                };
                let now: Vec<House> = a.houses().collect();
                for h in houses.iter().filter(|h| !now.iter().any(|n| n.looks_like(h))).chain(now.iter().filter(|n| !houses.iter().any(|h| n.looks_like(h)))) {
                    assert!(holds(h.pos, false), "{:?} at {}", h.kind, h.pos);
                }
                let now: Vec<Plot> = a.plots().flatten().collect();
                for p in marks.iter().filter(|p| !now.contains(p)).chain(now.iter().filter(|p| !marks.contains(p))) {
                    assert!(holds(p.pos, true), "{:?} at {}", p.kind, p.pos);
                }
                let now: Vec<_> = a.worn().flatten().collect();
                for s in worn.iter().filter(|s| !now.contains(s)).chain(now.iter().filter(|s| !worn.contains(s))) {
                    assert!(holds(s.0, true) && holds(s.1, true), "a street at {}", s.0);
                }
                told += usize::from(!changes.is_empty());
                quiet += usize::from(went_on && changes.is_empty());
                assert!(went_on || changes.is_empty());
                if !went_on {
                    break;
                }
            }
            assert!(a.parcels.iter().all(Parcel::is_at_rest));
        }
        assert!(told > 0 && quiet > 0, "{told} {quiet}");
    }

    #[test]
    fn a_townhouse_takes_the_place_of_a_cottage() {
        let mut a = sample();
        let sites = a.clear_for_game();
        for s in sites.iter().filter(|s| !s.is_field()) {
            let cottage = stands(&mut a, s.parcel, ParcelState::sound(Purpose::Residential, 45));
            a.set_parcel(s.parcel, ParcelState::sound(Purpose::Townhouse, 1));
            for _ in 0..600 {
                a.ease(1.0 / 60.0);
                assert!(a.parcels[s.parcel].shown.level >= 0.44, "the cottage is cleared away");
            }
            let as_it_is = |all: Vec<House>| all.iter().map(|h| (h.pos, h.wall_m, h.length, h.built)).collect::<Vec<_>>();
            assert_eq!(as_it_is(stands(&mut a, s.parcel, ParcelState::sound(Purpose::Townhouse, 1))), as_it_is(cottage));
            let house = stands(&mut a, s.parcel, ParcelState::sound(Purpose::Townhouse, 100));
            let home: Vec<&House> = house.iter().filter(|h| h.door && h.chimney).collect();
            assert_eq!(home.len(), 1);
            // From 7 m art/houses.wgsl gives a wall two rows of windows.
            assert!(home[0].wall_m > 7.0 && home[0].roof == Roof::Tile);
            assert_eq!(home[0].seed, a.parcels[s.parcel].seed, "people find their homes by it");
            stands(&mut a, s.parcel, ParcelState::sound(Purpose::Townhouse, 0));
        }
    }

    /// An animal farm has a barn, a fence, and a flock clear of both once it is finished.
    #[test]
    fn an_animal_farm_gets_its_flock_when_it_is_finished() {
        let mut a = sample();
        let fields: Vec<Site> = a.clear_for_game().into_iter().filter(|s| s.is_field()).collect();
        for s in &fields {
            a.set_parcel(s.parcel, ParcelState::sound(Purpose::Pasture, 90));
            a.settle();
            assert!(!a.parcels[s.parcel].has_flock());
            a.set_parcel(s.parcel, ParcelState::sound(Purpose::Pasture, 100));
            a.settle();
            let p = &a.parcels[s.parcel];
            assert!(p.has_flock());
            let barns: Vec<&House> = p.pieces.houses.iter().filter(|h| h.kind == Kind::Building).collect();
            assert!(!barns.is_empty(), "no barn");
            let g = p.grazing();
            assert!(g.half.min_element() > 8.0, "{:?} to graze", g.half);
            assert!(g.corners().iter().all(|c| p.distance(*c) < 6.0));
            assert!(barns.iter().all(|b| g.distance(b.pos) > 2.0), "sheep in the barn");
        }
        // Ploughed up again it is a field like any other.
        let k = fields[0].parcel;
        a.set_parcel(k, ParcelState::sound(Purpose::Farmland, 100));
        a.settle();
        assert!(a.parcels[k].stock().is_none());
    }

    /// An orchard has its trees whatever was grown on the field before, and none once it is a field.
    #[test]
    fn an_orchard_is_planted_with_fruit_trees() {
        let mut a = sample();
        let fields: Vec<Site> = a.clear_for_game().into_iter().filter(|s| s.is_field()).collect();
        for s in &fields {
            let trees = |a: &Settlement| a.parcels[s.parcel].pieces.houses.iter().filter(|h| h.kind == Kind::Grown && h.grown == Grown::Fruit).count();
            assert_eq!(trees(&a), 0);
            a.set_parcel(s.parcel, ParcelState::sound(Purpose::Orchard, 100));
            a.settle();
            assert!(trees(&a) >= if s.outline.len() > 4 { 20 } else { 3 }, "{} trees", trees(&a));
            assert!(!a.parcels[s.parcel].has_flock());
        }
        a.set_parcel(fields[0].parcel, ParcelState::sound(Purpose::Farmland, 100));
        a.settle();
        assert!(a.parcels[fields[0].parcel].pieces.houses.iter().all(|h| h.kind != Kind::Grown || h.grown != Grown::Fruit));
    }

    /// The ground draws from afar what is traced close to: both must plant alike.
    #[test]
    fn farms_match_the_shader() {
        let look = include_str!("../../art/farms.wgsl");
        for (name, [x, y]) in [("ORCHARD_M", ORCHARD_M), ("VINE_M", VINE_M), ("HOP_M", HOP_M)] {
            let want = format!("const {name}: vec2<f32> = vec2<f32>({x:.1}, {y:.1});");
            assert!(look.contains(&want), "art/farms.wgsl should have `{want}`");
        }
        assert!(look.contains(&format!("const HEADLAND_M: f32 = {HEADLAND_M:.1};")));
        for farm in Farm::ALL {
            let want = format!("const FARM_{}: u32 = {}u;", format!("{farm:?}").to_uppercase(), farm as u32);
            assert!(look.contains(&want), "art/farms.wgsl should have `{want}`");
        }
    }

    #[test]
    fn no_two_houses_need_look_alike() {
        let mut a = sample();
        let mut seen = std::collections::HashSet::new();
        let mut homes = 0;
        for density in [0.5, 1.0] {
            a.grow(density);
            a.settle();
            for h in a.houses().filter(|h| h.door && h.chimney) {
                homes += 1;
                seen.insert((h.roof as u32, h.wall as u32, h.trim.packed()));
            }
        }
        assert!(seen.len() * 3 > homes, "{} looks among {homes} homes", seen.len());
        let look = include_str!("../../art/houses.wgsl");
        for (name, id) in [("FRAME_CLOSE", Frame::Close as u32), ("FRAME_CROSSED", Frame::Crossed as u32), ("FRAME_COB", Frame::Cob as u32)] {
            assert!(look.contains(&format!("const {name}: u32 = {id}u;")), "{name} differs in art/houses.wgsl");
        }
    }

    #[test]
    fn a_village_has_many_kinds_of_farm() {
        let a = sample();
        let kinds: std::collections::HashSet<u32> =
            a.parcels.iter().filter(|p| !p.land.is_empty()).map(|p| p.farm as u32).collect();
        assert!(kinds.len() >= 5, "only {kinds:?}");
    }

    #[test]
    fn a_parcel_changes_alone() {
        let mut a = sample();
        for i in 0..a.parcels.len() {
            let purpose = a.parcels[i].state.purpose;
            a.set_parcel(i, ParcelState::sound(purpose, 0));
        }
        a.settle();
        assert_eq!(a.houses().count(), 0, "nothing stands on unused ground");
        assert!(a.worn().all(|s| s.is_empty()));

        a.grow(0.5);
        a.settle();
        let before = a.clone();
        let i = (1..=a.rows).find(|i| a.parcels[*i].in_use() && a.parcels[*i].street.is_some()).unwrap();
        a.set_parcel(i, ParcelState::sound(Purpose::Market, 100));
        a.settle();
        for (j, (p, q)) in a.parcels.iter().zip(&before.parcels).enumerate() {
            assert_eq!(p == q, j != i, "parcel {j}");
        }
        a.set_parcel(i, before.parcels[i].state);
        a.settle();
        assert_eq!(a, before, "the same state gives the same town");

        // The last plot of all, used on its own, still gets a way to it.
        for j in 0..a.parcels.len() {
            let purpose = a.parcels[j].state.purpose;
            a.set_parcel(j, ParcelState::sound(purpose, 0));
        }
        let far = (1..=a.rows)
            .filter(|i| a.parcels[*i].street.is_some())
            .max_by(|x, y| a.parcels[*x].taken.total_cmp(&a.parcels[*y].taken))
            .unwrap();
        a.set_parcel(far, ParcelState::sound(Purpose::Residential, 10));
        let (mut k, mut at) = a.parcels[far].street.unwrap();
        loop {
            assert!(a.streets[k].reach >= at);
            let Some(up) = a.streets[k].leaves else { break };
            (k, at) = up;
        }
    }

    #[test]
    fn buildings_go_up_and_fall_down_by_stages() {
        let mut a = sample();
        let i = (1..=a.rows).find(|i| a.parcels[*i].state.purpose == Purpose::Residential).unwrap();
        let mut home = |level, condition| {
            for j in 0..a.parcels.len() {
                let purpose = a.parcels[j].state.purpose;
                a.set_parcel(j, ParcelState::sound(purpose, 0));
            }
            a.set_parcel(i, ParcelState { condition, ..ParcelState::sound(Purpose::Residential, level) });
            a.settle();
            a.houses().find(|h| h.door && h.chimney).unwrap()
        };
        let built: Vec<f32> = (1..=20).map(|l| home(l, 100).built).collect();
        assert!(built[0] > 0.0 && built[0] < 0.2 && built[19] == 1.0, "{built:?}");
        assert!(built.windows(2).all(|w| w[0] <= w[1] && w[1] - w[0] < 0.15), "{built:?}");
        let ruin: Vec<f32> = (0..=20).map(|c| home(40, 100 - c * 5).ruin).collect();
        assert!(ruin[0] == 0.0 && ruin[20] == 1.0 && ruin.windows(2).all(|w| w[0] < w[1]), "{ruin:?}");
        assert_eq!(home(100, 100).built, 1.0);
        assert_eq!(home(40, 100).style() >> 17, 0, "a sound house carries no stage");
    }

    /// However much changes at once, no frame shows more than a little of it, and what is
    /// drawn ends up as if it had always been so.
    #[test]
    fn nothing_changes_at_once() {
        type Drawn = std::collections::HashMap<(u32, i64, i64), f32>;
        let drawn = |a: &Settlement| {
            let mut all = Drawn::new();
            let place = |p: DVec2| ((p.x * 8.0) as i64, (p.y * 8.0) as i64);
            for h in a.houses() {
                let (x, y) = place(h.pos);
                // Walls tell a bridge from the one that takes its place.
                all.insert((h.kind as u32 * 4 + h.wall as u32, x, y), h.built * (1.0 - h.ruin));
            }
            for p in a.plots().flatten() {
                let (x, y) = place(p.pos);
                let most = all.entry((100 + p.kind as u32, x, y)).or_default();
                *most = most.max(p.amount);
            }
            for (j, s) in a.worn().flatten().enumerate() {
                let (x, y) = place(s.0);
                all.insert((200 + j as u32, x, y), 0.0);
            }
            all
        };
        let mut a = sample();
        let run = |a: &mut Settlement| {
            let mut was = drawn(a);
            let mut frames = 0;
            while a.ease(1.0 / 60.0) {
                let now = drawn(a);
                for (key, amount) in was.iter().chain(&now) {
                    if key.0 < 200 {
                        let step = (now.get(key).unwrap_or(&0.0) - was.get(key).unwrap_or(&0.0)).abs();
                        assert!(step < 0.4, "{key:?} jumps by {step} (at {amount}) in frame {frames}");
                    }
                }
                was = now;
                frames += 1;
                assert!(frames < 60 * 30, "never settles");
            }
            a.take_changes();
            let mut done = a.clone();
            done.settle();
            assert_eq!(*a, done);
            frames
        };
        a.grow(1.0);
        assert!(run(&mut a) > 60);
        let i = (1..=a.rows).find(|i| a.parcels[*i].state.purpose == Purpose::Residential).unwrap();
        a.set_parcel(i, ParcelState { condition: 40, ..ParcelState::sound(Purpose::Market, 80) });
        assert!(run(&mut a) > 60);
        a.grow(0.0);
        run(&mut a);
    }

    /// Villages laid out where the ground asks something of them, a few cells apart over a world.
    /// `of` says which cells to take, by how steep they are and how many cells it is to open water.
    fn laid_out(world: &World, rivers: &[RiverSegment], most: usize, of: impl Fn(f64, i64) -> bool) -> Vec<Settlement> {
        let t = &world.terrain;
        let cell_m = super::super::ScaleConfig::default().cell_m;
        let land = Land { world, cell_m, streams: Vec::new() };
        let at = |i: usize| DVec2::new((i % t.width) as f64 + 0.5, (i / t.width) as f64 + 0.5) * cell_m;
        let to_water = |i: usize| (0..6).find(|r| land.open_water_near(at(i), *r)).unwrap_or(6);
        let fits = |i: &usize| t.is_land(*i) && land.freeboard(at(*i)) > 2.0 && of(land.gradient(at(*i)).length(), to_water(*i));
        let cells: Vec<usize> = (0..t.elevation_m.len()).filter(fits).collect();
        let every = (cells.len() / most).max(1);
        cells.iter().step_by(every).take(most).map(|i| layout(world, cell_m, rivers, at(*i), hash_at(at(*i)))).collect()
    }

    #[test]
    fn streets_and_plots_keep_to_easy_slopes() {
        let world = crate::world::generate("continents", 7, 6, 1, &crate::world::Shape::default()).unwrap();
        let scale = super::super::ScaleConfig::default();
        let rivers = super::super::extract_river_network(&world, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        let land = Land { world: &world, cell_m: scale.cell_m, streams: Vec::new() };
        let towns = laid_out(&world, &rivers, 20, |steep, water| (0.1..0.3).contains(&steep) && water > 5);
        assert_eq!(towns.len(), 20);
        let (mut steep, mut steps) = (0, 0);
        for st in &towns {
            for (k, s) in st.streets.iter().enumerate() {
                match s.leaves {
                    Some((from, at)) => assert!(from < k && at < st.streets[from].points.len()),
                    None => assert!(s.points[0].distance(st.hearth) < 60.0, "a street from nowhere"),
                }
                for (w, _) in s.points.windows(2).zip(&s.over[1..]).filter(|w| !w.1) {
                    steps += 1;
                    steep += usize::from((land.height(w[1]) - land.height(w[0])).abs() > 0.15 * w[0].distance(w[1]));
                }
            }
            assert!(st.parcels[1..=st.rows].iter().all(|p| land.rise(&p.rect) <= PLOT_RISE_M));
        }
        assert!(steep * 20 < steps, "{steep} of {steps} steps are steep");
        let playable = towns.iter().filter(|t| t.rows >= 14).count();
        assert!(playable >= 10, "{playable} of 20 have room");
    }

    #[test]
    fn towns_by_the_sea_have_plots_at_the_water() {
        let world = crate::world::generate("continents", 1, 6, 1, &crate::world::Shape::default()).unwrap();
        let scale = super::super::ScaleConfig::default();
        let rivers = super::super::extract_river_network(&world, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        let land = Land { world: &world, cell_m: scale.cell_m, streams: Vec::new() };
        let towns = laid_out(&world, &rivers, 14, |steep, water| steep < 0.08 && water == 2);
        for st in &towns {
            let dry = |p: DVec2| land.freeboard(p) > SHORE_M;
            assert!(st.parcels[1..].iter().all(|p| dry(p.rect.c)), "a plot in the sea");
            assert!(st.streets.iter().flat_map(|s| &s.points).all(|p| dry(*p)), "a street in the sea");
        }
        let by_water: Vec<usize> = towns.iter().map(|t| t.plots_by_water(&world, scale.cell_m)).collect();
        assert!(by_water.iter().filter(|n| **n >= 4).count() * 3 >= towns.len() * 2, "{by_water:?}");
    }

    #[test]
    fn streams_near_a_place_are_all_found() {
        let world = crate::world::generate("continents", 7, 6, 1, &crate::world::Shape::default()).unwrap();
        let scale = super::super::ScaleConfig::default();
        let rivers = super::super::extract_river_network(&world, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        let all: Vec<DVec2> = channel_points(&rivers).map(|c| c.p).collect();
        for at in all.iter().step_by(all.len() / 40) {
            for reach in [15.0, 900.0] {
                let near: Vec<DVec2> = channels_near(&rivers, *at, reach).map(|c| c.p).collect();
                let slow: Vec<DVec2> = all.iter().copied().filter(|p| p.distance(*at) < reach).collect();
                assert_eq!(near, slow);
            }
        }
    }

    /// World 1 starts beside a lake one cell wide: nothing is planned in it, nor in any other.
    #[test]
    fn nothing_is_planned_in_a_lake() {
        let w = crate::world::generate("continents", 1, 6, 1, &crate::world::Shape::default()).unwrap();
        let t = &w.terrain;
        let cell_m = super::super::ScaleConfig::default().cell_m;
        let land = Land { world: &w, cell_m, streams: Vec::new() };
        let (mut lakes, mut wet) = (0, 0);
        for (x, y) in (2..t.height - 2).flat_map(|y| (2..t.width - 2).map(move |x| (x, y))) {
            let i = y * t.width + x;
            if t.bathymetry_m[i] > 0.0 && t.water_level_m[i] > t.sea_level_m + 0.05 {
                // Shores wander, so a lake's own cell need not be under water, but most are.
                lakes += 1;
                let p = DVec2::new(x as f64 + 0.5, y as f64 + 0.5) * cell_m;
                wet += usize::from(land.freeboard(p) < 0.0 && !land.walkable(p));
            }
        }
        assert!(lakes > 0 && wet * 10 > lakes * 6, "{wet} of {lakes} lake cells are wet");
    }

    /// An urbanised field is a lane from a street, with small plots along it that are clear of all else.
    #[test]
    fn fields_have_room_for_small_plots() {
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let scale = super::super::ScaleConfig::default();
        let rivers = super::super::extract_river_network(&world, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        let mut towns = laid_out(&world, &rivers, 12, |steep, _| steep < 0.2);
        let (mut fields, mut fit, mut small) = (0, 0, 0);
        for st in &mut towns {
            let ends = st.road_ends().len();
            let sites = st.clear_for_game().len();
            let more = st.lay_small_plots(&world, scale.cell_m);
            assert_eq!(st.road_ends().len(), ends, "a road leaves by a field");
            assert!(more.iter().enumerate().all(|(k, s)| s.parcel == sites + 1 + k));
            fields += st.tilled;
            small += more.len();
            let mut of: Vec<usize> = more.iter().filter_map(|s| s.within).collect();
            of.dedup();
            fit += of.len();
            for (k, s) in more.iter().enumerate() {
                let field = &st.parcels[s.within.unwrap()];
                let r = st.parcels[s.parcel].rect;
                assert!(r.corners().iter().all(|c| field.distance(*c) == 0.0), "a plot outside its field");
                assert!(st.parcels[..=st.rows].iter().all(|p| !p.rect.overlaps(&r, 1.0)), "a plot on another");
                assert!(more[..k].iter().all(|o| !st.parcels[o.parcel].rect.overlaps(&r, 1.0)), "small plots overlap");
                assert!(st.streets.iter().flat_map(|s| &s.points).all(|q| r.distance(*q) > 1.0), "a plot on a street");
            }
            // The lane is there as long as the field is urbanised.
            let Some(of) = of.first() else { continue };
            let (lane, _) = st.parcels[*of].lane.unwrap();
            assert_eq!(st.streets[lane].walked(), 0);
            st.set_parcel(*of, ParcelState::sound(Purpose::Urban, 100));
            st.settle();
            assert_eq!(st.streets[lane].walked(), st.streets[lane].points.len() - 1);
            st.set_parcel(*of, ParcelState::sound(Purpose::Farmland, 0));
            st.settle();
            assert_eq!(st.streets[lane].walked(), 0);
        }
        assert!(fit * 2 > fields && small > fit * 3, "{fit} of {fields} fields have {small} plots");
    }
}
