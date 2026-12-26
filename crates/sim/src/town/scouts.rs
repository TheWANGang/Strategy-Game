//! Land that nobody has seen yet, and scouts to go and look at it. A game can start with the land
//! unknown but for what lies round the villages ([`County::hide_land`]); without that there is no
//! need for scouts, and none can be sent.
//!
//! Scouts are a small [`Band`] from a village: they walk as one does, only faster, live off what
//! they carry, and find their food when they rest. Back home they are two more of the village.
//!
//! How far anybody sees from a place depends on the lie of the land, which is unknown here: the
//! presentation says what is seen ([`County::see`]), by the numbers in [`super::balance::scouts`].

use serde::{Deserialize, Serialize};

pub use super::balance::scouts::*;
use super::band::{Band, BandEvent, FOOD, Leg, PARTS};
use super::county::County;
use super::{Good, Stock};
use crate::ecs::{Fnv, StateHash};

/// What has been seen of the land, as a grid of square cells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "Runs", try_from = "Runs")]
pub struct Known {
    width: u32,
    height: u32,
    cell_m: u32,
    seen: Vec<bool>,
}

/// The same as it is saved: how many cells in a row are unseen, then seen, then unseen, and so on.
#[derive(Serialize, Deserialize)]
struct Runs {
    width: u32,
    height: u32,
    cell_m: u32,
    cells: Vec<u32>,
}

impl From<Known> for Runs {
    fn from(k: Known) -> Self {
        let (mut runs, mut seen) = (vec![0], false);
        for cell in k.seen {
            if cell != seen {
                runs.push(0);
                seen = cell;
            }
            if let Some(n) = runs.last_mut() {
                *n += 1;
            }
        }
        Self {
            width: k.width,
            height: k.height,
            cell_m: k.cell_m,
            cells: runs,
        }
    }
}

impl TryFrom<Runs> for Known {
    type Error = &'static str;

    fn try_from(r: Runs) -> Result<Self, Self::Error> {
        let cells = u64::from(r.width) * u64::from(r.height);
        if r.cells.iter().map(|n| u64::from(*n)).sum::<u64>() != cells || r.cell_m == 0 {
            return Err("what is known of the land does not fit it");
        }
        let mut known = Self::nothing(r.width, r.height, r.cell_m);
        known.seen.clear();
        for (k, n) in r.cells.iter().enumerate() {
            let to = known.seen.len() + *n as usize;
            known.seen.resize(to, k % 2 == 1);
        }
        Ok(known)
    }
}

impl Known {
    /// Land of so many cells, of which nobody has seen anything.
    #[must_use]
    pub fn nothing(width: u32, height: u32, cell_m: u32) -> Self {
        Self {
            width,
            height,
            cell_m: cell_m.max(1),
            seen: vec![false; width as usize * height as usize],
        }
    }

    /// Cells across and down.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }

    /// Row by row, whether each cell has been seen.
    #[must_use]
    pub fn cells(&self) -> &[bool] {
        &self.seen
    }

    /// Whether the land at a place, in metres, has been seen. None is off the map.
    #[must_use]
    pub fn has_seen(&self, (x, y): (i32, i32)) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return false;
        };
        let (x, y) = (x / self.cell_m, y / self.cell_m);
        x < self.width
            && y < self.height
            && self.seen[y as usize * self.width as usize + x as usize]
    }

    /// Somebody at a place sees all that is within `radius_m`. Returns how many cells are new.
    pub fn see(&mut self, (x, y): (i32, i32), radius_m: u32) -> u32 {
        let (cell, r) = (i64::from(self.cell_m), i64::from(radius_m));
        let (x, y) = (i64::from(x), i64::from(y));
        let span = |at: i64, n: u32| {
            let last = i64::from(n) - 1;
            ((at - r) / cell).max(0)..=((at + r) / cell).min(last)
        };
        let mut new = 0;
        for cy in span(y, self.height) {
            for cx in span(x, self.width) {
                let (dx, dy) = (cx * cell + cell / 2 - x, cy * cell + cell / 2 - y);
                let at = usize::try_from(cy * i64::from(self.width) + cx).unwrap_or(usize::MAX);
                if let Some(seen) = self.seen.get_mut(at)
                    && dx * dx + dy * dy <= r * r
                    && !std::mem::replace(seen, true)
                {
                    new += 1;
                }
            }
        }
        new
    }
}

