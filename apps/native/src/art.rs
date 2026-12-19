//! The art manifest: semantic ids to colours, label styles and sounds.
//!
//! Presentation reads only semantic ids (a parcel's terrain and owner, a region,
//! a kind of event). This module is where those ids become looks. It adds no
//! gameplay facts: an id it does not know gets a documented placeholder and one
//! warning, never a guess.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use bevy_ecs::prelude::Resource;
use egui::Color32;
use sim::{Colour, Event, ParcelId, RegionId};

use crate::audio::SoundId;

/// The fill used for a parcel with no matching art.
pub const PLACEHOLDER_FILL: Color32 = Color32::from_rgb(96, 96, 104);
/// The outline used for a parcel with no matching art.
pub const PLACEHOLDER_OUTLINE: Color32 = Color32::from_rgb(48, 48, 56);
/// The flash used for an event with no matching art.
pub const PLACEHOLDER_FLASH: Color32 = Color32::from_rgb(255, 255, 255);
/// The label colour used when no style is mapped.
pub const PLACEHOLDER_LABEL: Color32 = Color32::from_rgb(240, 240, 240);

/// How a region's label is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LabelStyle {
    /// The text colour.
    pub colour: Color32,
    /// The text size, in points.
    pub size: u8,
}

impl Default for LabelStyle {
    fn default() -> Self {
        Self {
            colour: PLACEHOLDER_LABEL,
            size: 12,
        }
    }
}

/// The look of one parcel cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParcelArt {
    /// The cell's fill.
    pub fill: Color32,
    /// The cell's outline.
    pub outline: Color32,
}

/// The look of one region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionArt {
    /// The region's colour.
    pub colour: Color32,
    /// How its label is drawn.
    pub label: LabelStyle,
}

impl RegionArt {
    /// The fallback look for a region: its own colour from the rules, with the
    /// placeholder label style.
    #[must_use]
    pub fn from_colour(colour: Colour) -> Self {
        Self {
            colour: colour32(colour),
            label: LabelStyle::default(),
        }
    }
}

/// The kind of a sim event, without the ids it carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventKind {
    /// A region took a parcel.
    RegionGrew,
    /// A region gave a parcel up.
    RegionShrank,
}

impl EventKind {
    /// The semantic kind of `event`, dropping its ids.
    #[must_use]
    pub fn of(event: &Event) -> Self {
        match event {
            Event::RegionGrew { .. } => Self::RegionGrew,
            Event::RegionShrank { .. } => Self::RegionShrank,
        }
    }
}

/// What an event looks and sounds like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventArt {
    /// The colour of its flash.
    pub flash: Color32,
    /// The sound it asks for.
    pub sound: SoundId,
}

/// A parcel lookup: terrain and owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ParcelKey {
    /// Whether the parcel is land.
    pub land: bool,
    /// The region that owns it, if any.
    pub owner: Option<RegionId>,
}

/// A semantic id that was looked up and not found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum WarnKey {
    Parcel(ParcelKey),
    Region(RegionId),
    Event(EventKind),
}

/// Maps semantic ids to their art.
///
/// A missing entry is not an error: the lookup returns a documented placeholder
/// and warns once for that id. The manifest never changes gameplay state, and it
/// cannot add facts the ids do not carry.
#[derive(Resource, Debug, Default)]
pub struct ArtManifest {
    parcels: BTreeMap<ParcelKey, ParcelArt>,
    regions: BTreeMap<RegionId, RegionArt>,
    events: BTreeMap<EventKind, EventArt>,
    warned: Mutex<BTreeSet<WarnKey>>,
}

impl ArtManifest {
    /// An empty manifest: every lookup falls back to a placeholder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Maps a parcel lookup to its art.
    pub fn set_parcel(&mut self, key: ParcelKey, art: ParcelArt) {
        self.parcels.insert(key, art);
    }

    /// Maps a region to its art.
    pub fn set_region(&mut self, id: RegionId, art: RegionArt) {
        self.regions.insert(id, art);
    }

    /// Maps an event kind to its art.
    pub fn set_event(&mut self, kind: EventKind, art: EventArt) {
        self.events.insert(kind, art);
    }

