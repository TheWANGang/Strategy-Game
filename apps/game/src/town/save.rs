//! A game as it is kept from one visit to the next: all that the rules know (`County`),
//! where the villages and roads lie, and what the player has seen and chosen. What is only on the
//! screen is not kept. Before there is a village it is the band (`band::Kept`). The land is laid out anew from the world's recipe when it is opened.
//!
//! Builds come out several times a day, and each has to read what those before it wrote. So
//! everything goes by name, and a field added here needs `#[serde(default)]`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sim::ambition::{Ambition, Ambitions, Realm};
use sim::town::council::Matter;

use super::realm::{Moment, VERSION};
use super::turns::Playing;
use super::together::{Apart, With};
use super::*;
use crate::band;
use crate::cdlod::RoadPlan;
use crate::net::client::WorldSpec;

/// Raised only if saves change so much that older ones cannot be read any more.
const FORMAT: u32 = 1;

#[derive(Serialize, Deserialize)]
pub struct Save {
    format: u32,
    /// The build that wrote it.
    build: String,
    pub world: WorldSpec,
    /// It began with a band, on land without any villages.
    pub wild: bool,
    /// The game of the villages, or else the band that has not settled yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    game: Option<Game>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    band: Option<band::Kept>,
    /// Whom it is shared with, if anybody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<With>,
}

#[derive(Serialize, Deserialize)]
struct Game {
    county: County,
    villages: Vec<Place>,
    here: usize,
    /// Which way goods were sent last.
    #[serde(default)]
    send_to: usize,
    #[serde(default)]
    people_s: f64,
    #[serde(default)]
    speed: usize,
    labels: bool,
    log: Vec<Told>,
    tempo: String,
    playing: Option<Playing>,
    turns: u32,
    /// Where scouts are going, by their numbers.
    #[serde(default)]
    journeys: Vec<(u32, crate::journey::Journey)>,
    table: Option<Cards>,
    seen: Seen,
    /// Where settlers at sea are bound for.
    #[serde(default)]
    bound: Vec<voyages::Bound>,
    /// Since each of the others has gone.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    away: BTreeMap<String, Apart>,
}

#[derive(Serialize, Deserialize)]
struct Place {
    name: String,
    hearth: [f64; 2],
    /// The village it was founded from, and the road there. None for the first, and for one across
    /// the water.
    from: Option<(usize, RoadPlan)>,
    /// The player who has it, if it is another's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    whose: Option<together::Whose>,
}

#[derive(Serialize, Deserialize)]
struct Cards {
    game: Ambitions,
    realms: Vec<Realm>,
    picked: Vec<Ambition>,
    goes_on: bool,
}

/// What the player has been told of the realm, and put away.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Seen {
    rank: Rank,
    towns_away: Vec<usize>,
    matters_away: Vec<Matter>,
    crown: bool,
    regions: bool,
    moment: Option<Moment>,
    risen: Option<(String, Vec<usize>)>,
    lost: Option<sim::town::region::Calling>,
    leader: Option<String>,
}

/// One village of a save, for the renderer to lay out again.
pub struct Laid {
    pub hearth: DVec2,
    /// The village its road comes from, by number, and that road.
    pub from: Option<(usize, RoadPlan)>,
}

impl Save {
    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads one, or says why it cannot be.
    pub fn read(text: &str) -> Result<Self, String> {
        /// What every save has, whatever else is in it.
        #[derive(Deserialize)]
        struct Any {
            format: u32,
            build: String,
        }
        let any: Any = serde_json::from_str(text).map_err(|_| "It is damaged".to_string())?;
        if any.format > FORMAT {
            return Err(format!("It is from a newer version, {}", any.build));
        }
        let save: Self = serde_json::from_str(text).map_err(|e| format!("Version {} wrote it, and this one cannot read it ({e})", any.build))?;
        save.check().map_err(|e| format!("It is damaged: {e}"))?;
        Ok(save)
    }

