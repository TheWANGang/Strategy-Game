//! The realm template's systems, in the order [`schedule`] runs them. Each is a first, simple
//! version of a rule from the direction storybook, meant to be replaced as the rules firm up.

use std::collections::BTreeMap;

use super::components::{Rule, Temperament, Trait};
use super::{Event, World};
use crate::ecs::{Entity, Permille, Schedule};

/// The rules, in order. Changing the order changes the game.
#[must_use]
pub fn schedule() -> Schedule<World, Event> {
    Schedule::default()
        .then("harvest", harvest)
        .then("eat", eat)
        .then("needs", needs)
        .then("temperament", temperament)
        .then("reports", reports)
        .then("rules", rules)
        .then("allegiance", allegiance)
}

/// Every settlement adds its yield to its stock.
pub fn harvest(w: &mut World, _: &mut Vec<Event>) {
    let yields: Vec<(Entity, super::Stock)> = w.yields.iter().map(|(e, y)| (e, y.0)).collect();
    for (s, y) in yields {
        if let Some(st) = w.stock.get_mut(s) {
            st.grain = st.grain.saturating_add(y.grain);
            st.wood = st.wood.saturating_add(y.wood);
            st.stone = st.stone.saturating_add(y.stone);
            st.iron = st.iron.saturating_add(y.iron);
        }
    }
}

/// Every settlement eats one grain per person per tick, in bulk.
pub fn eat(w: &mut World, _: &mut Vec<Event>) {
    let eaters: Vec<(Entity, u32)> = w.population.iter().map(|(e, p)| (e, p.0)).collect();
    for (s, people) in eaters {
        if let Some(stock) = w.stock.get_mut(s) {
            stock.grain = stock.grain.saturating_sub(people);
        }
    }
}

/// Named people are simulated one by one only where their home is in hand. Their needs fall
/// each tick and recover while the home has grain and wood.
pub fn needs(w: &mut World, _: &mut Vec<Event>) {
    let people: Vec<(Entity, Entity)> = w.home.iter().map(|(e, h)| (e, h.0)).collect();
    for (person, home) in people {
        if !w.in_hand.contains(home) {
            continue;
        }
        let stock = w.stock.get(home).copied().unwrap_or_default();
        let Some(n) = w.needs.get_mut(person) else {
            continue;
        };
        let step = |v: Permille, have: bool| {
            if have {
                v.saturating_add(Permille::new(30))
            } else {
                v.saturating_sub(Permille::new(40))
            }
        };
        n.food = step(n.food, stock.grain > 0);
        n.warmth = step(n.warmth, stock.wood > 0);
    }
}

/// How short of grain a settlement is: 0 with eight ticks' food in store, 1 with none.
#[must_use]
pub fn scarcity(w: &World, s: Entity) -> Permille {
    let people = w.population.get(s).map_or(1, |p| p.0.max(1));
    let grain = w.stock.get(s).map_or(0, |st| st.grain);
    Permille::ONE.saturating_sub(Permille::ratio(grain, people.saturating_mul(8)))
}

/// An office holder's temperament from loyalty, scarcity and connection, with governance
/// and their personal trait as modifiers.
#[must_use]
pub fn temperament_of(w: &World, person: Entity, settlement: Entity) -> Temperament {
    let loyalty = w.loyalty.get(person).map_or(500, |l| u32::from(l.0.get()));
    let connection = w
        .connection
        .get(settlement)
        .map_or(0, |c| u32::from(c.0.get()));
    let plenty = u32::from(Permille::ONE.saturating_sub(scarcity(w, settlement)).get());
    let gov = w.governance.get(settlement).copied().unwrap_or_default();
    let score = loyalty
        + connection / 2
        + plenty / 2
        + if gov.stipend { 100 } else { 0 }
        + if gov.audited { 100 } else { 0 };
    let bias = w.traits.get(person).copied();
    let t = match score {
        1100.. => Temperament::Content,
        800..1100 => match bias {
            Some(Trait::Grasping) => Temperament::Greedy,
            Some(Trait::Idle) => Temperament::Lazy,
            Some(Trait::Proud) => Temperament::Literal,
            Some(Trait::Diligent) | None => Temperament::Content,
        },
        500..800 => match bias {
            Some(Trait::Grasping) => Temperament::Greedy,
            Some(Trait::Diligent) => Temperament::Literal,
            _ => Temperament::Lazy,
        },
        _ => Temperament::Disloyal,
    };
    if gov.audited && t == Temperament::Greedy {
        Temperament::Literal
    } else {
        t
    }
}

