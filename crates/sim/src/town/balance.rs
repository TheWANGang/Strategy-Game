//! The numbers of the town rules, all in one place so that they are easy to change. All of them are
//! first guesses. How long a turn is and how fast days go by is up to the presentation
//! (`town/turns.rs` in `apps/game`).
//!
//! Each part is used by the module of the same name, which also exports what is public of it.

#![allow(clippy::wildcard_imports)]

use self::town::{BEDS, FIRST_PEOPLE, FIRST_STOCK, KEPT_DAYS, YEAR_DAYS};
use super::components::{BuildingKind, Good, Stock};
use super::market::COIN;
use crate::ecs::Permille;

/// What a building takes and gives.
pub(super) struct Numbers {
    /// Days of one builder's work it takes to put up.
    pub labour: u32,
    /// Paid when it is started.
    pub wood: u32,
    pub stone: u32,
    /// How many it takes to run it fully.
    pub staff: u32,
    /// What it makes in a day, fully staffed on the best ground. A person eats one of each kind
    /// of food they have, and a home burns one wood, but for the [`season`]. A blacksmith's tools do for ten farms, and the
    /// iron of a mine keeps two blacksmiths going.
    pub output: u32,
}

pub(super) const fn building(kind: BuildingKind) -> Numbers {
    const fn n(labour: u32, wood: u32, stone: u32, staff: u32, output: u32) -> Numbers {
        Numbers {
            labour,
            wood,
            stone,
            staff,
            output,
        }
    }
    use BuildingKind as B;
    // A row for each building, also where two are alike.
    #[allow(clippy::match_same_arms)]
    #[rustfmt::skip]
    let numbers = match kind {
        //                      labour wood stone staff output
        B::House =>           n( 24,   0,  0,  0,  0),
        B::Farm =>            n( 20,  10,  0,  4, 18),
        B::Orchard =>         n( 20,  10,  0,  4, 12),
        B::AnimalFarm =>      n( 20,  10,  0,  2, 10),
        B::WoodcuttersHut =>  n( 16,   0,  0,  2, 10),
        B::HuntsmansCabin =>  n( 16,   0,  0,  3, 20),
        B::Dock =>            n( 16,   0,  0,  2, 10),
        B::Church =>          n( 90,  60,  0,  2,  0),
        B::TradingPost =>     n( 60, 120,  0,  0,  0),
        B::Quarry =>          n( 30,  60,  0, 10, 40),
        B::CiderPress =>      n( 40,  60,  0,  2, 40),
        B::Townhouse =>       n( 24,   4,  4,  0,  0),
        B::Brewery =>         n( 40,  60, 60,  2, 40),
        B::Bakery =>          n( 40,  60, 60,  2, 24),
        B::Alehouse =>        n( 40,  60, 60,  2,  0),
        B::Workshop =>        n( 40,  60, 60,  4, 60),
        B::IronMine =>        n( 30,  60,  0, 10, 20),
        B::Blacksmith =>      n( 40,  60, 60,  2, 10),
        B::Schoolhouse =>     n( 40,  60, 20,  2,  0),
        B::Urban =>           n( 40,   0, 40,  0,  0),
        B::GuildHall =>       n( 60,  60,  0,  0,  0),
    };
    numbers
}

/// The people and what serves them.
pub mod town {
    use super::*;

    /// How many people a house has beds for.
    pub const BEDS: u32 = 4;
    /// How many people a townhouse has beds for.
    pub const TOWNHOUSE_BEDS: u32 = 8;
    /// How many people an alehouse serves with all its bartenders.
    pub const ALEHOUSE_SEATS: u32 = 70;
    /// The meat there is to hunt in a parcel that nobody has hunted in, and the most there can be.
    pub const HUNT_FULL: u32 = 1500;
    /// What hunted woods win back in a day, as a share of what is left, when hardly any is. It falls
    /// evenly to nothing in full woods, so they win back most when half full: 15 meat a day.
    pub(in crate::town) const HUNT_GROWS: Permille = Permille::new(40);
    /// How many people a church serves with all its priests.
    pub const SEATS: u32 = 50;
    /// How many of those a church serves can have a basic education.
    pub const SCHOOLED: Permille = Permille::new(100);
    /// Days' worth of grain and firewood for everybody that is kept from animals and workshops.
    pub const KEPT_DAYS: u32 = 5;
    /// How many people a schoolhouse serves with all its teachers.
    pub const PUPILS: u32 = 50;
    /// How many of those a schoolhouse serves can have a basic education.
    pub const SCHOOLED_AT_SCHOOL: Permille = Permille::new(500);
    /// A year has four seasons.
    pub const SEASON_DAYS: u64 = 12;
    pub const YEAR_DAYS: u64 = 4 * SEASON_DAYS;
    /// Days it takes to learn to read and write, or alone to get any level of education.
    pub const LEARNING_DAYS: u32 = 20;
    /// Buildings this near a huntsman's cabin, in metres, drive off game.
    pub const GAME_RANGE_M: u32 = 150;
    /// How much of the game each of them drives off.
    pub const GAME_LOST: Permille = Permille::new(100);
    /// Days of misery in a row before somebody leaves.
    pub const LEAVES_AFTER: u32 = 16;
    /// Life is too hard when fewer than this share of a group have had something they cannot live
    /// without of late: food, warmth or a home.
    pub const SCARCE: Permille = Permille::new(350);
    /// Days between newcomers while there is a bed to spare, for people who are at least so happy, the
    /// happiest first. Below the last nobody comes: they lack what they cannot live without.
    pub const NEWCOMER_EVERY: [(Permille, u32); 3] = [
        (Permille::new(750), 2),
        (Permille::new(500), 3),
        (super::people::FROM_NEEDS, 6),
    ];
    /// Who is there on the first day.
    pub const FIRST_PEOPLE: u32 = 8;
    /// How many builders are paid for from the first day.
    pub const FIRST_BUILDERS: u32 = 2;
    /// What there is on the first day: food for the first weeks, and wood to build with.
    pub const FIRST_STOCK: Stock = Stock::new(320, 240, 160);
}