    /// Whether all that goes by number is there.
    fn check(&self) -> Result<(), &'static str> {
        let g = match (&self.game, &self.band) {
            (Some(g), None) => g,
            (None, Some(_)) => return Ok(()),
            _ => return Err("it is not one game"),
        };
        let n = g.villages.len();
        if n == 0 || n != g.county.towns.len() {
            return Err("its villages do not add up");
        }
        // All but the first came from one before them, or lie across the water. Others may have been
        // founded from there since.
        let overseas = |k: usize| (0..k).all(|o| g.county.road(o, k).is_none());
        if g.villages.iter().enumerate().any(|(k, v)| v.from.as_ref().map_or(k > 0 && !overseas(k), |f| f.0 >= k)) {
            return Err("a road goes nowhere");
        }
        if g.county.voyages().len() != g.bound.len() || g.county.voyages().iter().any(|v| v.from >= n) {
            return Err("settlers are lost at sea");
        }
        Ok(())
    }

    pub fn villages(&self) -> Vec<Laid> {
        let lies = |p: &Place| Laid { hearth: DVec2::from_array(p.hearth), from: p.from.clone() };
        self.game.iter().flat_map(|g| &g.villages).map(lies).collect()
    }

    pub fn day(&self) -> u64 {
        match (&self.game, &self.band) {
            (Some(g), _) => g.county.towns[0].tick,
            (None, band) => band.as_ref().map_or(0, band::Kept::day),
        }
    }

    /// The game in a line.
    pub fn says(&self) -> String {
        let Some(g) = &self.game else { return format!("a band, {}", time_of_year(self.day()).to_lowercase()) };
        let c = &g.county;
        let ours = (0..c.towns.len()).filter(|k| c.is_players(*k)).count();
        let what = if ours == 1 { g.villages[0].name.clone() } else { format!("{} and {}", g.villages[c.seat().min(g.villages.len() - 1)].name, ledger::many(ours as u32 - 1, "other town", "other towns")) };
        format!("{what}, {}", time_of_year(self.day()).to_lowercase())
    }
}

impl Save {
    /// The game before there is a village.
    pub fn of_band(world: WorldSpec, band: band::Kept) -> Self {
        Self { format: FORMAT, build: VERSION.into(), world, wild: true, game: None, band: Some(band), with: None }
    }

    /// The band, if it has not settled yet.
    pub fn band(&self) -> Option<&band::Kept> {
        self.band.as_ref()
    }
}

impl TownPlay {
    /// `road` tells how the road to a settlement was laid.
    pub fn save(&self, world: WorldSpec, wild: bool, road: impl Fn(usize) -> Option<RoadPlan>) -> Save {
        let place = |v: &Village| Place {
            name: v.name.clone(),
            hearth: v.hearth.to_array(),
            from: v.from.as_ref().map(|(from, points)| (*from, road(v.settlement).unwrap_or_else(|| RoadPlan::along(points)))),
            whose: v.whose.clone(),
        };
        let cards = |t: &ambitions::Table| Cards { game: t.game.clone(), realms: t.realms.clone(), picked: t.picked.clone(), goes_on: t.goes_on };
        let game = Game {
            county: self.county.clone(),
            villages: self.villages.iter().map(place).collect(),
            here: self.here,
            send_to: self.send_to,
            people_s: self.people_s,
            speed: self.speed,
            labels: self.labels,
            log: self.log.clone(),
            tempo: self.turns.tempo.name().into(),
            playing: self.turns.playing.clone(),
            turns: self.turns.ended,
            journeys: self.journeys(),
            table: self.table.as_ref().map(cards),
            bound: self.bound.clone(),
            away: self.apart.clone(),
            seen: Seen {
                rank: self.rank,
                towns_away: self.heard.away.clone(),
                matters_away: self.court.away.clone(),
                crown: self.court.crown_told,
                regions: self.court.regions_told,
                moment: self.court.moment,
                risen: self.court.risen.clone(),
                lost: self.court.lost,
                leader: self.court.leader.clone(),
            },
        };
        Save { format: FORMAT, build: VERSION.into(), world, wild, game: Some(game), band: None, with: None }
    }