/// A party of scouts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scouts {
    /// No two parties that are out have the same number.
    pub id: u32,
    /// The village they are from, by its number.
    pub from: usize,
    /// Where they set out from.
    pub home: (i32, i32),
    /// They go home, and stay there.
    pub homeward: bool,
    party: Band,
}

impl Scouts {
    #[must_use]
    pub fn party(&self) -> &Band {
        &self.party
    }
}

/// What happened to a party of scouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoutNews {
    /// They are where they were sent.
    There { id: u32 },
    /// Their food ran out.
    Hungry { id: u32 },
    /// They are home, and live in this village again.
    Home { id: u32, town: usize },
}

/// Why no scouts can be sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoutError {
    /// All the land is known.
    NothingToFind,
    UnknownVillage,
    /// It is a neighbour's.
    NotYours,
    /// Enough of its people are out already.
    AlreadyOut,
    /// It takes this many people without a job, and somebody has to stay.
    TooFewIdle {
        needs: u32,
    },
    /// It takes this much to eat.
    TooLittleFood {
        needs: u32,
    },
}

impl County {
    /// Has the player know nothing of the land but what is `known`, from now on.
    pub fn hide_land(&mut self, known: Known) {
        self.known = Some(known);
    }

    /// What has been seen of the land, if it is not all known.
    #[must_use]
    pub fn known(&self) -> Option<&Known> {
        self.known.as_ref()
    }

    /// The player's people see the land round a place. Returns how many cells of it are new.
    pub fn see(&mut self, at: (i32, i32), radius_m: u32) -> u32 {
        self.known.as_mut().map_or(0, |k| k.see(at, radius_m))
    }

    /// The parties that are out.
    #[must_use]
    pub fn scouts(&self) -> &[Scouts] {
        &self.scouts
    }

    /// Whether a village can send scouts now.
    ///
    /// # Errors
    /// Returns what is in the way.
    pub fn can_send_scouts(&self, from: usize) -> Result<(), ScoutError> {
        if self.known.is_none() {
            return Err(ScoutError::NothingToFind);
        }
        let t = self.towns.get(from).ok_or(ScoutError::UnknownVillage)?;
        if !self.is_players(from) {
            return Err(ScoutError::NotYours);
        }
        if self.scouts.iter().filter(|s| s.from == from).count() >= PARTIES {
            return Err(ScoutError::AlreadyOut);
        }
        if t.idle() < SCOUTS || t.population() <= SCOUTS {
            return Err(ScoutError::TooFewIdle { needs: SCOUTS });
        }
        let needs = SCOUTS * LEAST_PROVISIONS_DAYS;
        if food(&t.stock()) < needs {
            return Err(ScoutError::TooLittleFood { needs });
        }
        Ok(())
    }

    /// Sends [`SCOUTS`] of the idle out of a village, with food for up to [`PROVISIONS_DAYS`]. They
    /// wait `at` a place there for their orders. Returns their number.
    ///
    /// # Errors
    /// As [`County::can_send_scouts`]; the state is then unchanged.
    pub fn send_scouts(&mut self, from: usize, at: (i32, i32)) -> Result<u32, ScoutError> {
        self.can_send_scouts(from)?;
        let t = &mut self.towns[from];
        let mut stock = Stock::default();
        let mut wants = SCOUTS * PROVISIONS_DAYS;
        for good in FOOD {
            let n = wants.min(t.stock().get(good));
            t.take_stock(good, n);
            stock.add(good, n);
            wants -= n;
        }
        t.idle_leave(SCOUTS);
        let party = Band::party(at, SCOUTS, stock, SCOUTS_PACE, t.tick);
        let out = |id: &u32| self.scouts.iter().any(|s| s.id == *id);
        let id = (1..=u32::MAX).find(|id| !out(id)).unwrap_or(0);
        self.scouts.push(Scouts {
            id,
            from,
            home: at,
            homeward: false,
            party,
        });
        Ok(id)
    }

