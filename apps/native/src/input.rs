//! Turning pointer input into drafted orders.
//!
//! The systems here map UI intents onto the seat's draft API. They draft only
//! what the seat's own view and the static world say is possible, and the seat
//! checks the whole draft before it is kept. Nothing here changes game state:
//! orders go back through the session.

use bevy_ecs::prelude::{Res, ResMut, Resource};
use sim::{Action, ParcelId, PlayerView, RegionId};

use crate::demo::{Session, StaticWorld};

/// The app's current selection.
#[derive(Resource, Debug, Default)]
pub struct Selection {
    /// The region the player is acting with.
    pub region: Option<RegionId>,
    /// The parcel under the pointer, for the hover outline.
    pub hover: Option<ParcelId>,
}

/// Which pointer button a click used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickKind {
    /// The primary button: select, or grow.
    Primary,
    /// The secondary button: shrink.
    Secondary,
}

/// One click on the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParcelClick {
    /// The parcel clicked.
    pub parcel: ParcelId,
    /// The button used.
    pub kind: ClickKind,
}

/// A one-shot command from the HUD.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Remove the last drafted order.
    Undo,
    /// Empty the draft.
    Clear,
    /// Seal and submit, then resolve if every seat is in.
    EndTurn,
}

/// Intents gathered from the UI, consumed by the input systems.
#[derive(Resource, Debug, Default)]
pub struct UiIntents {
    /// A pending grid click.
    pub click: Option<ParcelClick>,
    /// A pending HUD command.
    pub command: Option<Command>,
}

/// The latest feedback for the player.
#[derive(Resource, Debug, Default)]
pub struct Notice(pub String);

/// The region owning `parcel` in `view`, if any.
fn owner_of(view: &PlayerView, parcel: ParcelId) -> Option<RegionId> {
    view.regions
        .iter()
        .find(|region| region.parcels.contains(&parcel))
        .map(|region| region.id)
}

/// A short human-readable form of `action`.
#[must_use]
pub fn describe(action: &Action) -> String {
    match *action {
        Action::Grow { region, from, via } => {
            format!("grow region {} from {} via {}", region.0, from.0, via)
        }
        Action::Shrink { region, parcel } => {
            format!("shrink region {} at {}", region.0, parcel.0)
        }
    }
}

/// Drafts one action on the human seat, keeping it only if the rules accept
/// the draft so far.
fn draft(session: &mut Session, action: Action, notice: &mut Notice) {
    let human = session.human;
    let Some(seat) = session.table.seat_mut(human) else {
        return;
    };
    if !seat.draft(action) {
        notice.0 = "drafting is closed for this turn".to_string();
        return;
    }
    if let Err(error) = seat.check_draft() {
        if seat.undo().is_some() {
            notice.0 = format!("refused: {error}");
        }
        return;
    }
    notice.0 = format!("drafted {}", describe(&action));
}

/// Handles a primary click: select an owned region, or grow the selected one
/// into a bordering free parcel.
// `Res` parameters are bevy system parameters: they must be taken by value.
#[allow(clippy::needless_pass_by_value)]
pub fn draft_grow(
    mut session: ResMut<Session>,
    static_world: Res<StaticWorld>,
    mut selection: ResMut<Selection>,
    mut intents: ResMut<UiIntents>,
    mut notice: ResMut<Notice>,
) {
    let Some(click) = intents.click else {
        return;
    };
    if click.kind != ClickKind::Primary {
        return;
    }
    intents.click = None;
    let human = session.human;
    let selected = selection.region;
    let action = {
        let Some(seat) = session.table.seat(human) else {
            return;
        };
        let view = seat.view();
        if let Some(owner) = owner_of(view, click.parcel) {
            let mine = view
                .regions
                .iter()
                .any(|region| region.id == owner && region.player == human);
            if mine {
                selection.region = Some(owner);
                notice.0 = format!("selected region {}", owner.0);
            }
            return;
        }
        let Some(region) = selected else {
            notice.0 = "select a region first".to_string();
            return;
        };
        if !static_world.0.is_land(click.parcel) {
            notice.0 = "water cannot be claimed".to_string();
            return;
        }
        let from = static_world
            .0
            .neighbours(click.parcel)
            .iter()
            .copied()
            .find(|&neighbour| owner_of(view, neighbour) == Some(region));
        let Some(from) = from else {
            notice.0 = "no parcel of the selected region borders that one".to_string();
            return;
        };
        let Ok(via) = static_world.0.neighbours(from).binary_search(&click.parcel) else {
            return;
        };
        let Ok(via) = u16::try_from(via) else {
            return;
        };
        Action::Grow { region, from, via }
    };
    draft(&mut session, action, &mut notice);
}

/// Handles a secondary click: draft giving up an owned parcel.
pub fn draft_shrink(
    mut session: ResMut<Session>,
    mut intents: ResMut<UiIntents>,
    mut notice: ResMut<Notice>,
) {
    let Some(click) = intents.click else {
        return;
    };
    if click.kind != ClickKind::Secondary {
        return;
    }
    intents.click = None;
    let human = session.human;
    let action = {
        let Some(seat) = session.table.seat(human) else {
            return;
        };
        let view = seat.view();
        let Some(owner) = owner_of(view, click.parcel) else {
            notice.0 = "that parcel is not owned".to_string();
            return;
        };
        let Some(region) = view.regions.iter().find(|region| region.id == owner) else {
            return;
        };
        if region.player != human {
            notice.0 = "that region belongs to another player".to_string();
            return;
        }
        if region.parcels.len() <= 1 {
            notice.0 = "a region keeps at least one parcel".to_string();
            return;
        }
        Action::Shrink {
            region: owner,
            parcel: click.parcel,
        }
    };
    draft(&mut session, action, &mut notice);
}

