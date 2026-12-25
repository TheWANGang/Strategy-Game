use serde::{Deserialize, Serialize};

use std::collections::BTreeMap;

use super::{Entity, Fnv, StateHash};

/// Every entity's value of one component type, in entity id order.
///
/// Backed by a `BTreeMap` for now: simple, ordered and good enough for the first rules. If a
/// store gets hot it can become a dense vector indexed by id without changing this interface.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Store<T> {
    items: BTreeMap<Entity, T>,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Self {
            items: BTreeMap::new(),
        }
    }
}

impl<T> Store<T> {
    /// Set `e`'s component, returning the one it replaces.
    pub fn insert(&mut self, e: Entity, value: T) -> Option<T> {
        self.items.insert(e, value)
    }

    pub fn remove(&mut self, e: Entity) -> Option<T> {
        self.items.remove(&e)
    }

    #[must_use]
    pub fn get(&self, e: Entity) -> Option<&T> {
        self.items.get(&e)
    }

    pub fn get_mut(&mut self, e: Entity) -> Option<&mut T> {
        self.items.get_mut(&e)
    }

    #[must_use]
    pub fn contains(&self, e: Entity) -> bool {
        self.items.contains_key(&e)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Entities that have this component, in id order.
    pub fn entities(&self) -> impl Iterator<Item = Entity> + '_ {
        self.items.keys().copied()
    }

    /// Components in entity id order.
    pub fn iter(&self) -> impl Iterator<Item = (Entity, &T)> {
        self.items.iter().map(|(e, v)| (*e, v))
    }

    /// Components in entity id order, mutably.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Entity, &mut T)> {
        self.items.iter_mut().map(|(e, v)| (*e, v))
    }
}

impl<T: StateHash> StateHash for Store<T> {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u64(self.items.len() as u64);
        for (e, v) in &self.items {
            e.hash_into(h);
            v.hash_into(h);
        }
    }
}