    /// Goes on with a saved game, paused, on its villages as the renderer has laid them out again.
    /// None if there are no villages in it yet.
    pub fn go_on_with(save: Save, laid: Vec<(PlayedVillage, Vec<DVec2>, Climate)>, trees: impl Fn(DVec2) -> f64) -> Option<Self> {
        let Game { mut county, villages, here, send_to, people_s, speed, labels, log, tempo, playing, turns, journeys, table, seen, bound, away } = save.game?;
        let mut moved = Vec::new();
        let mut out: Vec<Village> = Vec::new();
        for (k, ((mut laid, road, climate), was)) in laid.into_iter().zip(villages).enumerate() {
            let plots = plots_of(&laid, &trees);
            if !lies_the_same(&county.towns[k], &plots) {
                moved.push((k, county.towns[k].move_onto(plots)));
            }
            county.towns[k].set_waters(waters_of(&laid));
            // Those by water as the land lies now; those that the rules know already stay.
            let by_number = |(settlement, line): (usize, Vec<DVec2>)| Some((out.iter().position(|o: &Village| o.settlement == settlement)?, line));
            let lanes: Vec<_> = std::mem::take(&mut laid.lanes).into_iter().filter_map(by_number).collect();
            for (to, line) in &lanes {
                county.add_lane(*to, k, length_m(line));
            }
            let from = was.from.map(|(from, _)| (from, road));
            out.push(Village { lanes, whose: was.whose, name: was.name, climate, dress: climate.into(), ..Village::new(k, laid, from) });
        }
        // It is played alone until the others are back.
        for k in 0..out.len() {
            county.take_back(k);
        }
        let first = out.remove(0);
        let mut play = Self::on(county, first);
        play.villages.extend(out);
        let n = play.villages.len();
        // Whoever was there till the end is gone from now on.
        play.apart = away;
        let whose: Vec<String> = play.villages.iter().filter_map(|v| Some(v.whose.as_ref()?.who.clone())).filter(|w| !w.is_empty()).collect();
        for who in whose {
            let today = play.today();
            play.apart.entry(who).or_insert_with(|| Apart::since(today));
        }
        (play.here, play.send_to) = (here.min(n - 1), send_to.min(n - 1));
        (play.people_s, play.labels, play.log) = (people_s, labels, log);
        play.turns.tempo = Tempo::named(&tempo).unwrap_or_default();
        play.turns.playing = playing;
        play.turns.ended = turns;
        play.bound = bound;
        play.speed = speed.min(play.speeds().len() - 1);
        play.go_on_scouting(journeys);
        play.table = table.map(|t| ambitions::Table::again(t.game, t.realms, t.picked, t.goes_on));
        play.rank = seen.rank;
        play.heard.away = seen.towns_away;
        play.court.away = seen.matters_away;
        (play.court.crown_told, play.court.regions_told) = (seen.crown, seen.regions);
        (play.court.moment, play.court.risen, play.court.lost, play.court.leader) = (seen.moment, seen.risen, seen.lost, seen.leader);
        for (k, lost) in moved {
            let gone = if lost == 0 { String::new() } else { format!(", and {} found no room", ledger::many(lost, "building", "buildings")) };
            play.write(k, format!("The land is laid out anew in this version{gone}"), if lost == 0 { Tone::Plain } else { Tone::Poor });
        }
        Some(play)
    }
}

