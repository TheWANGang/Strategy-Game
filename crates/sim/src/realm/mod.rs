//! A template for the game's rules on top of [`crate::ecs`]: settlements, the people who run
//! them, rules that cascade along allegiances, and reports that can lie.
//!
//! Nothing here is final. It follows the direction storybook (`docs/vision`) closely enough
//! to show where each idea lives: a new idea is a component and a system. It does not touch
//! [`crate::region`], and nothing else depends on it yet.
//!
//! Who may issue which command is not modelled yet: that waits on how players and their
//! seats are decided.

pub mod components;
pub mod systems;

pub use components::*;

use crate::ecs::{Entity, Permille};

crate::define_world! {
    /// The realm template's state: every component store, the tick and the random generator.
    pub struct World {
        names: Name,
        needs: Needs,
        home: Home,
        stock: Stock,
        yields: Yield,
        report: Report,
        population: Population,
        in_hand: InHand,
        sworn_to: SwornTo,
        connection: Connection,
        governance: Governance,
        office: Office,
        loyalty: Loyalty,
        traits: Trait,
        temperament: Temperament,
        purse: Purse,
        rules: Rules,
        unrest: Unrest,
    }
}

/// What a player asks for. The only way anything outside the sim changes the state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Make `person` the office holder of `settlement`, replacing any other.
    Appoint { person: Entity, settlement: Entity },
    /// Remove `person` from office.
    Dismiss { person: Entity },
    /// Replace a settlement's own rules. An empty list means it follows its lord's.
    SetRules { settlement: Entity, rules: Rules },
    /// Take a settlement in hand (its people simulated one by one) or let it run in bulk.
    TakeInHand { settlement: Entity, in_hand: bool },
    SetGovernance {
        settlement: Entity,
        governance: Governance,
    },
}

/// Why a command was refused. A refused command changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    NotAPerson(Entity),
    NotASettlement(Entity),
    NotInOffice(Entity),
}

/// What happened during a tick, for the presentation to show. Events describe the state;
/// they never change it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Refused {
        index: usize,
        why: CommandError,
    },
    TemperamentChanged {
        person: Entity,
        to: Temperament,
    },
    Skimmed {
        person: Entity,
        amount: u32,
    },
    Sent {
        from: Entity,
        to: Entity,
        grain: u32,
    },
    Wavering {
        settlement: Entity,
    },
}

impl World {
    /// Apply `commands` in order, run every system once in schedule order, and advance the
    /// tick. Returns what happened.
    pub fn step(&mut self, commands: &[Command]) -> Vec<Event> {
        let mut events = Vec::new();
        for (index, c) in commands.iter().enumerate() {
            if let Err(why) = self.apply(c) {
                events.push(Event::Refused { index, why });
            }
        }
        systems::schedule().run(self, &mut events);
        self.tick += 1;
        events
    }

    /// Check a command and, if it is allowed, apply it.
    ///
    /// # Errors
    /// Returns why the command was refused; the state is then unchanged.
    pub fn apply(&mut self, c: &Command) -> Result<(), CommandError> {
        match c {
            Command::Appoint { person, settlement } => {
                self.person(*person)?;
                self.settlement(*settlement)?;
                let sitting: Vec<Entity> = self
                    .office
                    .iter()
                    .filter(|(_, o)| o.of == *settlement)
                    .map(|(p, _)| p)
                    .collect();
                for p in sitting {
                    self.office.remove(p);
                }
                self.office.insert(*person, Office { of: *settlement });
            }
            Command::Dismiss { person } => {
                self.office
                    .remove(*person)
                    .ok_or(CommandError::NotInOffice(*person))?;
                self.temperament.remove(*person);
            }
            Command::SetRules { settlement, rules } => {
                self.settlement(*settlement)?;
                self.rules.insert(*settlement, rules.clone());
            }
            Command::TakeInHand {
                settlement,
                in_hand,
            } => {
                self.settlement(*settlement)?;
                if *in_hand {
                    self.in_hand.insert(*settlement, InHand);
                } else {
                    self.in_hand.remove(*settlement);
                }
            }
            Command::SetGovernance {
                settlement,
                governance,
            } => {
                self.settlement(*settlement)?;
                self.governance.insert(*settlement, *governance);
            }
        }
        Ok(())
    }