    /// Sends a party along a way from where they are, in place of any other: `homeward` if they are
    /// to stay where it ends, which is then their village. An empty way has them stop.
    pub fn order_scouts(&mut self, id: u32, way: impl IntoIterator<Item = Leg>, homeward: bool) {
        if let Some(s) = self.scouts.iter_mut().find(|s| s.id == id) {
            s.homeward = homeward;
            s.party.go(way);
        }
    }

    /// A day of the scouts.
    pub(super) fn scouts_go_on(&mut self) -> Vec<ScoutNews> {
        let mut news = Vec::new();
        let mut home = Vec::new();
        for s in &mut self.scouts {
            let id = s.id;
            for e in (0..PARTS).flat_map(|_| s.party.step()).collect::<Vec<_>>() {
                match e {
                    BandEvent::Arrived if !s.homeward => news.push(ScoutNews::There { id }),
                    BandEvent::Hungry => news.push(ScoutNews::Hungry { id }),
                    // (They are too few for anybody to leave.)
                    BandEvent::Arrived | BandEvent::Left => {}
                }
            }
            if s.homeward && !s.party.is_walking() {
                home.push(id);
            }
        }
        for id in home {
            let Some(k) = self.scouts.iter().position(|s| s.id == id) else {
                continue;
            };
            let s = self.scouts.remove(k);
            // Their village may have left the player since.
            let town = if self.is_players(s.from) {
                s.from
            } else {
                self.seat()
            };
            self.towns[town].add_people(s.party.people());
            for g in Good::ALL {
                self.towns[town].add_stock(g, s.party.stock().get(g));
            }
            news.push(ScoutNews::Home { id, town });
        }
        news
    }
}

fn food(stock: &Stock) -> u32 {
    FOOD.iter().map(|g| stock.get(*g)).sum()
}

impl StateHash for Known {
    fn hash_into(&self, h: &mut Fnv) {
        for n in [self.width, self.height, self.cell_m] {
            h.write_u32(n);
        }
        for cells in self.seen.chunks(8) {
            h.write_u8(cells.iter().fold(0, |b, seen| b << 1 | u8::from(*seen)));
        }
    }
}