/// What the seasons change, from spring to winter. Each row comes to four seasons' worth, so that a
/// year has as much of everything as if they were all alike.
pub mod season {
    /// The wood a home burns in a day, in halves.
    pub(in crate::town) const FIRES: [u32; 4] = [2, 1, 1, 4];
    /// What fields, orchards and gardens give, in thousandths.
    pub(in crate::town) const GROWS: [u32; 4] = [1000, 1000, 1500, 500];
}

/// What the soil of a parcel changes, from poor to rich.
pub mod soil {
    /// What farms and vegetable gardens give, in thousandths.
    pub(in crate::town) const GROWS: [u32; 3] = [600, 1000, 1400];
    /// How much settlers think of it when they look for a place. A resource that none of the
    /// player's towns has counts for 40.
    pub(in crate::town) const LIKED: [u32; 3] = [0, 20, 40];
}

/// What goods give, and what makes people happy.
pub mod people {
    use super::*;

    /// Grain animals eat for each unit of meat they give.
    pub const GRAIN_PER_MEAT: u32 = 3;
    /// How many loaves one grain makes. A person eats one a day, so baking makes grain go further.
    pub const BREAD_PER_GRAIN: u32 = 2;
    /// How many beers one grain makes.
    pub const BEER_PER_GRAIN: u32 = 4;
    /// How many drinks of cider one fruit makes.
    pub const CIDER_PER_FRUIT: u32 = 4;
    /// How many crafts one stone and one wood make.
    pub const CRAFTS_PER_LOT: u32 = 10;
    /// How much more work people do for each level of education, in thousandths of a day's work.
    pub const PER_LEVEL: u32 = 100;
    /// How happy people are who have all they cannot live without, and nothing else.
    pub const FROM_NEEDS: Permille = Permille::new(350);
    /// How much happier people are for having something that they enjoy and do not ask for.
    pub const PLEASURE: Permille = Permille::new(50);
}

/// Prices, pay and taxes.
pub mod market {
    use super::*;

    /// What any good costs at first: a meal of one kind, a drink, a craft, and wood for one home for
    /// a day.
    pub const FIRST_PRICE: u32 = COIN;
    /// The least and the most a good can cost.
    pub const PRICES: (u32, u32) = (COIN / 10, 3 * COIN);
    /// A good costs [`FIRST_PRICE`] when there is enough of it for so many days: more if there is
    /// less, and less if there is more.
    pub const FAIR_DAYS: u32 = 30;
    /// A price moves by one part in so many a day at most.
    pub(in crate::town) const PRICE_MOVES: u32 = 50;
    /// What the treasury holds on the first day.
    pub const FIRST_TREASURY: u32 = 500 * COIN;
    /// What everybody has on them when they first come.
    pub const POCKET: u32 = 20 * COIN;
    /// How many posts a new quarry or mine opens. The player can open the rest.
    pub(in crate::town) const FIRST_DIGGERS: u32 = 3;
    /// The most a job can pay.
    pub const MOST_PAY: u32 = 50 * COIN;
    /// Workers who have less than this of the food or warmth they need quit, and gather their own.
    pub(in crate::town) const HARDSHIP: Permille = Permille::new(500);
    /// Of those who would rather not do a job for what it pays, one in so many quits in a day.
    pub(in crate::town) const QUIT_ONE_IN: u32 = 10;
    /// A job has to bring in this much more than the one they have for people to leave that.
    pub(in crate::town) const WORTH_MOVING: u32 = COIN / 10;
    /// While the treasury holds less than so many days of salaries, those that are automatic come
    /// down towards the least people will work for.
    pub(in crate::town) const RESERVE_DAYS: u32 = 20;
    /// Automatic salaries change once in so many days.
    pub const PAY_DAYS: u64 = 7;
    /// One in so many parts more than living costs now is what automatic salaries are at least, as it
    /// may be dearer before they change again.
    pub(in crate::town) const SLACK: u32 = 5;
    /// People spend one part in so many of what they have left on what they enjoy but do not ask for.
    pub(in crate::town) const TREAT_ONE_IN: u32 = 10;
    /// What share of the money that people have left in the evening is taken until the player says
    /// otherwise.
    pub const FIRST_TAX: Permille = Permille::new(50);
}

/// Merchants.
pub mod merchants {
    use super::*;

    /// How many goods a merchant can carry.
    pub const CARRIES: u32 = 120;
    /// What a merchant comes with, and the most they keep.
    pub const MERCHANTS_PURSE: u32 = 100 * COIN;
    /// How many days they stay in a village.
    pub const STAYS: u32 = 3;
    /// A good has to be this much dearer elsewhere for them to take it there.
    pub(in crate::town) const WORTH_TAKING: u32 = COIN / 4;
    /// The stone that a village keeps to build with.
    pub(in crate::town) const STONE_KEPT: u32 = 40;
    /// The treasury buys nothing with the money for so many days of salaries.
    pub(in crate::town) const KEPT_FOR_PAY: u32 = 5;
}

/// What villages ask for in trade.
pub mod requests {
    use super::*;

