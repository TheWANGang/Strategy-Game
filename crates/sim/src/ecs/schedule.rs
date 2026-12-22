use std::fmt;

/// A system: one rule, run over the whole world once a tick. It may change the world and
/// report what happened as events `E` for the presentation to show.
pub type SystemFn<W, E> = fn(&mut W, &mut Vec<E>);

/// Systems in the order they run. The order is part of the rules: changing it changes the
/// game, so it is written out in one place rather than discovered at run time.
pub struct Schedule<W, E> {
    systems: Vec<(&'static str, SystemFn<W, E>)>,
}

impl<W, E> Default for Schedule<W, E> {
    fn default() -> Self {
        Self {
            systems: Vec::new(),
        }
    }
}

impl<W, E> fmt::Debug for Schedule<W, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.names()).finish()
    }
}

impl<W, E> Schedule<W, E> {
    /// Add a system after those already added.
    #[must_use]
    pub fn then(mut self, name: &'static str, system: SystemFn<W, E>) -> Self {
        self.systems.push((name, system));
        self
    }

    /// System names in run order.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.systems.iter().map(|(n, _)| *n)
    }

    /// Run every system once, in order.
    pub fn run(&self, world: &mut W, events: &mut Vec<E>) {
        for (_, system) in &self.systems {
            system(world, events);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_in_the_order_written() {
        let s: Schedule<Vec<u8>, ()> = Schedule::default()
            .then("one", |w: &mut Vec<u8>, _| w.push(1))
            .then("two", |w: &mut Vec<u8>, _| w.push(2));
        let mut w = Vec::new();
        s.run(&mut w, &mut Vec::new());
        assert_eq!(w, [1, 2]);
        assert_eq!(s.names().collect::<Vec<_>>(), ["one", "two"]);
    }
}