/// Whether the plots are those that the town was built on.
fn lies_the_same(t: &Town, plots: &[sim::town::Plot]) -> bool {
    let near = |a: &sim::town::Plot, b: &sim::town::Plot| a.id == b.id && a.ground == b.ground && a.within == b.within && a.is_near(b, 3);
    t.plots.len() == plots.len() && t.plots.iter().zip(plots).all(|((_, a), b)| near(a, b))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::tests::{play_kingdom_with_roads, villages};
    use super::*;

    /// Games as builds wrote them, by the day. Do not write them anew to make a test pass: players
    /// have saves like them.
    const OLD: &str = include_str!("save/2026-12-25.json");

    pub(crate) fn world() -> WorldSpec {
        WorldSpec { preset: "continents".into(), seed: 42, size: 1, players: 4, shape: crate::world::Shape::default() }
    }

    pub(crate) fn saved(p: &TownPlay) -> Save {
        p.save(world(), false, |_| None)
    }

    /// A game that has lasted so many days.
    pub(crate) fn a_save(day: u64) -> Save {
        let mut p = TownPlay::new(1, villages().0, Resources::default(), |_| 1.0);
        p.county.towns[0].tick = day;
        saved(&p)
    }

    /// Opens a save on villages with those plots.
    pub(crate) fn open(save: Save, sites: impl Fn(usize) -> Vec<Site>) -> TownPlay {
        let laid = |(k, v): (usize, Laid)| (PlayedVillage { settlement: 20 + k, hearth: v.hearth, parcel: None, sites: sites(k), grounds: Vec::new(), lanes: if k == 1 { vec![(20, vec![DVec2::ZERO, DVec2::X * 900.0])] } else { Vec::new() } }, vec![DVec2::ZERO, v.hearth], Climate::default());
        let laid = save.villages().into_iter().enumerate().map(laid).collect();
        TownPlay::go_on_with(save, laid, |_| 1.0).unwrap()
    }

    #[test]
    fn a_game_comes_back_as_it_was() {
        let mut p = play_kingdom_with_roads();
        p.deal_ambitions(5);
        p.labels = false;
        let text = saved(&p).text();
        let mut again = open(Save::read(&text).unwrap(), |_| villages().0.sites);
        // A way by water is found on land that is laid out by a newer version.
        assert_eq!(again.villages[1].lanes.len(), 1);
        assert_eq!(again.county.lane(0, 1).map(|l| l.metres), Some(900));
        assert!(again.paused && again.county.towns == p.county.towns);
        p.county.add_lane(0, 1, 900);
        assert_eq!(again.county, p.county);
        assert_eq!(again.log.len(), p.log.len(), "nothing had to be moved");
        assert_eq!(again.villages.iter().map(|v| &v.name).collect::<Vec<_>>(), p.villages.iter().map(|v| &v.name).collect::<Vec<_>>());
        assert!(!again.changes().is_empty() && !again.new_folk().is_empty(), "the renderer is told of all there is");
        // All of it but the roads, which were made up here.
        let whole = |p: &TownPlay| {
            let mut s = serde_json::to_value(saved(p)).unwrap();
            for v in s["game"]["villages"].as_array_mut().unwrap() {
                v["from"].take();
            }
            s
        };
        assert_eq!(whole(&again), whole(&p));
    }

    #[test]
    fn a_village_across_the_water_comes_back() {
        let mut p = TownPlay::new(1, villages().0, Resources::default(), |_| 1.0);
        let mut far = villages().1;
        far.lanes = vec![(p.villages[0].settlement, vec![DVec2::ZERO, DVec2::X * 900.0])];
        p.add_overseas(1, far, Resources::default(), |_| 1.0);
        let again = open(Save::read(&saved(&p).text()).unwrap(), |_| villages().0.sites);
        assert!(again.villages[1].from.is_none() && !again.county.is_players(1));
        assert_eq!(again.county.lane(0, 1).map(|l| l.metres), Some(900));
        assert_eq!(again.county.merchants(), p.county.merchants());
        // One that should have a road and has none is still told apart.
        let mut p = play_kingdom_with_roads();
        p.villages[1].from = None;
        assert!(Save::read(&saved(&p).text()).is_err());
    }

    #[test]
    fn a_turn_goes_on_where_it_was() {
        let mut p = play_kingdom_with_roads();
        p.set_tempo(Tempo::Turns(4));
        p.court.moment = None;
        p.go_on(0);
        p.advance(DAY_S);
        let day = p.today();
        let mut again = open(Save::read(&saved(&p).text()).unwrap(), |_| villages().0.sites);
        assert_eq!(again.today(), day);
        assert!(again.turns.playing.is_some() && again.is_by_turns());
        again.advance(DAY_S * 3.0);
        assert_eq!(again.today(), day, "it waits for the player");
        again.pause_or_go_on();
        again.advance(DAY_S);
        assert!(again.today() > day);
    }

    /// If this fails, something was added without `#[serde(default)]`, or renamed without
    /// `#[serde(alias = "...")]`.
    #[test]
    fn an_old_save_can_be_opened() {
        let mut p = open(Save::read(OLD).unwrap(), |_| villages().0.sites);
        assert_eq!(p.county.rank(), Rank::Kingdom);
        assert!(p.villages.len() > 5 && !p.log.is_empty() && p.table.is_some());
        p.court.moment = None;
        p.go_on(0);
        (0..20).for_each(|_| p.advance(REAL_DAY_S));
        assert!(Save::read(&saved(&p).text()).is_ok());
    }

    /// Writes one to be kept: `cargo test --profile fast writes_a_game -- --ignored`.
    #[test]
    #[ignore = "writes a file"]
    fn writes_a_game() {
        let mut p = play_kingdom_with_roads();
        p.deal_ambitions(5);
        let to = std::env::temp_dir().join("game.json");
        std::fs::write(&to, saved(&p).text()).unwrap();
        println!("{}", to.display());
    }

    #[test]
    fn a_town_moves_when_its_land_is_laid_out_anew() {
        let other = |_| {
            let mut sites = villages().0.sites;
            sites.reverse();
            for s in &mut sites {
                s.parcel += 30;
                s.middle += DVec2::splat(6.0);
            }
            sites
        };
        let p = play_kingdom_with_roads();
        let stands = |p: &TownPlay| p.county.towns.iter().map(|t| t.buildings.len()).collect::<Vec<_>>();
        let mut again = open(Save::read(&saved(&p).text()).unwrap(), other);
        assert_eq!(stands(&again), stands(&p));
        assert!(again.log.last().unwrap().text.contains("laid out anew"));
        assert!(!again.changes().is_empty());
        (again.court.moment, again.paused) = (None, false);
        (0..10).for_each(|_| again.advance(REAL_DAY_S));
    }

    #[test]
    fn what_is_no_save_says_so() {
        assert!(Save::read("").is_err() && Save::read("{}").is_err());
        let text = saved(&play_kingdom_with_roads()).text();
        assert!(Save::read(&text[..text.len() / 2]).is_err());
        let mut save: serde_json::Value = serde_json::from_str(&text).unwrap();
        save["game"]["villages"].as_array_mut().unwrap().pop();
        assert!(Save::read(&save.to_string()).is_err_and(|e| e.contains("damaged")));
    }
}