    /// The most of one good that a village can ask for at a time.
    pub const MOST_ASKED: u32 = 500;
    /// What a village pays for each on top of what the good costs, here or where it comes from.
    pub const EXTRA: u32 = COIN / 2;
    /// A neighbour thinks about what to ask for once in so many days, the first time after
    /// [`FIRST_ASKS`].
    pub(in crate::town) const ASKS_EVERY: u64 = 30;
    pub(in crate::town) const FIRST_ASKS: u64 = 10;
    /// The least and the most of a good that a neighbour asks for, and for how many goods at once.
    pub(in crate::town) const NEIGHBOUR_ASKS: (u32, u32) = (10, 60);
    pub(in crate::town) const GOODS_AT_ONCE: usize = 2;
    /// It is short of a good with less than one part in so many of what there should be.
    pub(in crate::town) const SHORT: u32 = 3;
    /// It offers no more than one part in so many of its treasury for a good.
    pub(in crate::town) const OFFERS: u32 = 8;
}

/// Roads and new villages.
pub mod county {
    use super::*;

    /// How far goods get along a track in a day, in metres.
    pub const METRES_A_DAY: u32 = 200;
    /// What it takes to found a village: what a village starts with that nobody can live without.
    /// All of it goes along to the new one.
    pub const FOUNDING_GOODS: [(Good, u32); 2] = [
        (Good::Grain, FIRST_STOCK.get(Good::Grain)),
        (Good::Wood, FIRST_STOCK.get(Good::Wood)),
    ];
}

/// Scouts, and what can be seen of the land.
pub mod scouts {
    /// How many go, and the most days of food they take along. Nobody goes with less than the least.
    pub const SCOUTS: u32 = 2;
    pub const PROVISIONS_DAYS: u32 = 30;
    pub const LEAST_PROVISIONS_DAYS: u32 = 10;
    /// How many times as far as a band with all its goods they come in a day.
    pub const SCOUTS_PACE: u32 = 3;
    /// How many parties a village can have out at once.
    pub const PARTIES: usize = 1;
    /// How far people on level ground see, and a village, which has gone about its land for
    /// longer, in metres. Then for each metre that they stand over the land around, and the most.
    pub const SIGHT_M: u32 = 1_000;
    pub const VILLAGE_SIGHT_M: u32 = 1_800;
    pub const SIGHT_PER_M: u32 = 8;
    pub const MOST_SIGHT_M: u32 = 3_000;
}

/// People who have left their homes, and those who come from afar.
pub mod refugees {
    use super::*;

    /// Those who leave a town within so many days go on together.
    pub const GATHER_DAYS: u32 = 6;
    /// How long they wait at a town for an answer.
    pub const WAITS_AT_GATE_DAYS: u32 = 12;
    /// Food for the way, for each of them.
    pub const FOOD_FOR_THE_WAY: u32 = 5;
    /// How well what they need has been met on the way. They want for everything else.
    pub(in crate::town) const WEARY: Permille = Permille::new(500);
    /// A free bed counts as much as so many thousandths of happiness when they choose where to go, up to
    /// so many beds, and a day's walk against it.
    pub(in crate::town) const PER_BED: u32 = 20;
    pub(in crate::town) const MOST_BEDS: u32 = 10;
    pub(in crate::town) const PER_DAY: u32 = 15;

    /// How much less every town thinks of the player when some are turned away, in thousandths, and
    /// how much less the town they are from.
    pub const TURNED_AWAY: i32 = 20;
    pub const OWN_TURNED_AWAY: i32 = 50;

    /// The year in which people may first come from afar, once the winter is over, from 0. Later
    /// more of them do, up to a most.
    pub const FIRST_FROM_AFAR: u64 = 2;
    pub(in crate::town) const HARD_WINTER: Permille = Permille::new(600);
    pub(in crate::town) const FEW_FROM_AFAR: u32 = 3;
    pub const MOST_FROM_AFAR: u32 = 12;
    /// They have little left.
    pub(in crate::town) const THEIR_POCKET: u32 = 5 * COIN;
}

/// Cart roads.
pub mod roads {
    use super::*;

    /// How many goods a track and a cart road carry in a day, both ways together.
    pub const TRACK_CARRIES: u32 = 30;
    pub const CART_ROAD_CARRIES: u32 = 120;
    /// How many goods a boat takes on a trip, how many times as far it gets in a day as goods on a
    /// track, how many can sail a lane, and what one takes: wood, and days.
    pub const BOAT_CARRIES: u32 = 400;
    /// How many days it is loaded before it sails, and the fewest that it is at sea.
    pub const BOAT_LOADS_DAYS: u32 = 1;
    pub const LEAST_AT_SEA_DAYS: u32 = 4;
    pub const BOATS_GO_FURTHER: u32 = 3;
    pub const MOST_BOATS: u32 = 4;
    pub const BOAT_WOOD: u32 = 60;
    pub const BOAT_DAYS: u32 = 6;
    /// A way is not taken if it is more than so many times as long as the quickest, however full
    /// that is.
    pub(in crate::town) const NO_LONGER_THAN: u32 = 2;
    /// How many times as far goods get on a cart road in a day as on a track.
    pub const CARTS_GO_FURTHER: u32 = 2;
    /// The same of a great road.
    pub const GREAT_ROADS_GO_FURTHER: u32 = 4;
    pub const GREAT_ROAD_CARRIES: u32 = 300;
    /// What each 100 m of track takes to be made into a cart road.
    pub const CART_ROAD_100_M: [(Good, u32); 2] = [(Good::Wood, 2), (Good::Stone, 3)];
    /// How many metres of one are made in a day.
    pub const MADE_A_DAY: u32 = 100;
}

/// Yards behind houses.
pub mod yard {
    use super::*;