/// Loyalty follows what the ruler has done lately: it wears away in hunger and grows back
/// slowly in plenty, faster with a stipend. Then each office holder's temperament is worked
/// out for this tick.
pub fn temperament(w: &mut World, events: &mut Vec<Event>) {
    let holders: Vec<(Entity, Entity)> = w.office.iter().map(|(p, o)| (p, o.of)).collect();
    for (person, settlement) in holders {
        let hunger = scarcity(w, settlement);
        let paid = w.governance.get(settlement).is_some_and(|g| g.stipend);
        if let Some(l) = w.loyalty.get_mut(person) {
            l.0 = if hunger > Permille::new(800) {
                l.0.saturating_sub(Permille::new(20))
            } else if hunger < Permille::new(300) {
                l.0.saturating_add(Permille::new(if paid { 10 } else { 3 }))
            } else {
                l.0
            };
        }
        let t = temperament_of(w, person, settlement);
        if w.temperament.insert(person, t) != Some(t) {
            events.push(Event::TemperamentChanged { person, to: t });
        }
    }
}

/// Office holders write the reports the player reads. Honest ones copy the stock, lazy ones
/// only now and then, greedy ones skim first and report what was there before, and disloyal
/// ones let the report go stale.
pub fn reports(w: &mut World, events: &mut Vec<Event>) {
    let holders: Vec<(Entity, Entity)> = w.office.iter().map(|(p, o)| (p, o.of)).collect();
    for (person, s) in holders {
        let Some(stock) = w.stock.get(s).copied() else {
            continue;
        };
        match w.temperament.get(person).copied() {
            Some(Temperament::Content | Temperament::Literal) | None => {
                w.report.insert(s, super::Report(stock));
            }
            Some(Temperament::Lazy) => {
                if w.tick.is_multiple_of(4) {
                    w.report.insert(s, super::Report(stock));
                }
            }
            Some(Temperament::Greedy) => {
                let (grain, iron) = (stock.grain / 20, stock.iron / 10);
                if let Some(st) = w.stock.get_mut(s) {
                    st.grain -= grain;
                    st.iron -= iron;
                }
                if let Some(p) = w.purse.get_mut(person) {
                    p.0 += grain + iron;
                }
                w.report.insert(s, super::Report(stock));
                if grain + iron > 0 {
                    events.push(Event::Skimmed {
                        person,
                        amount: grain + iron,
                    });
                }
            }
            Some(Temperament::Disloyal) => {}
        }
    }
}

/// The rules that apply to `s`: its own, then for each kind it has no rule of, those of the
/// settlement it is sworn to, and so on up the chain.
#[must_use]
pub fn effective_rules(w: &World, s: Entity) -> Vec<Rule> {
    let mut out: Vec<Rule> = Vec::new();
    let mut at = Some(s);
    for _ in 0..16 {
        let Some(here) = at else { break };
        for r in w.rules.get(here).map_or(&[][..], |r| r.0.as_slice()) {
            if !out
                .iter()
                .any(|o| std::mem::discriminant(o) == std::mem::discriminant(r))
            {
                out.push(r.clone());
            }
        }
        at = w.sworn_to.get(here).map(|t| t.0).filter(|&t| t != here);
    }
    out
}

/// Carry out each settlement's rules, through its office holder's temperament. A settlement
/// with no office holder is run exactly as written (by the player, or a plain steward).
pub fn rules(w: &mut World, events: &mut Vec<Event>) {
    let holder: BTreeMap<Entity, Entity> = w.office.iter().map(|(p, o)| (o.of, p)).collect();
    let settlements: Vec<Entity> = w.stock.entities().collect();
    for s in settlements {
        let mood = holder
            .get(&s)
            .and_then(|p| w.temperament.get(*p).copied())
            .unwrap_or(Temperament::Content);
        for rule in effective_rules(w, s) {
            let Rule::SendSurplus { to, keep } = rule else {
                continue;
            };
            if to == s || !w.stock.contains(to) {
                continue;
            }
            let keep = match mood {
                Temperament::Disloyal => continue,
                Temperament::Lazy if !w.rng.chance(Permille::new(500)) => continue,
                Temperament::Literal => keep.saturating_mul(2),
                _ => keep,
            };
            let have = w.stock.get(s).map_or(0, |st| st.grain);
            let grain = have.saturating_sub(keep);
            if grain == 0 {
                continue;
            }
            if let Some(st) = w.stock.get_mut(s) {
                st.grain -= grain;
            }
            if let Some(st) = w.stock.get_mut(to) {
                st.grain = st.grain.saturating_add(grain);
            }
            events.push(Event::Sent { from: s, to, grain });
        }
    }
}

/// A settlement whose office holder stays disloyal grows restless, and after a while
/// wavers. Changing sides is left for a later rule; for now it is only reported.
pub fn allegiance(w: &mut World, events: &mut Vec<Event>) {
    let holders: Vec<(Entity, Entity)> = w.office.iter().map(|(p, o)| (p, o.of)).collect();
    for (person, s) in holders {
        let disloyal = w.temperament.get(person) == Some(&Temperament::Disloyal);
        let unrest = w.unrest.get(s).map_or(0, |u| u.0);
        let unrest = if disloyal { unrest + 1 } else { 0 };
        w.unrest.insert(s, super::Unrest(unrest));
        if unrest == 6 {
            events.push(Event::Wavering { settlement: s });
        }
    }
}
