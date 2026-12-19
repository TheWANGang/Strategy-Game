//! What happened when a turn resolved.

use crate::encode::{put_u8, put_u32};
use crate::region::{ActionError, ParcelId, PlayerId, RegionId};

/// One change the rules made, in the order it happened.
///
/// Events are the only channel from `sim` to presentation: they state facts,
/// not how to draw them. Each variant is a canonical entry in the turn report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A region took an unowned parcel.
    RegionGrew {
        region: RegionId,
        from: ParcelId,
        to: ParcelId,
        player: PlayerId,
    },
    /// A region gave up a parcel.
    RegionShrank {
        region: RegionId,
        parcel: ParcelId,
        player: PlayerId,
    },
}

impl Event {
    /// Appends this event's canonical encoding: a kind tag, then its fields.
    pub fn encode(&self, out: &mut Vec<u8>) {
        match *self {
            Self::RegionGrew {
                region,
                from,
                to,
                player,
            } => {
                put_u8(out, 0);
                put_u32(out, region.0);
                put_u32(out, from.0);
                put_u32(out, to.0);
                put_u8(out, player.0);
            }
            Self::RegionShrank {
                region,
                parcel,
                player,
            } => {
                put_u8(out, 1);
                put_u32(out, region.0);
                put_u32(out, parcel.0);
                put_u8(out, player.0);
            }
        }
    }
}

/// The result of resolving one turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnReport {
    /// The turn that was resolved.
    pub turn: u32,
    /// What happened, in resolution order.
    pub events: Vec<Event>,
    /// Order sets that were refused, and why. A refused set changes nothing.
    pub rejected: Vec<(PlayerId, ActionError)>,
}