    /// The least land behind a house that a yard fits on, in square metres.
    pub const LEAST_LAND: u32 = 150;
    /// More land than this is more than a household can look after.
    pub const MOST_LAND: u32 = 400;
    /// Days until a new yard gives all it can. It gives nothing before.
    pub const YARD_DAYS: u32 = 30;
    /// Every so many days one household that has done nothing with its land yet sees to it.
    pub(in crate::town) const CHOOSES_EVERY: u64 = 5;
    /// With less grain than this for everybody, in days, households grow food before anything else.
    pub(in crate::town) const PLENTY_DAYS: u32 = 2 * KEPT_DAYS;
    /// The wood that a workshop behind a house takes, and as much stone, paid when it is begun.
    pub const WORKSHOP_COST: u32 = 20;
    /// How many work in one.
    pub const WORKSHOP_PLACES: u32 = 1;
}

/// The guild hall and its keeper.
pub mod hall {
    use super::*;

    /// How many come forward at a time.
    pub const CANDIDATES: usize = 3;
    /// Others come forward after so many days in which nobody was chosen.
    pub const WAITS_DAYS: u64 = 30;
    /// Days between saying what is to be done and doing it.
    pub const NOTICE_DAYS: u64 = 4;
    /// Days a keeper rests from a page after doing something on it, and once it has a room.
    pub const RESTS_DAYS: u64 = 5;
    pub const RESTS_DAYS_IN_ROOM: u64 = 2;
    /// The same in a town that drags its feet, room or not.
    pub const DRAGS_DAYS: u64 = 12;
    /// Days a page has to be kept for the hall to have grown a room for it.
    pub const ROOM_DAYS: u32 = 48;
    /// For how long a keeper leaves alone what the player has struck out or set by hand.
    pub const LET_BE_DAYS: u64 = 60;
    /// Of so many candidates in a thousand the first trait is that of their job.
    pub(in crate::town) const TAKES_AFTER_JOB: Permille = Permille::new(700);
    /// Whoever has looked after a page for so many days leaves a pupil behind: three years.
    pub const TAUGHT_DAYS: u64 = 3 * YEAR_DAYS;
}

/// What a keeper goes by.
pub mod keeper {
    use super::*;

    /// Days' worth of food and firewood that most keepers want in store.
    pub(in crate::town) const PUTS_BY_DAYS: u32 = 30;
    /// Days' worth of food that is enough to ask more people in.
    pub(in crate::town) const FED_DAYS: u32 = 15;
    /// What is missing from the store should be there in so many days.
    pub(in crate::town) const FILLS_IN_DAYS: u32 = 30;
    /// Hunters are taken off when the game would be gone within so many days.
    pub(in crate::town) const GAME_DAYS: u32 = 120;
    /// A need that is met for fewer than this is worth building for.
    pub(in crate::town) const LACKING: Permille = Permille::new(700);
    /// The same, if the player wants people to be happy.
    pub(in crate::town) const CONTENT_WITH: Permille = Permille::new(950);
    /// What is not wanted more than this is not built.
    pub(in crate::town) const LEAST_WANTED: u32 = 20;
    /// How many people there should be for each animal farm.
    pub(in crate::town) const PEOPLE_PER_HERD: u32 = 12;
    /// With more posts than this that nobody takes, no more workplaces are built.
    pub(in crate::town) const UNFILLED: u32 = 3;
    /// A treasury with less than so many days of salaries is running low.
    pub(in crate::town) const LOW_DAYS: u32 = 5;
    /// How much more a building is wanted if the player has asked for what it is good for.
    pub(in crate::town) const ASKED: u32 = 35;
    /// How much what is decreed is wanted: more than what people would only like, and less than what
    /// the player asks of one town.
    pub(in crate::town) const DECREED: u32 = 75;
    /// The stone a keeper wants in store, and how much is far too much.
    pub(in crate::town) const STONE: (u32, u32) = (80, 400);
    /// The wood a village needs for more than its fires.
    pub(in crate::town) const WOOD_TO_BUILD: u32 = 80;
    /// The least and the most a keeper asks for of a good, and how many goods they ask for at once.
    pub(in crate::town) const ASKS_FOR: (u32, u32) = (10, 120);
    pub(in crate::town) const ASKED_AT_ONCE: usize = 3;
    /// The least a village can spare for its keeper to set up a route.
    pub(in crate::town) const LEAST_LOAD: u32 = 10;
}

/// Decrees.
pub mod decrees {

    /// How many decrees stand at a time.
    pub const MOST_DECREES: usize = 3;
    /// Days' worth in store that [`Decree::Food`](super::super::decrees::Decree::Food) and [`Decree::Firewood`](super::super::decrees::Decree::Firewood) ask for. Food goes bad.
    pub const FOOD_DAYS: u32 = 30;
    pub const FIREWOOD_DAYS: u32 = 60;
    /// How many more a keeper works towards, so that it is still so when more people come.
    pub(in crate::town) const TO_SPARE_DAYS: u32 = 20;
    /// How much more, or less, those with a mind of their own on taxes take than is decreed.
    pub(in crate::town) const OWN_MIND: u16 = 20;
    /// The most houses that one decree asks for.
    pub const MOST_HOUSES: u32 = 50;
}

/// Governors.
pub mod governor {

    /// Days of looking after other towns for the hall to have grown a wing for it.
    pub const WING_DAYS: u32 = 48;
}

/// What towns think of the player. Loyalty and all that counts for or against it is in thousandths.
pub mod routes {
    /// How many days' worth a route keeps in a town: the least, the usual and the most.
    pub const LEAST_DAYS: u32 = 10;
    pub const USUAL_DAYS: u32 = 30;
    pub const MOST_DAYS: u32 = 120;
    /// With so much of a good for each of them people have as much of it as they want.
    pub(in crate::town) const PLENTY_EACH: u32 = 10;
    /// Less than this is not worth a load, unless little is needed at all.
    pub(in crate::town) const LEAST_SENT: u32 = 10;
}