    /// The art for a parcel with this terrain and owner.
    ///
    /// Falls back to [`PLACEHOLDER_FILL`] and [`PLACEHOLDER_OUTLINE`], warning
    /// once for this exact lookup.
    #[must_use]
    pub fn parcel(&self, land: bool, owner: Option<RegionId>) -> ParcelArt {
        let key = ParcelKey { land, owner };
        self.parcels.get(&key).copied().unwrap_or_else(|| {
            self.warn_once(WarnKey::Parcel(key));
            ParcelArt {
                fill: PLACEHOLDER_FILL,
                outline: PLACEHOLDER_OUTLINE,
            }
        })
    }

    /// The art for a region.
    ///
    /// Falls back to `own`, the colour the rules carry for the region, warning
    /// once for this id.
    #[must_use]
    pub fn region(&self, id: RegionId, own: Colour) -> RegionArt {
        self.regions.get(&id).copied().unwrap_or_else(|| {
            self.warn_once(WarnKey::Region(id));
            RegionArt::from_colour(own)
        })
    }

    /// The art for a kind of event.
    ///
    /// Falls back to [`PLACEHOLDER_FLASH`] and [`SoundId::Placeholder`],
    /// warning once for this kind.
    #[must_use]
    pub fn event(&self, kind: EventKind) -> EventArt {
        self.events.get(&kind).copied().unwrap_or_else(|| {
            self.warn_once(WarnKey::Event(kind));
            EventArt {
                flash: PLACEHOLDER_FLASH,
                sound: SoundId::Placeholder,
            }
        })
    }

    /// Logs a missing entry the first time `key` is looked up.
    fn warn_once(&self, key: WarnKey) {
        let Ok(mut warned) = self.warned.lock() else {
            return;
        };
        if warned.insert(key) {
            log::warn!("no art for {key:?}; using the placeholder");
        }
    }
}

/// A deterministic shade variation for `parcel`, derived only from its id.
///
/// The variation is decoration: it makes a flat grid read as separate cells
/// without adding any fact the parcel id does not already carry.
#[must_use]
pub fn shade(base: Color32, parcel: ParcelId) -> Color32 {
    let step = i16::try_from(parcel.0 % 7).unwrap_or(0) - 3;
    Color32::from_rgb(
        shift(base.r(), step),
        shift(base.g(), step),
        shift(base.b(), step),
    )
}

/// `channel` moved by `delta`, clamped to a valid byte.
fn shift(channel: u8, delta: i16) -> u8 {
    let value = i16::from(channel) + delta;
    u8::try_from(value.clamp(0, 255)).unwrap_or(channel)
}

/// The egui colour for a sim [`Colour`].
#[must_use]
pub fn colour32(colour: Colour) -> Color32 {
    Color32::from_rgb(colour.0[0], colour.0[1], colour.0[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_ids_fall_back_to_placeholders() {
        let manifest = ArtManifest::new();
        assert_eq!(
            manifest.parcel(true, None),
            ParcelArt {
                fill: PLACEHOLDER_FILL,
                outline: PLACEHOLDER_OUTLINE
            }
        );
        assert_eq!(
            manifest.region(RegionId(9), Colour([1, 2, 3])),
            RegionArt {
                colour: Color32::from_rgb(1, 2, 3),
                label: LabelStyle::default()
            }
        );
        assert_eq!(
            manifest.event(EventKind::RegionGrew),
            EventArt {
                flash: PLACEHOLDER_FLASH,
                sound: SoundId::Placeholder
            }
        );
    }

    #[test]
    fn mapped_ids_win_over_the_fallback() {
        let mut manifest = ArtManifest::new();
        let art = ParcelArt {
            fill: Color32::from_rgb(10, 20, 30),
            outline: Color32::from_rgb(40, 50, 60),
        };
        manifest.set_parcel(
            ParcelKey {
                land: true,
                owner: Some(RegionId(1)),
            },
            art,
        );
        assert_eq!(manifest.parcel(true, Some(RegionId(1))), art);
        assert_ne!(manifest.parcel(true, None), art);
    }

    #[test]
    fn the_shade_is_stable_and_subtle() {
        let base = Color32::from_rgb(100, 100, 100);
        assert_eq!(shade(base, ParcelId(3)), shade(base, ParcelId(3)));
        let varied = shade(base, ParcelId(3));
        assert!(varied.r().abs_diff(base.r()) <= 3);
    }
}
