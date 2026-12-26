# ADR 0043: The guild hall and its keeper

Status: **Proposed**

Drafted by Claude for Stefan, 2026-12-25, along with a playable version of it in the
[village demo](../../iulia-demo/README.md).

Builds on [ADR 0041](0041-town-building.md) (town building) and
[ADR 0027](0027-tiers-of-play-and-timescales.md) (tiers of play).

## Context

A player who runs one village by hand cannot run five that way in a game of a few hours. ADR 0041
wants most decisions made through decrees, and foresees **notable characters** who belong to a
group. ADR 0027 has play move up from settlements to realms. Neither says how a player gets from
one to the other. Stefan asked that the stages feel smooth, not gated: a guild hall is built, one of
the villagers is given it, becomes mayor and later governor, and their character shapes how the
town grows, while the player can still see to things themselves.

## Decision

- **A village can build one guild hall.** It asks for no class or size, only wood and work. Three of
  the people who live there then come forward, each with a name and two traits, and the player
  chooses one to keep it. They stay a member of their group, with their job and their purse.
- **The player hands over the ledger one page at a time,** in any order, and can take any page back
  at once: taxes and teaching, posts, what is built, and what is sent to other villages and asked of them. Nothing is
  handed over by itself, and nothing the player could do before is taken away.
- **Traits are policies.** A keeper goes by what people lack, what is in store and what the land
  offers, as a careful player would. Their traits tip the scale: somebody devout builds a church
  sooner, somebody thrifty taxes more and puts more by. No trait is simply bad.
- **The player can give them an aim:** more people, more goods, more money or happier people, or none. It counts on every page
  they look after, on top of their traits, and can be changed at any time. It is the first and simplest kind of decree. Keeping
  people warm and fed still comes first.
- **They say what they mean to do, and why, four days before.** The player can strike it out.
- **The player's hand wins.** What the player strikes out or sets by hand is left alone for 60 days.
- **The hall grows with use.** Each page that has been kept for 48 days gives it a room. With all
  four it is a **town hall**, and whoever keeps every page in it is **mayor**. That is a name for how
  the village is run already, not a step that has to be unlocked. The rooms stay if a page is taken
  back, and a keeper gets more done on a page that has one.
- **A keeper of three years leaves a pupil.** When they are let go, one of the three who come forward was taught by them and has one of
  their traits. The player can choose that one or somebody better, and has to hand over the pages again either way.
- **Keepers follow the same rules as players.** They pay for what they build and can be refused.
- **Keepers ask for what their town cannot make or is short of,** as the player can, and merchants bring it. A town without a quarry
  comes to have stone houses this way with nobody at the ledger. What the player asks for is never changed.
- **A town with a mayor founds the next one.** When 48 people live there or it has no plots left, the mayor finds the best place next door, as somebody who knows
  the land would: many plots, something to eat and to quarry, a short road. They say so ten days before. The player can send the settlers
  at once or have them stay, and then the mayor leaves it for 120 days. It costs what founding a village by hand does.
- **One of the settlers leads the new village.** Its first building is a guild hall, which that settler then keeps, every page of it, with
  the aim that the player gave the town they came from. Handing one town over is thus enough to come to have several that run themselves.
- **The ledger can be open at all towns at once.** It has the same pages, with towns in the rows where one town has jobs or goods, and the
  aim of each town can be set there.
- **A mayor who is given other towns is governor.** Any mayor can be given any of the player's towns that has a hall. Every page there is
  then looked after, by whoever keeps that hall, but in the governor's way: a province has one character. Villages founded from it belong
  to it too. If the governor stops being mayor at home, the others go their own way until there is a mayor there again. After 48 days of it
  the hall grows a range across the back, and things get done sooner in the towns it governs.
- **The player makes decrees for all towns, up to three at a time:** 30 days of food or 60 of firewood in store, 10 more houses, a church,
  trading post or school in each town, light or heavy taxes, no lanes through fields, no more villages. They need no governor, only somebody
  who looks after the page. The one about houses ends when they stand; the others hold until the player takes them back.
- **The nearer word counts for more:** what the player sets by hand, then the aim of that town, then a decree, then a keeper's habits.
- **Traits colour decrees.** The restless see to houses first and the devout to churches; the thrifty store half as much again and take 2%
  more tax than is decreed, the open-handed 2% less.
- **Towns have loyalty, and can leave.** Every town but the player's first has a view of them, from how its people live, what is taken and
  sent, how far away it is and who governs it. One that is let down drags its feet, then warns some turns ahead, then goes its own way as a
  village of nobody's. It never becomes a rival, and can be won back.
