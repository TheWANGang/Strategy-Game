//! Settlers who go by sea (`sim::town::voyage`): the shores the player can send them to while a place
//! for a new village is being chosen, where they are bound for, and the village they found there. The
//! land is laid out for them only when they come ashore.

use serde::{Deserialize, Serialize};
use sim::town::voyage::days_at_sea;

use super::ledger::many;
use super::*;
use crate::cdlod::Passage;

/// Where some settlers are bound for, in the order of `County::voyages`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Bound {
    /// Where the hearth of their village will be.
    hearth: [f64; 2],
    /// Where they land, and which way a dock there would go.
    at: [f64; 2],
    yaw: f64,
}

/// How long it takes and how far it is, for the label of a place.
pub(super) fn sails(p: &Passage) -> String {
    let days = BOAT_DAYS + days_at_sea(p.metres as u32);
    format!("{:.1} km by boat, there in {}\nThe boat takes {BOAT_WOOD} wood", p.metres / 1000.0, many(days, "day", "days"))
}

/// So many good shores are pointed out, so far apart (m).
const SHORES: usize = 4;
const SHORES_APART_M: f64 = 1_500.0;

impl TownPlay {
    /// Shores across the water that may be good for a village, the best first. Only those that have
    /// been seen are pointed out.
    pub fn look_across(&mut self, mut likely: Vec<DVec2>) {
        likely.retain(|at| self.knows(*at));
        self.search.across.clear();
        self.search.likely = likely;
        self.search.likely.reverse();
    }

    /// One of them to be looked at, and the dock to sail from.
    pub fn next_shore(&self) -> Option<((usize, usize), DVec2)> {
        Some((self.port()?, *self.search.likely.last()?))
    }

    /// Where the village would be there and how far that is by boat (m), if there can be one.
    pub fn shore_tried(&mut self, found: Option<(DVec2, f64)>) {
        let s = &mut self.search;
        s.likely.pop();
        s.across.extend(found);
        let near = |at: &DVec2| s.across.iter().any(|a| a.0.distance(*at) < SHORES_APART_M);
        s.likely.retain(|at| s.across.len() < SHORES && !near(at));
    }

    /// The dock that settlers would sail from: the settlement, and the parcel of its dock.
    pub fn port(&self) -> Option<(usize, usize)> {
        let dock = self.town().harbour().filter(|_| self.is_ours())?;
        Some((self.villages[self.here].settlement, dock.0 as usize))
    }

    /// A boat can get to the village tried, and no road.
    pub fn passage_tried(&mut self, p: Passage) {
        if let Some(s) = self.search.trial.as_mut().and_then(|t| t.spot.as_mut()) {
            s.place.passage = Some(p);
        }
        self.settle_on_trial();
    }

    /// Sends settlers off to the village tried.
    pub(super) fn embark(&mut self, seed: u64, hearth: DVec2, p: Passage) {
        let from = self.here;
        if let Err(why) = self.county.embark(from, seed, p.metres as u32) {
            self.refusal = Some(cannot_found(why));
            return;
        }
        self.bound.push(Bound { hearth: hearth.to_array(), at: p.at.to_array(), yaw: p.yaw });
        let sea = many(days_at_sea(p.metres as u32), "day", "days");
        self.write(from, format!("{FIRST_PEOPLE} settlers build a boat, for a shore {:.1} km away. They sail in {BOAT_DAYS} days and are at sea for {sea}", p.metres / 1000.0), Tone::Good);
        self.put_tool_away();
        // To see them off.
        let dock = self.town().harbour().and_then(|d| self.plots().iter().find(|p| p.id() == d)).map(|p| p.site.middle);
        self.go_to_place(dock.unwrap_or(self.home()));
    }

    /// Where settlers at sea are bound for, so that nobody else settles there.
    pub fn claims(&self) -> Vec<DVec2> {
        self.bound.iter().map(|b| DVec2::from_array(b.hearth)).collect()
    }

    /// Where a village is to be laid out now, as settlers have come ashore. Answer with `landed`.
    pub fn comes_ashore(&self) -> Option<DVec2> {
        self.bound.get(self.county.lands()?).map(|b| DVec2::from_array(b.hearth))
    }