/// Handles the Undo and Clear commands, leaving End Turn for [`end_turn`].
pub fn undo_clear(
    mut session: ResMut<Session>,
    mut intents: ResMut<UiIntents>,
    mut notice: ResMut<Notice>,
) {
    let Some(command) = intents.command else {
        return;
    };
    let human = session.human;
    match command {
        Command::Undo => {
            intents.command = None;
            let undone = session.table.seat_mut(human).and_then(client::Seat::undo);
            notice.0 = match undone {
                Some(action) => format!("undid {}", describe(&action)),
                None => "nothing to undo".to_string(),
            };
        }
        Command::Clear => {
            intents.command = None;
            if let Some(seat) = session.table.seat_mut(human) {
                seat.clear();
            }
            notice.0 = "draft cleared".to_string();
        }
        Command::EndTurn => {}
    }
}

/// Handles the End Turn command: seal and submit the draft, then resolve and
/// take in each seat's update if the table is ready.
pub fn end_turn(
    mut session: ResMut<Session>,
    mut intents: ResMut<UiIntents>,
    mut notice: ResMut<Notice>,
) {
    if intents.command != Some(Command::EndTurn) {
        return;
    }
    intents.command = None;
    let human = session.human;
    let Some(seat) = session.table.seat_mut(human) else {
        return;
    };
    let sealed = match seat.submit() {
        Ok(sealed) => sealed,
        Err(error) => {
            notice.0 = format!("cannot end turn: {error}");
            return;
        }
    };
    if let Err(refusal) = session.table.submit(sealed) {
        notice.0 = format!("the table refused the orders: {refusal}");
        return;
    }
    let Some(resolved) = session.table.try_resolve() else {
        notice.0 = "orders submitted; waiting for the other seats".to_string();
        return;
    };
    let turn = resolved.turn();
    let event_count = resolved.report().events.len();
    let updates: Vec<_> = resolved
        .updates()
        .map(|(player, update)| (player, update.clone()))
        .collect();
    for (player, update) in updates {
        if let Some(seat) = session.table.seat_mut(player) {
            seat.apply_report(update.report);
            seat.apply_view(update.view);
        }
    }
    notice.0 = format!("turn {turn} resolved: {event_count} events");
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::{IntoScheduleConfigs, Schedule, World};
    use sim::{Action, PlayerId};

    use super::*;
    use crate::demo::Demo;

    fn setup() -> (World, Schedule, RegionId) {
        let Demo {
            parcels,
            session,
            manifest,
            ..
        } = Demo::new().expect("demo world");
        let region = session
            .table
            .seat(PlayerId(0))
            .expect("seated")
            .view()
            .regions
            .iter()
            .find(|region| region.label == "Red")
            .expect("red")
            .id;
        let mut world = World::new();
        world.insert_resource(StaticWorld(parcels));
        world.insert_resource(session);
        world.insert_resource(manifest);
        world.insert_resource(Selection {
            region: Some(region),
            hover: None,
        });
        world.insert_resource(UiIntents::default());
        world.insert_resource(Notice::default());
        let mut schedule = Schedule::default();
        schedule.add_systems((draft_grow, draft_shrink, undo_clear, end_turn).chain());
        (world, schedule, region)
    }

    fn draft(world: &World) -> Vec<Action> {
        world
            .resource::<Session>()
            .table
            .seat(PlayerId(0))
            .expect("seated")
            .draft_orders()
            .to_vec()
    }

    #[test]
    fn an_adjacent_free_parcel_drafts_the_grow_action() {
        let (mut world, mut schedule, region) = setup();
        // Parcel 18 is red's seed; 19 is its third neighbour (neighbours: 10, 17, 19, 26).
        world.resource_mut::<UiIntents>().click = Some(ParcelClick {
            parcel: ParcelId(19),
            kind: ClickKind::Primary,
        });
        schedule.run(&mut world);
        assert_eq!(
            draft(&world),
            vec![Action::Grow {
                region,
                from: ParcelId(18),
                via: 2,
            }]
        );
    }

    #[test]
    fn a_distant_parcel_drafts_nothing() {
        let (mut world, mut schedule, _) = setup();
        world.resource_mut::<UiIntents>().click = Some(ParcelClick {
            parcel: ParcelId(0),
            kind: ClickKind::Primary,
        });
        schedule.run(&mut world);
        assert!(draft(&world).is_empty());
    }

    #[test]
    fn undo_removes_the_last_draft() {
        let (mut world, mut schedule, _) = setup();
        world.resource_mut::<UiIntents>().click = Some(ParcelClick {
            parcel: ParcelId(19),
            kind: ClickKind::Primary,
        });
        schedule.run(&mut world);
        assert_eq!(draft(&world).len(), 1);
        world.resource_mut::<UiIntents>().command = Some(Command::Undo);
        schedule.run(&mut world);
        assert!(draft(&world).is_empty());
    }

    #[test]
    fn ending_the_turn_resolves_and_advances_the_view() {
        let (mut world, mut schedule, region) = setup();
        {
            let mut session = world.resource_mut::<Session>();
            let seat = session.table.seat_mut(PlayerId(0)).expect("seated");
            assert!(seat.draft(Action::Grow {
                region,
                from: ParcelId(18),
                via: 2,
            }));
        }
        world.resource_mut::<UiIntents>().command = Some(Command::EndTurn);
        schedule.run(&mut world);

        let session = world.resource::<Session>();
        assert_eq!(session.table.turn(), 1);
        let seat = session.table.seat(PlayerId(0)).expect("seated");
        assert_eq!(seat.view().turn, 1);
        assert_eq!(seat.report().expect("report").turn, 0);
    }
}