pub mod loyalty {
    use super::super::hall::Trait;
    use super::*;

    /// How many towns make a confederation.
    pub const CONFEDERATION: usize = 2;

    /// How loyal a town is when it is founded.
    pub const FIRST_LOYALTY: Permille = Permille::new(700);
    /// How far loyalty grows, and wanes, in a day at most.
    pub(in crate::town) const GROWS: Permille = Permille::new(5);
    pub(in crate::town) const WANES: Permille = Permille::new(3);
    /// Below the first a town drags its feet, until it reaches the second.
    pub const WAVERS: Permille = Permille::new(400);
    pub const STEADIES: Permille = Permille::new(450);
    /// Below the first it says it will leave, until it reaches the second.
    pub const LEAVES: Permille = Permille::new(250);
    pub const RELENTS: Permille = Permille::new(300);
    /// From the first on, one that has left would come back, and until it falls below the second.
    pub const RETURNS: Permille = Permille::new(600);
    pub const STILL_RETURNS: Permille = Permille::new(500);
    /// A town says it will leave so many turns before, and no fewer days than this.
    pub const WARNING_TURNS: u32 = 4;
    pub const LEAST_WARNING_DAYS: u32 = 48;
    /// A town that drags its feet pays one part in so many of its tax.
    pub(in crate::town) const KEEPS_BACK: u32 = 2;
    /// The most of the treasury that a town takes with it.
    pub const MOST_TAKEN: u32 = 1_500 * COIN;

    /// What any town thinks of the player to begin with, and one that has left.
    pub(in crate::town) const START: i32 = 450;
    pub(in crate::town) const START_ONCE_LEFT: i32 = 350;
    /// Food, warmth and homes: how far they have to be met, and how much it counts against the
    /// player where one is not met at all.
    pub(in crate::town) const WELL_KEPT: i32 = 850;
    pub(in crate::town) const NEGLECT: i32 = 500;
    /// From how happy people are it counts for the player, how much ten thousandths more do, and
    /// ten less against them.
    pub(in crate::town) const CONTENT: i32 = 500;
    pub(in crate::town) const PER_HAPPY: i32 = 7;
    pub(in crate::town) const PER_UNHAPPY: i32 = 14;
    /// The tax that nobody minds, what each thousandth more or less counts, and the most.
    pub(in crate::town) const FAIR_TAX: i32 = 50;
    pub(in crate::town) const PER_TAX_ABOVE: i32 = 2;
    pub(in crate::town) const PER_TAX_BELOW: i32 = 1;
    pub(in crate::town) const MOST_FOR_TAX: i32 = 300;
    /// How far is near, what each kilometre more counts, and the most, as metres of track: a cart
    /// road brings a town closer. Half of it from a governor's town.
    pub(in crate::town) const NEAR_M: u32 = 1_500;
    pub(in crate::town) const PER_KM: u32 = 60;
    pub(in crate::town) const MOST_FOR_DISTANCE: i32 = 250;
    /// A governor, one whose hall has a wing for it, and what they are like.
    pub(in crate::town) const GOVERNED: i32 = 100;
    pub(in crate::town) const WING: i32 = 50;
    pub(in crate::town) const LIKED: [(Trait, i32); 2] =
        [(Trait::OpenHanded, 40), (Trait::Thrifty, -30)];
    /// Each decree that sees to something they now have.
    pub(in crate::town) const PROVIDED: i32 = 30;
    /// Being told to send no settlers with no plot left.
    pub(in crate::town) const SHUT_IN: i32 = 80;
    /// Goods sent there: what each counts, the most, and how much is forgotten in a day. In a town
    /// of the player's they count half.
    pub(in crate::town) const PER_GOOD: u32 = 1;
    pub(in crate::town) const MOST_THANKS: Permille = Permille::new(300);
    pub(in crate::town) const THANKS_WEAR: Permille = Permille::new(1);
    /// The most that happier or unhappier people in the player's towns count.
    pub(in crate::town) const MOST_FOR_LIVES: i32 = 150;
    /// The most that what the council decided counts. A thousandth of it is forgotten in a day.
    pub(in crate::town) const MOST_FOR_COUNCIL: i32 = 200;
    /// How much a toll at the border, and a closed one, count in a village that has left.
    pub(in crate::town) const FOR_TOLL: i32 = 40;
    pub(in crate::town) const FOR_CLOSED: i32 = 120;
}

/// Settlers sent by mayors.
pub mod settlers {
    use super::*;

    /// Days between saying that settlers will go and their going.
    pub const SETTLERS_NOTICE_DAYS: u64 = 10;
    /// For how long a mayor does not ask again when the player has refused.
    pub const REFUSED_DAYS: u64 = 72;
    /// The same when there was no place to go, which may change as others are founded.
    pub const NO_PLACE_DAYS: u64 = 96;
    /// The same after some have gone, so that a full town does not send one party after another.
    pub const SENT_DAYS: u64 = 60;
    /// No town smaller than this sends anybody away.
    pub const LEAST_PEOPLE: u32 = 4 * FIRST_PEOPLE;
    /// From so many people on a mayor thinks of settlers although there are plots left.
    pub const CROWDED: u32 = 48;
    /// What the settlers' guild hall takes, besides what a new village gets.
    pub(in crate::town) const FOR_THE_HALL: u32 = BuildingKind::GuildHall.wood();
}

/// The neighbour's village at the start.
pub mod settled {
    use super::*;