    /// Their village as it was laid out, or none if there is no room for it after all.
    pub fn landed(&mut self, seed: u64, v: Option<PlayedVillage>, has: Resources, climate: Climate, trees: impl Fn(DVec2) -> f64) {
        let Some(voyage) = self.county.lands().filter(|k| *k < self.bound.len()) else { return };
        let from = self.county.voyages()[voyage].from;
        self.bound.remove(voyage);
        let Some(v) = v else {
            self.county.turn_back(voyage);
            self.write(from, "The settlers found no land to live on, and have come home".into(), Tone::Poor);
            return;
        };
        let number = self.villages.len();
        let seed = seed.wrapping_add(number as u64);
        if self.county.land(voyage, seed, plots_of(&v, trees), has).is_none() {
            return;
        }
        self.county.towns[number].set_waters(waters_of(&v));
        self.add_village(v, None);
        self.set_climate(climate);
        self.settle_in(number);
        let name = &self.villages[from].name;
        let text = format!("Settlers from {name} have landed and founded {}. They are cut off until they have a dock: then their boat sails to {name} and back", self.villages[number].name);
        self.write(number, text, Tone::Good);
    }

    /// The boats of settlers: at the dock on the day they load, and then at sea.
    pub(super) fn settlers_boats(&self) -> Vec<Ferry> {
        let now = f64::from(self.owed.clamp(0.0, 1.0));
        let of = |(v, b): (&sim::town::voyage::Voyage, &Bound)| {
            if v.builds > BOAT_LOADS_DAYS {
                return None;
            }
            let gone = (v.builds == 0).then(|| (((f64::from(v.of - v.left) + now) / f64::from(v.of.max(1))).min(1.0), v.of));
            let aboard = format!("{} settlers, {}", v.people(), many(v.days(), "day", "days"));
            let boat = Voyage { from: 0, gone, aboard: Some(aboard), settlers: v.people() };
            Some(Ferry { docks: [self.mooring(v.from)?, Mooring::Shore(DVec2::from_array(b.at), b.yaw)], boats: vec![boat] })
        };
        self.county.voyages().iter().zip(&self.bound).filter_map(of).collect()
    }

    /// Where the boats of a village lie: at its dock, or on the shore where the first would be.
    pub(super) fn mooring(&self, village: usize) -> Option<Mooring> {
        let v = &self.villages[village];
        let dock = self.county.towns[village].harbour().map(|d| d.0 as usize);
        let shore = || v.plots.iter().find(|p| p.site.kind == SiteKind::Shore).map(|p| p.site.parcel);
        Some(Mooring::Dock(v.settlement, dock.or_else(shore)?))
    }

    /// Marks where settlers are bound for.
    pub(super) fn bound_mark(&self, painter: &egui::Painter, pen: Pen, to_screen: impl Fn(DVec2) -> egui::Pos2) {
        for (v, b) in self.county.voyages().iter().zip(&self.bound) {
            let name = &self.villages[v.from].name;
            let text = format!("Settlers from {name}, in {}", many(v.days(), "day", "days"));
            label(painter, pen, to_screen(DVec2::from_array(b.hearth)), text, Tone::Good);
        }
    }

    /// How settlers go where no road does, for the card of the order.
    pub(super) fn by_sea_hint(&self) -> &'static str {
        if self.port().is_some() { " Shores across the water are marked too: settlers go there by boat" } else { "" }
    }
}

#[cfg(test)]
mod tests {
    use super::super::save::tests::saved;
    use super::super::save::Save;
    use super::super::tests::{a_spot, play_port, villages};
    use super::*;

    const SHORE: DVec2 = DVec2::new(5_000.0, 0.0);
    const PASSAGE: Passage = Passage { metres: 3_000.0, at: DVec2::new(4_900.0, 0.0), yaw: 3.0 };

    /// Settlers have been sent to `SHORE`.
    fn sent() -> TownPlay {
        let mut p = play_port();
        p.tool = Some(Tool::Found);
        p.look_in(vec![], vec![(SHORE, Lies::Well)]);
        for _ in 0..=RESTS {
            p.point_at(Some(SHORE));
        }
        assert_eq!(p.wants_trial(), Some(SHORE));
        let mut spot = a_spot(SHORE, Resources::default());
        spot.place.road_m = None;
        p.tried(SHORE, Some(spot), None);
        assert!(p.wants_road().is_some());
        p.click();
        assert!(p.county.voyages().is_empty(), "it is not known yet how they would get there");
        p.passage_tried(PASSAGE);
        p
    }

    fn come_ashore(p: &mut TownPlay) {
        for _ in 0..40 {
            if p.comes_ashore().is_some() {
                return;
            }
            p.county.step();
        }
        panic!("lost at sea");
    }