impl StateHash for Scouts {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u32(self.id);
        h.write_u64(self.from as u64);
        h.write_u32(self.home.0.cast_unsigned());
        h.write_u32(self.home.1.cast_unsigned());
        self.homeward.hash_into(h);
        self.party.hash_into(h);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Ground, Plot, PlotId, Town};
    use super::*;
    use crate::ecs::Permille;

    fn plots() -> Vec<Plot> {
        (0..20)
            .map(|k| Plot {
                id: PlotId(k),
                ground: if k < 14 {
                    Ground::Village
                } else {
                    Ground::Field
                },
                at: (k.cast_signed() * 30, 0),
                trees: Permille::new(800),
                within: None,
                spare_m2: 0,
            })
            .collect()
    }

    fn county() -> County {
        let mut c = County::new(Town::found(7, plots()));
        c.hide_land(Known::nothing(60, 40, 100));
        c
    }

    fn leg(x: i32, y: i32, effort: u32) -> Leg {
        Leg { to: (x, y), effort }
    }

    fn all_food(c: &County) -> u32 {
        food(&c.towns[0].stock())
    }

    #[test]
    fn what_is_seen_stays_known() {
        let mut k = Known::nothing(60, 40, 100);
        assert!(!k.has_seen((2_000, 2_000)));
        let new = k.see((2_000, 2_000), 500);
        assert!((70..90).contains(&new), "a disc of {new} cells");
        assert_eq!(k.see((2_000, 2_000), 500), 0);
        assert!(k.has_seen((2_000, 2_400)) && !k.has_seen((2_000, 2_600)));
        // At the edge, and off it.
        assert!(k.see((0, 0), 300) > 0 && k.see((-9_000, 90_000), 300) == 0);
        assert!(!k.has_seen((-1, 0)) && !k.has_seen((6_000, 0)));
    }

    #[test]
    fn what_is_known_can_be_saved() {
        let mut k = Known::nothing(60, 40, 100);
        k.see((0, 0), 700);
        k.see((3_000, 2_000), 900);
        let text = serde_json::to_string(&k).expect("it can be written");
        assert_eq!(
            serde_json::from_str::<Known>(&text).expect("it can be read"),
            k
        );
        assert!(text.len() < 400, "{}", text.len());
        let cut = text.replacen("\"width\":60", "\"width\":61", 1);
        assert!(serde_json::from_str::<Known>(&cut).is_err());
    }

    #[test]
    fn there_are_scouts_only_where_there_is_something_to_find() {
        let mut c = county();
        assert_eq!(c.can_send_scouts(0), Ok(()));
        assert_eq!(c.can_send_scouts(1), Err(ScoutError::UnknownVillage));
        c.known = None;
        assert_eq!(c.can_send_scouts(0), Err(ScoutError::NothingToFind));
        assert_eq!(c.see((0, 0), 500), 0);
    }

    #[test]
    fn scouts_leave_the_village_with_food_and_come_back_to_it() {
        let mut c = county();
        let (people, food) = (c.towns[0].population(), all_food(&c));
        let id = c.send_scouts(0, (1_000, 1_000)).expect("they can go");
        assert_eq!(c.can_send_scouts(0), Err(ScoutError::AlreadyOut));
        assert_eq!(c.towns[0].population(), people - SCOUTS);
        assert_eq!(all_food(&c), food - SCOUTS * PROVISIONS_DAYS);

        c.order_scouts(id, [leg(2_200, 1_000, 1_200)], false);
        assert_eq!(c.scouts_go_on(), []);
        assert_eq!(c.scouts()[0].party().at(), (1_600, 1_000));
        assert_eq!(c.scouts_go_on(), [ScoutNews::There { id }]);
        // They wait there, and find what they eat.
        assert_eq!(c.scouts_go_on(), []);
        c.order_scouts(id, [leg(1_000, 1_000, 1_200)], true);
        c.scouts_go_on();
        assert_eq!(c.scouts_go_on(), [ScoutNews::Home { id, town: 0 }]);
        assert!(c.scouts().is_empty());
        assert_eq!(c.towns[0].population(), people);
        let eaten = 4 * SCOUTS;
        assert_eq!(all_food(&c), food - eaten);
        assert_eq!(c.can_send_scouts(0), Ok(()));
    }

    #[test]
    fn scouts_called_back_before_they_have_gone_are_home_the_same_day() {
        let mut c = county();
        let id = c.send_scouts(0, (1_000, 1_000)).expect("they can go");
        c.order_scouts(id, [], true);
        assert_eq!(c.scouts_go_on(), [ScoutNews::Home { id, town: 0 }]);
    }

    #[test]
    fn the_scouts_of_a_village_that_left_go_to_the_capital() {
        let mut c = county();
        let other = c.towns[0].clone();
        c.towns.push(other);
        let id = c.send_scouts(1, (0, 0)).expect("they can go");
        let had = c.towns[0].population();
        c.set_neighbour(1, true);
        c.order_scouts(id, [], true);
        assert_eq!(c.scouts_go_on(), [ScoutNews::Home { id, town: 0 }]);
        assert_eq!(c.towns[0].population(), had + SCOUTS);
    }

    #[test]
    fn hungry_scouts_go_slower_but_nobody_is_lost() {
        let mut c = county();
        let id = c.send_scouts(0, (0, 0)).expect("they can go");
        c.order_scouts(id, [leg(1_000_000, 0, 1_000_000)], false);
        let news: Vec<_> = (0..100).flat_map(|_| c.scouts_go_on()).collect();
        assert_eq!(news, [ScoutNews::Hungry { id }]);
        assert_eq!(c.scouts()[0].party().people(), SCOUTS);
    }

    #[test]
    fn scouts_and_what_is_known_are_part_of_the_state() {
        let mut c = county();
        let mut hashes = vec![c.state_hash()];
        c.see((500, 500), 300);
        hashes.push(c.state_hash());
        let id = c.send_scouts(0, (0, 0)).expect("they can go");
        hashes.push(c.state_hash());
        c.order_scouts(id, [leg(100, 0, 100)], false);
        hashes.push(c.state_hash());
        hashes.dedup();
        assert_eq!(hashes.len(), 4);
        let text = serde_json::to_string(&c).expect("it can be written");
        assert_eq!(
            serde_json::from_str::<County>(&text).expect("it can be read"),
            c
        );
    }
}