    /// How many people live there, if there is room.
    pub const PEOPLE: u32 = 48;
    /// The plots it needs for other things than houses.
    pub(in crate::town) const NOT_HOUSES: u32 = 8;
    /// How many village plots it takes for so many to live there. With fewer plots it is smaller.
    pub const ROOM: u32 = PEOPLE / BEDS + NOT_HOUSES;
    /// What its treasury starts with.
    pub(in crate::town) const TREASURY: u32 = 1_500 * COIN;
    /// Days' worth of everything it starts with.
    pub(in crate::town) const PUT_BY: u32 = 40;
    /// While its treasury holds less than this, it finds a little money every day.
    pub(in crate::town) const POOR: u32 = 400 * COIN;
    pub(in crate::town) const FINDS: u32 = 10 * COIN;
    /// With less than so many days of grain and firewood it finds some of what it needs for a day.
    pub(in crate::town) const SHORT_DAYS: u32 = 5;
    /// Nobody keeps more than this of a good: the rest is gone.
    pub(in crate::town) const MOST: u32 = 2_500;
}

pub mod fishing {
    use super::*;

    /// Boats that fish no further off than this bring in all they can.
    pub const NEAR_M: u32 = 800;
    /// None go further than this.
    pub const FAR_M: u32 = 3_000;
    /// How much less they bring in from there.
    pub const LOST_FAR: Permille = Permille::new(600);
}

/// How fast needs change.
pub mod systems {
    use super::*;

    /// How far a need recovers, and wears away, in a day at most.
    pub(in crate::town) const RECOVERS: Permille = Permille::new(100);
    pub(in crate::town) const WEARS: Permille = Permille::new(60);
}

pub mod crown {
    use super::*;

    /// In how many towns people have to live for a crown to be raised, and to keep it.
    pub const KINGDOM: usize = 5;
    pub const KEEPS_CROWN: usize = 3;
    /// In letters.
    pub const LONGEST_NAME: usize = 24;
    /// How loyal the first town is when the capital is another.
    pub(in crate::town) const OLD_SEATS_LOYALTY: Permille = Permille::new(800);
    /// The part of what outside merchants are paid that a toll keeps back.
    pub const TOLL: Permille = Permille::new(200);
}

/// What a confederation can agree on. Loyalty is in thousandths here, as in [`loyalty`].
pub mod charter {

    /// Percent of the usual tax that light and heavy dues bring.
    pub const LIGHT_DUES: u32 = 75;
    pub const HEAVY_DUES: u32 = 130;
    pub(in crate::town) const FOR_LIGHT_DUES: i32 = 40;
    pub(in crate::town) const FOR_HEAVY_DUES: i32 = 80;
    /// How much common stores count, for a town that could need them and against one with plenty.
    pub(in crate::town) const FOR_STORES: i32 = 30;
}

/// The hall of a capital.
pub mod palace {
    use super::*;

    pub const ROYAL_DAYS: u32 = 48;
    pub const ROYAL_GOODS: [(Good, u32); 2] = [(Good::Wood, 120), (Good::Stone, 60)];
    pub const ROYAL_COINS: u32 = 300 * COIN;
    pub const PALACE_DAYS: u32 = 84;
    pub const PALACE_GOODS: [(Good, u32); 2] = [(Good::Wood, 200), (Good::Stone, 150)];
    pub const PALACE_COINS: u32 = 900 * COIN;
    /// How much each counts for the player in every town of theirs, in thousandths.
    pub(in crate::town) const FOR_ROYAL: i32 = 20;
    pub(in crate::town) const FOR_PALACE: i32 = 40;
}

/// The great works of a kingdom. Loyalty is in thousandths, as in [`loyalty`].
pub mod works {
    use super::*;

    /// What a great road takes for each 100 m that is not one yet: goods, days of work and coins.
    pub const ROAD_100_M: [(Good, u32); 2] = [(Good::Wood, 6), (Good::Stone, 10)];
    pub const ROAD_LABOUR_100_M: u32 = 36;
    pub const ROAD_COINS_100_M: u32 = 20 * COIN;
    pub const GRANARY_GOODS: [(Good, u32); 2] = [(Good::Wood, 400), (Good::Stone, 160)];
    pub const GRANARY_LABOUR: u32 = 500;
    pub const GRANARY_COINS: u32 = 200 * COIN;
    pub const CATHEDRAL_GOODS: [(Good, u32); 2] = [(Good::Wood, 900), (Good::Stone, 600)];
    pub const CATHEDRAL_LABOUR: u32 = 1200;
    pub const CATHEDRAL_COINS: u32 = 500 * COIN;

    /// The people of a town who are away for a fair share, and for a heavy one.
    pub const FAIR_HANDS: Permille = Permille::new(50);
    pub const HEAVY_HANDS: Permille = Permille::new(150);
    /// The most goods it then sends at a time, and what it keeps of each beyond its daily needs.
    pub(in crate::town) const FAIR_GOODS: (u32, u32) = (12, 60);
    pub(in crate::town) const HEAVY_GOODS: (u32, u32) = (40, 10);
    /// Days between one load and the next.
    pub(in crate::town) const SENDS_EVERY: u64 = 4;
    /// One part in so many of the work can be done before any goods have come.
    pub(in crate::town) const BREAKS_GROUND: u32 = 10;

    /// How much grain a granary holds, and how much it takes in a day of what its town has beyond
    /// so many days' worth.
    pub const GRANARY_HOLDS: u32 = 2_000;
    pub(in crate::town) const GRANARY_TAKES: u32 = 20;
    pub(in crate::town) const GRANARY_LEAVES_DAYS: u32 = 20;
    /// How many days' worth it sends to a town that is short of food.
    pub(in crate::town) const GRANARY_SENDS_DAYS: u32 = 15;
    /// How many more people find a place in a cathedral than in its church.
    pub const CATHEDRAL_SEATS: u32 = 200;

