//! ECS proxies: entities that mirror what the seat's view shows.
//!
//! The sim's ids are the keys: a proxy entity carries one id component and one
//! visual component. Nothing here reads game state. The only source is the
//! seat's [`PlayerView`](sim::PlayerView), and all visual state lives on the
//! proxies, so the ECS can be rebuilt from a view at any time.

use std::collections::BTreeMap;

use bevy_ecs::prelude::{Component, Entity, World};
use sim::{ParcelId, RegionId};

use crate::art::{ArtManifest, RegionArt};
use crate::demo::Session;

/// A proxy for one parcel the seat can see.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParcelProxy(pub ParcelId);

/// A proxy for one region the seat can see.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionProxy(pub RegionId);

/// The presentation state of a parcel proxy.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParcelVisual {
    /// The region that owns the parcel, if any.
    pub owner: Option<RegionId>,
}

/// The presentation state of a region proxy.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct RegionVisual {
    /// The region's look, resolved through the art manifest.
    pub art: RegionArt,
    /// The region's display label.
    pub label: String,
}

/// Mirrors the human seat's view into proxy entities.
///
/// Parcels and regions that appear in the view are spawned, changed visuals are
/// updated in place, and proxies the view no longer mentions are despawned.
pub fn sync_from_view(world: &mut World) {
    let Some((regions, parcels)) = desired(world) else {
        return;
    };
    sync_regions(world, &regions);
    sync_parcels(world, &parcels);
}

/// What the view currently says each proxy should show.
#[allow(clippy::type_complexity)]
fn desired(
    world: &World,
) -> Option<(
    BTreeMap<RegionId, RegionVisual>,
    BTreeMap<ParcelId, Option<RegionId>>,
)> {
    let session = world.get_resource::<Session>()?;
    let seat = session.table.seat(session.human)?;
    let view = seat.view();
    let manifest = world.get_resource::<ArtManifest>();
    let mut regions = BTreeMap::new();
    let mut parcels = BTreeMap::new();
    for region in &view.regions {
        let art = manifest.map_or_else(
            || RegionArt::from_colour(region.colour),
            |manifest| manifest.region(region.id, region.colour),
        );
        regions.insert(
            region.id,
            RegionVisual {
                art,
                label: region.label.clone(),
            },
        );
        for parcel in &region.parcels {
            parcels.insert(*parcel, Some(region.id));
        }
    }
    Some((regions, parcels))
}

/// Spawns, updates and despawns region proxies.
fn sync_regions(world: &mut World, desired: &BTreeMap<RegionId, RegionVisual>) {
    let existing: Vec<(Entity, RegionId)> = {
        let mut query = world.query::<(Entity, &RegionProxy)>();
        query
            .iter(world)
            .map(|(entity, proxy)| (entity, proxy.0))
            .collect()
    };
    for &(entity, id) in &existing {
        if let Some(visual) = desired.get(&id) {
            if let Some(mut current) = world.get_mut::<RegionVisual>(entity)
                && *current != *visual
            {
                *current = visual.clone();
            }
        } else {
            world.despawn(entity);
        }
    }
    for (id, visual) in desired {
        if existing.iter().any(|&(_, known)| known == *id) {
            continue;
        }
        world.spawn((RegionProxy(*id), visual.clone()));
    }
}

/// Spawns, updates and despawns parcel proxies.
fn sync_parcels(world: &mut World, desired: &BTreeMap<ParcelId, Option<RegionId>>) {
    let existing: Vec<(Entity, ParcelId)> = {
        let mut query = world.query::<(Entity, &ParcelProxy)>();
        query
            .iter(world)
            .map(|(entity, proxy)| (entity, proxy.0))
            .collect()
    };
    for &(entity, id) in &existing {
        if let Some(owner) = desired.get(&id) {
            if let Some(mut current) = world.get_mut::<ParcelVisual>(entity)
                && current.owner != *owner
            {
                current.owner = *owner;
            }
        } else {
            world.despawn(entity);
        }
    }
    for (id, owner) in desired {
        if existing.iter().any(|&(_, known)| known == *id) {
            continue;
        }
        world.spawn((ParcelProxy(*id), ParcelVisual { owner: *owner }));
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::{Schedule, World};
    use sim::PlayerId;

    use super::*;
    use crate::demo::Demo;

    fn count<C: Component>(world: &mut World) -> usize {
        let mut query = world.query::<&C>();
        query.iter(world).count()
    }

    fn setup() -> (World, Schedule, RegionId, RegionId) {
        let demo = Demo::new().expect("demo world");
        let human = demo.session.human;
        let view = demo
            .session
            .table
            .seat(human)
            .expect("seated")
            .view()
            .clone();
        let red = view
            .regions
            .iter()
            .find(|region| region.label == "Red")
            .expect("red")
            .id;
        let blue = view
            .regions
            .iter()
            .find(|region| region.label == "Blue")
            .expect("blue")
            .id;
        let mut world = World::new();
        world.insert_resource(demo.session);
        world.insert_resource(demo.manifest);
        let mut schedule = Schedule::default();
        schedule.add_systems(sync_from_view);
        (world, schedule, red, blue)
    }

    fn next_view(world: &World, human: PlayerId) -> sim::PlayerView {
        let mut view = world
            .resource::<Session>()
            .table
            .seat(human)
            .expect("seated")
            .view()
            .clone();
        view.turn += 1;
        view
    }

    fn apply(world: &mut World, human: PlayerId, view: sim::PlayerView) {
        world
            .resource_mut::<Session>()
            .table
            .seat_mut(human)
            .expect("seated")
            .apply_view(view);
    }

    #[test]
    fn sync_spawns_updates_and_despawns() {
        let (mut world, mut schedule, red, blue) = setup();
        let human = PlayerId(0);
        schedule.run(&mut world);
        assert_eq!(count::<RegionProxy>(&mut world), 2);
        assert_eq!(count::<ParcelProxy>(&mut world), 2);

        // The same regions, one more parcel, and a new label: update and spawn.
        let mut grown = next_view(&world, human);
        let region = grown
            .regions
            .iter_mut()
            .find(|region| region.id == red)
            .expect("red");
        region.label = "Crimson".to_string();
        region.parcels.push(ParcelId(19));
        apply(&mut world, human, grown);
        schedule.run(&mut world);
        assert_eq!(count::<RegionProxy>(&mut world), 2);
        assert_eq!(count::<ParcelProxy>(&mut world), 3);
        let label = {
            let mut query = world.query::<&RegionVisual>();
            query
                .iter(&world)
                .find(|visual| visual.label == "Crimson")
                .map(|visual| visual.label.clone())
        };
        assert_eq!(label.as_deref(), Some("Crimson"));

        // A view without the blue region: despawn it and its parcel.
        let mut smaller = next_view(&world, human);
        smaller.regions.retain(|region| region.id != blue);
        apply(&mut world, human, smaller);
        schedule.run(&mut world);
        assert_eq!(count::<RegionProxy>(&mut world), 1);
        assert_eq!(count::<ParcelProxy>(&mut world), 2);
    }
}