- **The realm is called what it is:** a town, from two towns on a confederation, and with a crown a kingdom.
- **A crown can be raised from five towns on.** The player chooses a name, colours and a capital, whose hall is the council house. What it still takes is told in the settings.
- **Borders change with the crown.** In a confederation each town has its own: merchants pass freely, and a town that leaves takes its land. A kingdom has one,
  which the crown can open, toll or close to outside merchants, and no town goes before the council has heard it.
- **A new rank fills the window,** and brings choices: from a confederation on a name, colours, dues and whether food is shared, and in a kingdom the border and whether the
  council settles small matters by itself. Each pleases some towns and costs something.
- **Governors bring matters to the council.** Each comes out of how things are, says beforehand what an answer does, and changes the loyalty of the towns concerned.
- **Governors want things for themselves,** from what they are like. One who is refused again and again bears a grudge that their towns share, and an able one leads the next rising.
- **From ten towns a kingdom has regions.** A governor's town is a regional capital. Each region has unrest, for reasons that are told, and the player can rule it closely,
  share the rule or let it rule itself. When it boils over its disloyal towns leave together, after warnings. They too become villages of nobody's, never a rival.
- **The capital's hall goes on growing,** into a royal hall and with regions into a palace. It takes goods, coins and time, and steadies the kingdom.
- **A kingdom builds one great work at a time.** Towns carry it with goods and hands, as much as the player says for each. A heavy share costs loyalty, and those
  who are away are missing at home.
- **A kingdom has a few lasting laws,** two or, with a palace, three. Each changes how all towns live, takes time to be taken to, and pleases some towns while it annoys others.
- **Battles are not part of this.** Whatever takes a town, frees it or changes its mind does so through `County::take`, `let_go` and `stir`.

All of it is part of the deterministic simulation: the same village with the same orders is kept in the
same way on every machine.

## Consequences

- **sim:** a keeper costs little, as they look at the village only when they have nothing planned.
  Each thing they do is an ordinary command.
- **presentation:** names and the wording of reasons live there; the rules know people by number.
- **Growth:** a village left to any pair of traits grows from 8 people to between 68 and 118 in 500
  days in our tests, on good land and on poor. Restless keepers grow the most.
- **Hands are the bottleneck:** in the village demo, the best way to more goods or more money is more people, as each newcomer works
  and brings a purse. So those aims build houses too, and differ in what else they do. Over 400 days and all pairs of traits, each aim
  gave more of what it is for than none did: 37% more people, 61% more goods, 31% more money, and happiness of 84% and not 82%.
- **Pace:** a town left to its mayor fills its first parcel in 450 to 600 days, about 17 minutes at normal speed, and sends settlers at most
  every 60 days. In our tests one town grew into four with nobody at the ledger.
- **Towns that ask build better, not bigger:** over 1,600 days with four pairs of traits on two starts, on land where each town lacks something, there were
  37 townhouses and not 19, with as many people as before and as happy. Merchants are few, so what is asked for can take long to come.
- **Decrees do what they say:** over 500 days with three towns and three pairs of traits nobody left because of one. 50 houses took 150 days
  under a restless governor and 260 under a thrifty one. A full granary is the hardest, as growing towns eat what they store.
- **The titles and numbers are first guesses,** to be settled by playing.

## Alternatives considered

- **Opening each stage at a number of people:** rejected. It is a gate, and it is what we were asked to avoid.
- **Handing over the whole village at once:** rejected. It is a jump from doing everything to doing nothing.
- **Traits as bonuses, such as 10% more grain:** rejected. They would not change how a town looks or grows.
- **A keeper who acts without a word:** rejected. Players could not tell their own doing from the keeper's.
- **A new village run by hand first:** rejected. Every town founded would hand back the work that the player had just been rid of.
- **Mayors who found villages without a word:** rejected, as a village changes the map for good.
- **Governors who are appointed from outside:** rejected. The title follows from what somebody looks after already, as mayor does.
- **Decrees with free numbers:** left out for now. Ten to pick from fit on a page, also on a phone.
- **Handing over with sliders for each kind of building:** rejected. That is the work the player wants to be rid of.

## Open questions

1. Towns have loyalty ([#94](https://github.com/TheWANGang/Strategy-Game/issues/94)). Should **keepers** have one of their own, and come to
   differ with the player? Rival realms and borders wait in [#82](https://github.com/TheWANGang/Strategy-Game/issues/82).
2. Do they gain another trait with time, grow old, or leave?
3. Should other players see who keeps a town, and what they are like?