    fn person(&self, e: Entity) -> Result<(), CommandError> {
        if self.needs.contains(e) {
            Ok(())
        } else {
            Err(CommandError::NotAPerson(e))
        }
    }

    fn settlement(&self, e: Entity) -> Result<(), CommandError> {
        if self.stock.contains(e) {
            Ok(())
        } else {
            Err(CommandError::NotASettlement(e))
        }
    }

    fn add_settlement(&mut self, name: &str, people: u32, stock: Stock, grows: Stock) -> Entity {
        let s = self.spawn();
        self.yields.insert(s, Yield(grows));
        self.names.insert(s, Name(name.into()));
        self.population.insert(s, Population(people));
        self.stock.insert(s, stock);
        self.report.insert(s, Report(stock));
        s
    }

    fn add_person(&mut self, name: &str, home: Entity, loyalty: u16, bias: Trait) -> Entity {
        let p = self.spawn();
        self.names.insert(p, Name(name.into()));
        let full = Permille::new(800);
        self.needs.insert(
            p,
            Needs {
                food: full,
                warmth: full,
                rest: full,
            },
        );
        self.home.insert(p, Home(home));
        self.loyalty.insert(p, Loyalty(Permille::new(loyalty)));
        self.traits.insert(p, bias);
        self.purse.insert(p, Purse(0));
        p
    }
}

/// The entities [`example`] creates, by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Example {
    pub ashford: Entity,
    pub wheatley: Entity,
    pub greyhollow: Entity,
    pub edda: Entity,
    pub godric: Entity,
    pub aelwyn: Entity,
}

