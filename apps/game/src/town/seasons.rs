//! What the player is told of the seasons: what each changes, and whether the stores will do until
//! the winter is over. The rules are in `sim::town::season`.

use sim::town::YEAR_DAYS;
use sim::town::season::Season;

use super::ledger::{Note, many};
use super::*;
use crate::style::Icon;

/// What a season changes, for the clock.
pub(super) const fn says(s: Season) -> &'static str {
    match s {
        Season::Spring => "Fields give what they do on average, and homes burn 1 wood a day",
        Season::Summer => "Homes burn half the wood they do in spring. Put some by: in winter they burn twice as much",
        Season::Autumn => "Harvest: fields give half as much again. In winter they give half, and homes burn four times the wood",
        Season::Winter => "Homes burn twice the wood they do in spring, and fields give half",
    }
}

/// How many days there are until the next winter is over, or this one.
const fn until_spring(day: u64) -> u32 {
    (YEAR_DAYS - day % YEAR_DAYS) as u32
}

impl TownPlay {
    /// That a town's food or firewood runs out before the winter is over, said from autumn on.
    pub(super) fn winter_note(&self, town: usize) -> Option<Note> {
        let t = &self.county.towns[town];
        let season = t.season();
        // Those who gather their own need no stores.
        if season < Season::Autumn || t.draws() == 0 {
            return None;
        }
        let left = until_spring(self.today());
        let runs_out = |goods: &[Good]| t.lasts(goods, left);
        let (what, icon, days) = match (runs_out(&[Good::Wood]), runs_out(&Good::FOOD)) {
            (Some(wood), food) if food.is_none_or(|f| wood <= f) => ("Firewood", Icon::Warmth, wood),
            (_, Some(food)) => ("Food", Icon::Food, food),
            _ => return None,
        };
        let when = match days {
            0 => "today".into(),
            n => format!("in {}", many(n, "day", "days")),
        };
        let tone = if season == Season::Winter { Tone::Poor } else { Tone::Fair };
        let hint = format!("Spring is {} away. Have more made or brought, or let people gather their own", many(left, "day", "days"));
        Some(Note { tone, icon, text: format!("{what} runs out {when}, before the winter is over"), hint })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_winter_ends_with_the_year() {
        assert_eq!(until_spring(0), YEAR_DAYS as u32);
        assert_eq!(until_spring(YEAR_DAYS - 1), 1);
        assert_eq!(until_spring(3 * YEAR_DAYS + 3 * SEASON_DAYS), SEASON_DAYS as u32);
    }
}
