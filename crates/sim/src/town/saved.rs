//! How tables of the state are written, so that a newer build can still read them.
//!
//! A table that goes by good, job or the like is an array here, and a map by name in a save: a new
//! good would otherwise shift all that come after it. What a save does not have gets the value it
//! would start with, and what the rules no longer know is passed over.
//!
//! What a rule adds to the state needs `#[serde(default)]`, or saves made before it cannot be read;
//! the tests here open an old one.

use std::collections::BTreeMap;
use std::marker::PhantomData;

use serde::de::IntoDeserializer;
use serde::de::value::Error as NameError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::hall::Duty;
use super::{BuildingKind, Class, Command, Good, Ground, Job, Need, Plot, Resource, Town};
use crate::ecs::Entity;

/// What a table can go by. `ALL` is in the order of the table.
pub trait Key: Copy + PartialEq + Serialize + for<'de> Deserialize<'de> + 'static {
    const KEYS: &'static [Self];
}

macro_rules! keys {
    ($($t:ty),*) => { $(impl Key for $t { const KEYS: &'static [Self] = &<$t>::ALL; })* };
}
keys!(Class, Duty, Good, Job, Need, Resource);

/// For `#[serde(with = "By::<Good>")]`.
#[derive(Debug)]
pub struct By<K>(PhantomData<K>);

impl<K: Key> By<K> {
    /// # Errors
    /// Whatever the format says.
    pub fn serialize<V: Serialize, S: Serializer, const N: usize>(
        table: &[V; N],
        to: S,
    ) -> Result<S::Ok, S::Error> {
        to.collect_map(K::KEYS.iter().zip(table))
    }

    /// # Errors
    /// If it is no table of such values.
    pub fn deserialize<'de, V, D, const N: usize>(from: D) -> Result<[V; N], D::Error>
    where
        V: Copy + Default + Deserialize<'de>,
        D: Deserializer<'de>,
    {
        Self::or(from, V::default())
    }

    /// The same, with `missing` for what is not in the save.
    ///
    /// # Errors
    /// If it is no table of such values.
    pub fn or<'de, V, D, const N: usize>(from: D, missing: V) -> Result<[V; N], D::Error>
    where
        V: Copy + Deserialize<'de>,
        D: Deserializer<'de>,
    {
        let mut table = [missing; N];
        for (key, value) in BTreeMap::<String, V>::deserialize(from)? {
            // Read as a key first, so that one that was renamed is known by its old name.
            let read: Result<K, NameError> = K::deserialize(key.as_str().into_deserializer());
            let Ok(k) = read else { continue };
            let at = K::KEYS.iter().position(|n| *n == k);
            if let Some(to) = at.and_then(|n| table.get_mut(n)) {
                *to = value;
            }
        }
        Ok(table)
    }
}

/// For arrays that go by nothing with a name, which only grow at the end:
/// `#[serde(with = "row")]`.
pub mod row {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    /// # Errors
    /// Whatever the format says.
    pub fn serialize<V: Serialize, S: Serializer, const N: usize>(
        row: &[V; N],
        to: S,
    ) -> Result<S::Ok, S::Error> {
        to.collect_seq(row)
    }

    /// # Errors
    /// If it is no list of such values.
    pub fn deserialize<'de, V, D, const N: usize>(from: D) -> Result<[V; N], D::Error>
    where
        V: Copy + Default + Deserialize<'de>,
        D: Deserializer<'de>,
    {
        let read = Vec::<V>::deserialize(from)?;
        let mut row = [V::default(); N];
        for (to, value) in row.iter_mut().zip(read) {
            *to = value;
        }
        Ok(row)
    }
}

impl Town {
    /// Moves the town onto `plots`, the best placed first, when the land is not laid out as it was
    /// when it was saved: each building to the nearest plot that it can stand on. Returns how many
    /// found none and are gone.
    pub fn move_onto(&mut self, plots: impl IntoIterator<Item = Plot>) -> u32 {
        let plots: Vec<Plot> = plots.into_iter().collect();
        let on = |t: &Self, b: Entity| Some(*t.plots.get(t.buildings.get(b)?.plot)?);
        // The fields first, as the small plots go where theirs has gone.
        let mut all: Vec<Entity> = self.buildings.entities().collect();
        all.sort_by_key(|b| on(self, *b).is_some_and(|p| p.within.is_some()));
        let mut moves: Vec<(Entity, Plot, usize)> = Vec::new();
        let mut gone = Vec::new();
        for b in all {
            let (Some(old), Some(kind)) = (on(self, b), self.buildings.get(b).map(|b| b.kind))
            else {
                continue;
            };
            let field = old.within.map(|f| {
                let to = moves.iter().find(|(_, was, _)| was.id == f);
                to.map(|(_, _, n)| plots[*n].id)
            });
            // Docks once stood on village plots.
            let ground = match kind {
                BuildingKind::Dock => Ground::Shore,
                _ => old.ground,
            };
            let fits = |(n, p): &(usize, &Plot)| {
                p.ground == ground
                    && field.map_or(p.within.is_none(), |f| f.is_some() && p.within == f)
                    && moves.iter().all(|(_, _, taken)| taken != n)
            };
            let far = |p: &Plot| {
                let off = |a: i32, b: i32| i64::from(a.abs_diff(b)).pow(2);
                off(p.at.0, old.at.0) + off(p.at.1, old.at.1)
            };
            let free = plots.iter().enumerate().filter(fits);
            match free.min_by_key(|(_, p)| far(p)) {
                Some((n, _)) => moves.push((b, old, n)),
                None => gone.push((old.id, kind)),
            }
        }
        // A field given up for small plots can only go once they are clear.
        gone.sort_by_key(|(_, kind)| *kind == BuildingKind::Urban);
        let lost = gone.len();
        for (plot, _) in gone {
            let taken_down = self.carry_out(Command::Demolish { plot });
            debug_assert!(taken_down.is_ok(), "{taken_down:?}");
        }
        for p in self.plots.entities().collect::<Vec<_>>() {
            self.despawn(p);
        }
        let mut new = Vec::new();
        for p in plots {
            let e = self.spawn();
            self.plots.insert(e, p);
            new.push(e);
        }
        for (b, _, n) in moves {
            if let Some(b) = self.buildings.get_mut(b) {
                b.plot = new[n];
            }
        }
        for (_, hall) in self.halls.iter_mut() {
            hall.forget_plans();
        }
        u32::try_from(lost).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests;
