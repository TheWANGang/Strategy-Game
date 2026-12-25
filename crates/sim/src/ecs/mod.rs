//! A small entity-component store: the game state as one table (ADR 0031).
//!
//! Each thing in the world is an [`Entity`], an id that is never reused. What it has are
//! components, one [`Store`] per component type, ordered by entity id. Rules are systems:
//! plain functions run over the table in a fixed [`Schedule`] order every tick. Nothing is
//! iterated in an order that could differ between machines, and nothing uses floats, so two
//! copies given the same commands stay identical and [`StateHash`] can prove it.
//!
//! Game types live elsewhere (see [`crate::realm`]); this module knows nothing about them.
//! [`define_world!`](crate::define_world) builds a concrete world from a list of components.

use serde::{Deserialize, Serialize};

mod fixed;
mod hash;
mod rng;
mod schedule;
mod store;

pub use fixed::Permille;
pub use hash::{Fnv, StateHash};
pub use rng::Rng;
pub use schedule::{Schedule, SystemFn};
pub use store::Store;

/// Identity of a thing in the world. Ids are handed out in order and never reused, so an id
/// held by a component can go stale but never point at something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Entity(pub u32);

impl StateHash for Entity {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u32(self.0);
    }
}

/// Defines a world: a struct holding one [`Store`] per listed component, plus the entity
/// counter, the tick number and the seeded random generator. It gets `new(seed)`, `spawn`,
/// `despawn`, `is_alive` and `state_hash`.
///
/// ```
/// use sim::ecs::{Entity, Fnv, StateHash};
///
/// #[derive(Clone, Debug, PartialEq, Eq)]
/// pub struct Age(pub u32);
/// impl StateHash for Age {
///     fn hash_into(&self, h: &mut Fnv) { h.write_u32(self.0); }
/// }
///
/// sim::define_world! {
///     /// A tiny world.
///     pub struct Tiny { ages: Age }
/// }
///
/// let mut w = Tiny::new(7);
/// let e = w.spawn();
/// w.ages.insert(e, Age(3));
/// w.despawn(e);
/// assert!(w.ages.get(e).is_none());
/// ```
#[macro_export]
macro_rules! define_world {
    ($(#[$meta:meta])* pub struct $name:ident { $($field:ident : $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name {
            next: u32,
            alive: ::std::collections::BTreeSet<$crate::ecs::Entity>,
            /// Ticks completed so far.
            pub tick: u64,
            /// The only source of randomness. Part of the state, so it is saved and hashed.
            pub rng: $crate::ecs::Rng,
            $(pub $field: $crate::ecs::Store<$ty>,)*
        }

        impl $name {
            /// An empty world whose randomness starts from `seed`.
            #[must_use]
            pub fn new(seed: u64) -> Self {
                Self {
                    next: 0,
                    alive: ::std::collections::BTreeSet::new(),
                    tick: 0,
                    rng: $crate::ecs::Rng::new(seed),
                    $($field: $crate::ecs::Store::default(),)*
                }
            }

            /// A new entity with no components.
            pub fn spawn(&mut self) -> $crate::ecs::Entity {
                let e = $crate::ecs::Entity(self.next);
                self.next += 1;
                self.alive.insert(e);
                e
            }

            /// Remove an entity and every component it has.
            pub fn despawn(&mut self, e: $crate::ecs::Entity) {
                self.alive.remove(&e);
                $(self.$field.remove(e);)*
            }

            #[must_use]
            pub fn is_alive(&self, e: $crate::ecs::Entity) -> bool {
                self.alive.contains(&e)
            }

            /// Live entities in id order.
            pub fn entities(&self) -> impl Iterator<Item = $crate::ecs::Entity> + '_ {
                self.alive.iter().copied()
            }

            /// A hash of the whole state, for checking that two copies agree. Stable across
            /// platforms: every store is fed in a fixed order, entity by entity.
            #[must_use]
            pub fn state_hash(&self) -> u64 {
                use $crate::ecs::StateHash as _;
                let mut h = $crate::ecs::Fnv::new();
                h.write_u32(self.next);
                h.write_u64(self.tick);
                self.rng.hash_into(&mut h);
                for e in &self.alive {
                    e.hash_into(&mut h);
                }
                $(
                    h.write_str(stringify!($field));
                    self.$field.hash_into(&mut h);
                )*
                h.finish()
            }
        }
    };
}