    /// How much a load counts against the crown in a town while there is work, and for it that the
    /// work is theirs.
    pub(in crate::town) const FOR_FAIR: i32 = 10;
    pub(in crate::town) const FOR_HEAVY: i32 = 60;
    pub(in crate::town) const FOR_THEIRS: i32 = 40;
    /// How much a finished work counts in every town, however many there are, and how much more in
    /// its own.
    pub(in crate::town) const FOR_GRANARY: i32 = 20;
    pub(in crate::town) const FOR_CATHEDRAL: i32 = 30;
    pub(in crate::town) const FOR_OWN: i32 = 30;
}

/// The lasting laws of a kingdom. Loyalty and unrest are in thousandths.
pub mod laws {

    /// How many there is room for without a palace.
    pub const MOST_LAWS: usize = 2;
    /// Days until people have wholly taken to one, and until it can be taken back.
    pub const LAW_TAKES_DAYS: u32 = 96;
    pub const LAW_STANDS_DAYS: u64 = 240;

    /// How much less happy a town has to be for its people to go to another, how many go at a time
    /// and how often, and how many have to live there.
    pub(in crate::town) const LESS_HAPPY: u16 = 50;
    pub(in crate::town) const MOVE_AT_ONCE: u32 = 2;
    pub(in crate::town) const MOVES_EVERY_DAYS: u64 = 6;
    pub(in crate::town) const MOVES_FROM: u32 = 16;
    pub(in crate::town) const MOVEMENT_PLEASES: i32 = 30;
    pub(in crate::town) const MOVEMENT_ANNOYS: i32 = 40;

    /// What a reserve leaves a town, holds and gives at a time, in days of food for everybody. One
    /// in so many people's day of food is put by each day.
    pub(in crate::town) const RESERVE_LEAVES_DAYS: u32 = 15;
    pub const RESERVE_HOLDS_DAYS: u32 = 30;
    pub(in crate::town) const RESERVE_GIVES_DAYS: u32 = 10;
    pub(in crate::town) const RESERVE_TAKES: u32 = 5;
    pub(in crate::town) const RESERVE_PLEASES: i32 = 30;
    pub(in crate::town) const RESERVE_ANNOYS: i32 = 40;

    /// Percent of the usual that workshops make under the rights of guilds, and that others do.
    pub const GUILDS_MAKE: u32 = 125;
    pub const OTHERS_MAKE: u32 = 95;
    pub(in crate::town) const GUILDS_PLEASE: i32 = 50;
    pub(in crate::town) const GUILDS_ANNOY: i32 = 20;

    /// Percent of the dues that are paid where people keep their own customs.
    pub const CUSTOMS_DUES: u32 = 85;
    pub(in crate::town) const CUSTOMS_CALM: i32 = 1;
    pub(in crate::town) const CUSTOMS_PLEASE: i32 = 40;
    pub(in crate::town) const CUSTOMS_ANNOY: i32 = 30;
}

/// What governors want, and what they do if they do not get it. Loyalty and unrest are in
/// thousandths.
pub mod wishes {
    use super::*;

    /// Days until somebody new at the court wants something, and until one who had what they
    /// wanted wants something else.
    pub(in crate::town) const SETTLES_DAYS: u64 = 24;
    pub(in crate::town) const RESTS_DAYS: u64 = 180;
    pub const MOST_GRUDGES: u32 = 3;
    /// Days until one is forgiven.
    pub(in crate::town) const FORGIVES_DAYS: u64 = 240;
    /// How much each counts in the towns of that governor.
    pub(in crate::town) const GRUDGE_EACH: i32 = 30;
    /// How much more restless their region gets for each in a day, if they are able.
    pub(in crate::town) const ABLE_STIRS: i32 = 2;
    /// The grudges that a governor has when a town of theirs goes to another.
    pub(in crate::town) const COVETED: i32 = 1;
    /// From so many on an able governor leads a rising, and only towns at least so loyal stay then.
    pub const LEADS: u32 = 2;
    pub const LED: Permille = Permille::new(750);
}

/// Regions and their unrest, which is in thousandths, as loyalty is.
pub mod region {
    use super::*;

    /// In how many towns people have to live for a kingdom to have regions, and to keep them.
    pub const REGIONS: usize = 10;
    pub const KEEPS_REGIONS: usize = 6;
    /// About how many towns there are to a region when they are drawn up for the player.
    pub(in crate::town) const TOWNS_EACH: usize = 4;

    /// From where on a region stirs, below which it is calm again, and from where on it demands to
    /// rule itself. It rises at a thousand, and not before a town's warning would be over.
    pub const STIRS: Permille = Permille::new(400);
    pub const CALMS: Permille = Permille::new(300);
    pub const DEMANDS: Permille = Permille::new(500);
    /// The most that it grows in a day.
    pub(in crate::town) const MOST_A_DAY: i32 = 8;

    /// How loyal its towns have to be for that to calm it, how much more or less counts one a day,
    /// and the most.
    pub(in crate::town) const CONTENT_WITH: i32 = 550;
    pub(in crate::town) const PER_LOYALTY: i32 = 40;
    pub(in crate::town) const MOST_LOYALTY: i32 = 6;
    /// The share of the kingdom's people that is not too many, how much more counts one, and the
    /// most.
    pub(in crate::town) const FAIR_SHARE: i32 = 250;
    pub(in crate::town) const PER_SHARE: i32 = 75;
    pub(in crate::town) const MOST_SIZE: i32 = 4;
    /// How many metres further than near from the capital count one, and the most.
    pub(in crate::town) const PER_METRES: u32 = 1_500;
    pub(in crate::town) const MOST_FAR: i32 = 3;
    pub(in crate::town) const CLOSE_CALMS: i32 = 3;
    pub(in crate::town) const HOME_STIRS: i32 = 1;
    pub(in crate::town) const ROYAL_CALMS: i32 = 1;
    pub(in crate::town) const PALACE_CALMS: i32 = 2;
    pub(in crate::town) const FORGETS: i32 = 1;
    /// After a rising, in every other region, and for how many days.
    pub(in crate::town) const RIPPLES: i32 = 2;
    pub(in crate::town) const RIPPLES_DAYS: u64 = 120;