/// The storybook's opening position: Ashford in hand, with Wheatley and Greyhollow sworn to
/// it and run by reeves. A realm rule sends grain above 400 to Ashford; Greyhollow adds its own
/// rule against felling and inherits the rest.
#[must_use]
pub fn example(seed: u64) -> (World, Example) {
    let mut w = World::new(seed);
    let stock = |grain, wood, stone, iron| Stock {
        grain,
        wood,
        stone,
        iron,
    };
    let ashford = w.add_settlement(
        "Ashford",
        160,
        stock(1600, 400, 120, 20),
        stock(120, 30, 0, 0),
    );
    let wheatley = w.add_settlement("Wheatley", 70, stock(900, 120, 10, 0), stock(100, 5, 0, 0));
    let greyhollow = w.add_settlement(
        "Greyhollow",
        45,
        stock(200, 90, 300, 60),
        stock(20, 10, 10, 4),
    );
    for (s, conn) in [(ashford, 1000), (wheatley, 800), (greyhollow, 300)] {
        w.connection.insert(s, Connection(Permille::new(conn)));
    }
    for s in [wheatley, greyhollow] {
        w.sworn_to.insert(s, SwornTo(ashford));
    }
    w.in_hand.insert(ashford, InHand);
    w.rules.insert(
        ashford,
        Rules(vec![Rule::SendSurplus {
            to: ashford,
            keep: 400,
        }]),
    );
    w.rules.insert(greyhollow, Rules(vec![Rule::NoFelling]));

    let edda = w.add_person("Edda", ashford, 900, Trait::Diligent);
    let godric = w.add_person("Godric", wheatley, 850, Trait::Diligent);
    let aelwyn = w.add_person("Aelwyn", greyhollow, 450, Trait::Grasping);
    w.office.insert(godric, Office { of: wheatley });
    w.office.insert(aelwyn, Office { of: greyhollow });
    (
        w,
        Example {
            ashford,
            wheatley,
            greyhollow,
            edda,
            godric,
            aelwyn,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_commands_same_state() {
        let (mut a, ex) = example(7);
        let (mut b, _) = example(7);
        let cmds = [Command::SetGovernance {
            settlement: ex.greyhollow,
            governance: Governance {
                stipend: true,
                audited: false,
            },
        }];
        for t in 0..40 {
            let c: &[Command] = if t == 3 { &cmds } else { &[] };
            assert_eq!(a.step(c), b.step(c));
        }
        assert_eq!(a.state_hash(), b.state_hash());
        assert_eq!(a, b);
    }

    #[test]
    fn a_greedy_reeve_skims_and_reports_the_old_figure() {
        let (mut w, ex) = example(1);
        let events = w.step(&[]);
        assert_eq!(w.temperament.get(ex.aelwyn), Some(&Temperament::Greedy));
        let real = w.stock.get(ex.greyhollow).expect("stock").iron;
        let told = w.report.get(ex.greyhollow).expect("report").0.iron;
        assert!(told > real, "reported {told}, holds {real}");
        assert!(w.purse.get(ex.aelwyn).expect("purse").0 > 0);
        assert!(events.iter().any(
            |e| matches!(e, Event::Skimmed { person, amount } if *person == ex.aelwyn && *amount > 0)
        ));
    }

    #[test]
    fn an_audit_turns_greed_into_the_letter_of_the_law() {
        let (mut w, ex) = example(1);
        w.step(&[Command::SetGovernance {
            settlement: ex.greyhollow,
            governance: Governance {
                stipend: true,
                audited: true,
            },
        }]);
        assert_eq!(w.temperament.get(ex.aelwyn), Some(&Temperament::Literal));
    }

    #[test]
    fn rules_cascade_from_the_lord() {
        let (w, ex) = example(1);
        let send = Rule::SendSurplus {
            to: ex.ashford,
            keep: 400,
        };
        assert_eq!(
            systems::effective_rules(&w, ex.wheatley),
            std::slice::from_ref(&send)
        );
        assert_eq!(
            systems::effective_rules(&w, ex.greyhollow),
            [Rule::NoFelling, send]
        );
    }

    #[test]
    fn surplus_reaches_the_lord() {
        let (mut w, ex) = example(1);
        let events = w.step(&[]);
        assert!(events.iter().any(|e| matches!(
            e,
            Event::Sent { from, to, .. } if *from == ex.wheatley && *to == ex.ashford
        )));
    }

    #[test]
    fn a_starving_village_wavers() {
        let (mut w, ex) = example(1);
        let mut wavered = false;
        for _ in 0..30 {
            wavered |= w.step(&[]).contains(&Event::Wavering {
                settlement: ex.greyhollow,
            });
        }
        assert!(wavered);
    }

    #[test]
    fn only_the_settlement_in_hand_simulates_its_people() {
        let (mut w, ex) = example(1);
        let before = w.needs.get(ex.godric).copied();
        w.step(&[]);
        assert_eq!(
            w.needs.get(ex.godric).copied(),
            before,
            "Wheatley runs in bulk"
        );
        assert_ne!(w.needs.get(ex.edda).copied(), before, "Ashford is in hand");
    }

    #[test]
    fn bad_commands_are_refused_and_change_nothing() {
        let (mut w, ex) = example(1);
        let before = w.clone();
        let bad = Command::Appoint {
            person: ex.ashford,
            settlement: ex.wheatley,
        };
        assert_eq!(w.apply(&bad), Err(CommandError::NotAPerson(ex.ashford)));
        assert_eq!(w, before);
    }

    #[test]
    fn despawn_removes_every_component_and_ids_are_not_reused() {
        let (mut w, ex) = example(1);
        w.despawn(ex.edda);
        assert!(!w.is_alive(ex.edda));
        assert!(w.needs.get(ex.edda).is_none() && w.names.get(ex.edda).is_none());
        assert!(w.spawn() > ex.aelwyn);
    }

    #[test]
    fn the_schedule_order_is_explicit() {
        let names: Vec<_> = systems::schedule().names().collect();
        assert_eq!(
            names,
            [
                "harvest",
                "eat",
                "needs",
                "temperament",
                "reports",
                "rules",
                "allegiance"
            ]
        );
    }
}
