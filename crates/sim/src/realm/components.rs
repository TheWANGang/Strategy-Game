//! Components of the realm template. Each is plain data; rules live in systems.

use crate::ecs::{Entity, Fnv, Permille, StateHash};

/// What a person or place is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name(pub String);

/// A person's needs. They fall every tick and are met from their settlement's stock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Needs {
    pub food: Permille,
    pub warmth: Permille,
    pub rest: Permille,
}

/// The goods a settlement really holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stock {
    pub grain: u32,
    pub wood: u32,
    pub stone: u32,
    pub iron: u32,
}

/// What a settlement gathers or grows each tick, before anyone eats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Yield(pub Stock);

/// What the settlement's office holder says it holds. Panels show this, not [`Stock`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report(pub Stock);

/// How many people a settlement has, when it is simulated in aggregate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Population(pub u32);

/// Marks a settlement a player has taken in hand: its people are simulated one by one.
/// Set by a command, never by the camera, so every machine agrees on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InHand;

/// The settlement or lord this one owes allegiance to. A realm is the web these form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwornTo(pub Entity);

/// How well a settlement is linked to the seat of its realm: roads, distance, rail. A
/// logistics system will set it; the template keeps whatever it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connection(pub Permille);

/// Governance choices that bend an office holder's temperament.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Governance {
    pub stipend: bool,
    pub audited: bool,
}

/// The person holds office over a settlement: a reeve. Rules reach the settlement only
/// through them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Office {
    pub of: Entity,
}

/// What a person owes their ruler, and feels they are owed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loyalty(pub Permille);

/// A small fixed bias on top of temperament, so two people in the same place still differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trait {
    Diligent,
    Idle,
    Grasping,
    Proud,
}

/// How a person carries out rules right now. Worked out every tick from loyalty, scarcity
/// and connection, with governance and [`Trait`] as modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Temperament {
    /// Does what was asked.
    Content,
    /// Does it late, or by half.
    Lazy,
    /// Keeps the letter of a rule and not its spirit.
    Literal,
    /// Does it, and skims on the way.
    Greedy,
    /// Ignores rules and lets reports go stale.
    Disloyal,
}

/// The settlement a person lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Home(pub Entity);

/// What a person has taken for themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Purse(pub u32);

/// A standing order on a settlement. Rules cascade: a settlement without its own rule of a
/// kind follows the rule of the one it is sworn to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Send grain above `keep` to `to` every tick.
    SendSurplus { to: Entity, keep: u32 },
    /// Do not fell trees in this settlement's woods.
    NoFelling,
}

/// A settlement's own rules, in the order they apply.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules(pub Vec<Rule>);

/// How many ticks in a row a settlement's office holder has been disloyal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unrest(pub u32);

impl StateHash for Name {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_str(&self.0);
    }
}

impl StateHash for Needs {
    fn hash_into(&self, h: &mut Fnv) {
        self.food.hash_into(h);
        self.warmth.hash_into(h);
        self.rest.hash_into(h);
    }
}

impl StateHash for Stock {
    fn hash_into(&self, h: &mut Fnv) {
        for v in [self.grain, self.wood, self.stone, self.iron] {
            h.write_u32(v);
        }
    }
}

impl StateHash for Yield {
    fn hash_into(&self, h: &mut Fnv) {
        self.0.hash_into(h);
    }
}

impl StateHash for Report {
    fn hash_into(&self, h: &mut Fnv) {
        self.0.hash_into(h);
    }
}

impl StateHash for Population {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u32(self.0);
    }
}

impl StateHash for InHand {
    fn hash_into(&self, _: &mut Fnv) {}
}

impl StateHash for SwornTo {
    fn hash_into(&self, h: &mut Fnv) {
        self.0.hash_into(h);
    }
}

impl StateHash for Connection {
    fn hash_into(&self, h: &mut Fnv) {
        self.0.hash_into(h);
    }
}

impl StateHash for Governance {
    fn hash_into(&self, h: &mut Fnv) {
        self.stipend.hash_into(h);
        self.audited.hash_into(h);
    }
}

impl StateHash for Office {
    fn hash_into(&self, h: &mut Fnv) {
        self.of.hash_into(h);
    }
}

impl StateHash for Loyalty {
    fn hash_into(&self, h: &mut Fnv) {
        self.0.hash_into(h);
    }
}

impl StateHash for Trait {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(*self as u8);
    }
}

impl StateHash for Temperament {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(*self as u8);
    }
}

impl StateHash for Home {
    fn hash_into(&self, h: &mut Fnv) {
        self.0.hash_into(h);
    }
}

impl StateHash for Purse {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u32(self.0);
    }
}

impl StateHash for Rule {
    fn hash_into(&self, h: &mut Fnv) {
        match self {
            Self::SendSurplus { to, keep } => {
                h.write_u8(0);
                to.hash_into(h);
                h.write_u32(*keep);
            }
            Self::NoFelling => h.write_u8(1),
        }
    }
}

impl StateHash for Rules {
    fn hash_into(&self, h: &mut Fnv) {
        self.0.hash_into(h);
    }
}

impl StateHash for Unrest {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u32(self.0);
    }
}