    #[test]
    fn settlers_are_sent_over_the_water_and_found_a_village_there() {
        let mut p = sent();
        assert_eq!((p.refusal.clone(), p.tool, p.wants_road()), (None, None, None));
        assert_eq!((p.county.voyages().len(), p.claims(), p.chosen_place()), (1, vec![SHORE], None));
        assert!(p.settlers_boats().is_empty(), "the boat is still being built");
        while p.county.voyages()[0].builds > 0 {
            p.county.step();
        }
        let out = p.settlers_boats();
        assert_eq!(out[0].docks[1], Mooring::Shore(PASSAGE.at, PASSAGE.yaw));
        assert!(out[0].boats[0].aboard.as_ref().is_some_and(|a| a.starts_with("8 settlers, 5 days")), "{out:?}");
        come_ashore(&mut p);
        assert_eq!(p.settlers_boats()[0].boats[0].gone.map(|g| g.0), Some(1.0));
        let mut v = villages().1;
        v.lanes = vec![(p.villages[0].settlement, vec![DVec2::ZERO, DVec2::X * 3_100.0])];
        p.landed(1, Some(v), Resources::default(), Climate::default(), |_| 1.0);
        assert_eq!((p.villages.len(), p.comes_ashore(), p.claims().len(), p.here), (2, None, 0, 0));
        assert!(p.county.is_players(1) && p.settlers_boats().is_empty());
        assert_eq!(p.county.lane(0, 1).map(|l| (l.metres, l.boats)), Some((3_000, 1)), "one lane, with their boat");
        assert!(p.log.last().is_some_and(|l| l.text.contains("have landed") && l.village == Some(1)));
        // Saved and opened again they are still there.
        assert!(Save::read(&saved(&p).text()).is_ok());
    }

    #[test]
    fn a_few_good_shores_are_pointed_out() {
        let mut p = play_port();
        p.tool = Some(Tool::Found);
        p.look_in(vec![], vec![]);
        let at = |k: f64| DVec2::new(4_000.0 + 1_000.0 * k, 0.0);
        p.look_across((0..9).map(|k| at(f64::from(k))).collect());
        let dock = p.port().expect("a dock");
        assert_eq!(p.next_shore(), Some((dock, at(0.0))), "the best first");
        p.shore_tried(None);
        let mut looked = Vec::new();
        while let Some((_, at)) = p.next_shore() {
            looked.push(at);
            p.shore_tried(Some((at, 3_000.0)));
        }
        assert_eq!(looked, [1.0, 3.0, 5.0, 7.0].map(at), "none beside another, and no more than a few");
        assert_eq!(p.search.across.len(), SHORES);
        p.put_tool_away();
        assert!(p.search.across.is_empty());
    }

    #[test]
    fn a_voyage_is_kept_in_a_save() {
        let mut p = sent();
        p.county.step();
        let save = Save::read(&saved(&p).text()).expect("it opens");
        let sites = |_| {
            let mut all = villages().0.sites;
            all[5].kind = SiteKind::Shore;
            all
        };
        let again = super::super::save::tests::open(save, sites);
        assert_eq!((again.bound.clone(), again.county.state_hash()), (p.bound.clone(), p.county.state_hash()));
        p.bound.clear();
        assert!(Save::read(&saved(&p).text()).is_err(), "nobody knows where they are bound for");
    }

    #[test]
    fn they_come_home_if_the_land_is_gone() {
        let mut p = sent();
        let left = p.town().population();
        come_ashore(&mut p);
        p.landed(1, None, Resources::default(), Climate::default(), |_| 1.0);
        assert_eq!((p.villages.len(), p.claims().len(), p.county.voyages().len()), (1, 0, 0));
        assert!(p.town().population() > left);
    }

    #[test]
    fn they_go_to_shores_that_have_been_seen_and_see_the_land_where_they_come_ashore() {
        let mut p = play_port();
        p.look_across(vec![SHORE]);
        assert!(p.next_shore().is_some(), "all is known");
        p.hide_land(sim::town::scouts::Known::nothing(100, 100, 100));
        p.look_across(vec![SHORE]);
        assert!(p.next_shore().is_none());

        let mut p = sent();
        p.hide_land(sim::town::scouts::Known::nothing(100, 100, 100));
        let inland = SHORE + DVec2::new(0.0, 1_000.0);
        assert!(!p.knows(inland));
        come_ashore(&mut p);
        let v = PlayedVillage { hearth: SHORE, ..villages().0 };
        p.landed(1, Some(v), Resources::default(), Climate::default(), |_| 1.0);
        assert!(p.villages.len() == 2 && p.knows(inland));
    }
}