    /// What a region with a calling makes of what it is for and of the rest, in percent of the
    /// usual, and the dues that a market pays.
    pub const BASKET_FEEDS: u32 = 140;
    pub const BASKET_FORGES: u32 = 70;
    pub const FORGE_FEEDS: u32 = 75;
    pub const FORGE_FORGES: u32 = 150;
    pub const MARKET_MAKES: u32 = 85;
    pub const MARKET_DUES: u32 = 160;
    /// Days until people have wholly taken to it.
    pub const TAKES_DAYS: u32 = 48;
    pub(in crate::town) const CALLING_STIRS: i32 = 1;

    /// Percent of the dues that a region pays which rules itself.
    pub const HOME_DUES: u32 = 50;
    /// How much each counts in its towns.
    pub(in crate::town) const FOR_CLOSE: i32 = 50;
    pub(in crate::town) const FOR_HOME: i32 = 60;
    /// A town at least this loyal stays when its region rises, unless that ruled itself.
    pub const STAYS: Permille = Permille::new(600);
    /// The most that one that has risen still thinks of the player.
    pub(in crate::town) const ONCE_RISEN: i32 = 400;

    /// A visit: what it costs for each person, how much it calms, and what towns think of it.
    pub(in crate::town) const VISIT_EACH: u32 = 2 * COIN;
    pub const VISIT_CALMS: i32 = 200;
    pub(in crate::town) const VISITED: i32 = 40;
    /// The same of moving a region's capital, and what the old one thinks of that.
    pub const MOVE_CALMS: i32 = 300;
    pub(in crate::town) const DEPOSED: i32 = 100;
    /// Neither does any good again for so long.
    pub const REGION_AGAIN_DAYS: u64 = 120;
}

/// Loyalty is in thousandths here, as in [`loyalty`].
pub mod council {
    use super::*;

    /// It sits once a turn, but not more often than this.
    pub(in crate::town) const LEAST_DAYS: u32 = 12;
    /// How many matters wait at a time, not counting towns that would leave.
    pub const MOST_WAITING: usize = 2;
    /// How long there is to answer: so many turns, and no fewer days than this.
    pub const ANSWER_TURNS: u32 = 2;
    pub const LEAST_ANSWER_DAYS: u32 = 24;
    /// The same is not brought again for so long.
    pub(in crate::town) const AGAIN_DAYS: u64 = 120;
    pub(in crate::town) const WISH_AGAIN_DAYS: u64 = 72;
    /// Of all fairs together.
    pub(in crate::town) const FAIR_AGAIN_DAYS: u64 = 480;

    /// The town that a dispute was decided for, the one against, and both if the crown pays.
    pub(in crate::town) const SIDED: i32 = 60;
    pub(in crate::town) const SLIGHTED: i32 = 60;
    pub(in crate::town) const SHARED: i32 = 40;
    pub(in crate::town) const ROAD_PER_KM: u32 = 60 * COIN;
    /// One that was given what it asked for, one that was not, and one that had to share its food.
    pub(in crate::town) const HELPED: i32 = 80;
    pub(in crate::town) const REFUSED: i32 = 50;
    pub(in crate::town) const SHARES: i32 = 30;
    /// One that had its fair.
    pub(in crate::town) const FEASTED: i32 = 60;
    /// Every other town, when one that would leave is held back, and for how many days it is.
    pub(in crate::town) const HELD_BACK: i32 = 40;
    pub const HELD_DAYS: u32 = 96;
    /// All whom a matter concerns that nobody answered.
    pub(in crate::town) const UNHEARD: i32 = 30;
    /// What it gives to each person: as relief from taxes, and at a fair.
    pub(in crate::town) const RELIEF_EACH: u32 = 3 * COIN;
    pub(in crate::town) const FAIR_EACH: u32 = 2 * COIN;
    /// The same of a gift to a town whose governor cannot have what they want, and how much every
    /// other minds when one is made a warden.
    pub(in crate::town) const GIFT_EACH: u32 = 2 * COIN;
    pub(in crate::town) const JEALOUS: i32 = 20;
    /// How far above the tax that nobody minds is heavy enough to complain of.
    pub(in crate::town) const TAXED: i32 = 50;
    /// How happy people are who would hold a fair.
    pub(in crate::town) const FESTIVE: Permille = Permille::new(700);
    /// A town with less food than for the first asks one with more than the second for so many days'
    /// worth.
    pub(in crate::town) const HUNGRY_DAYS: u32 = 8;
    pub(in crate::town) const PLENTY_DAYS: u32 = 40;
    pub(in crate::town) const ASKS_DAYS: u32 = 15;
    /// A region that demands to rule itself: how much it calms or stirs it to be granted that, to be
    /// given coins instead, so many for each person, and to be refused.
    pub(in crate::town) const GRANTED: i32 = 400;
    pub(in crate::town) const BRIBED: i32 = 250;
    pub(in crate::town) const BRIBE_EACH: u32 = 4 * COIN;
    pub(in crate::town) const DENIED: i32 = 80;
    /// A council that settles small matters spends one part in so many of the treasury on one.
    pub(in crate::town) const SPENDS: u32 = 10;
}
