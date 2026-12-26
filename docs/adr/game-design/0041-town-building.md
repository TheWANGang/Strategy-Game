# ADR 0041: Town building: needs, classes, jobs and buildings

Status: **Proposed**

Proposed by Iulia, 2026-12-23. Updated 2026-12-24 with what was decided while building the demo.

Builds on [ADR 0032](0032-core-gameplay-loop.md) (supply, demand and progress) and
[ADR 0022](0022-logistics-model.md) (logistics). It conflicts with parts of some records; see
[Conflicts to settle](#conflicts-to-settle).

## Context

ADR 0032 says what players do: give people jobs and make trade routes, so that their demands
are met and they progress. It leaves open which classes of people there are, what each
demands, what happens when demands aren't met, and which jobs and goods a first demo needs.

This record answers those for towns. It was written alongside a playable demo, and holds the
decisions made while playing it. The exact numbers, and how to run it, are in
[the demo's own document](../../iulia-demo/README.md); they are first guesses and change more often than this.

A **pop** is one person in the simulated population.

## Decision

### 1. A town-building and logistics game, played through decrees

- A game should be completable in **2 hours**. So most decisions are made at the macro level,
  through **decrees and laws**, not by managing individual people or buildings.
- Players set decrees such as "build 10 more houses" or "expand wood production", rather than
  doing these things by hand.
- The existing parcel system suits this: it already lets towns grow organically.
- It runs in **real time, with pause** and three speeds. One step is a day. [ADR 0046](0046-slow-real-time.md) says how slow.
- For now villagers follow decrees perfectly. Later there should be a system for
  **disobedience**.

### 2. The short-term goal is to keep people happy

- Happiness comes from providing goods and services according to people's needs.
- A pop that is satisfied enough and has access to education can rise in **class**, which
  lets it take more advanced jobs.

### 3. Needs and wants

Pops consume goods and services of two kinds:

- **Needs** are what pops can't live without: food, water, shelter, warmth. Pops without them
  **leave, creating refugees**. Pops whose needs are met never leave, however unhappy.
- **Wants** are luxuries. They raise happiness and let pops advance in class. They differ by
  class.

A demand can be met by several goods or services, and classes differ in how many different ones they ask for. With
fewer, the demand is met in part. More than that is no better.

| Demand | Met by | Peasant | Townfolk | Cleric |
|--------|--------|---------|----------|--------|
| Food (need) | Grain, fruit, meat, bread | 1 | 2 | 1 |
| Warmth (need) | Firewood, by the house | ¼ | ⅛ | ¼ |
| Shelter (need) | A home | – | – | – |
| Varied food (want) | One more kind of food | +1 | +1 | +1 |
| Community (want) | Church, alehouse | 1 | 2 | 1 |
| Drinks (want) | Beer, cider, wine, mead | 1 | 2 | 2 |
| Connection (want) | Trading post | 1 | 1 | 1 |
| Crafts (want) | Workshop | 0, but enjoys 1 | 1 | 0 |

- **Scarce goods go to the upper classes first,** firewood included. Everybody gets a first kind of food or drink
  before anybody of their class gets a second.
- **Peasants enjoy crafts without asking for them:** they are a little happier with some, and no less happy without. So
  a glut of crafts finds buyers once it is cheap.

### 4. Happiness

Happiness runs from 0% to 100%. With all needs supplied a pop has **35%**; wants fill the
rest, up to 100% when all of them are supplied too.

| Stage | Happiness | Effect |
|-------|-----------|--------|
| Happy | 75–100% | Rises to higher-class jobs and gains literacy, if there are slots available |
| Content | 50–75% | None: the default level |
| Unhappy | 25–50% | −10% work speed |
| Rebellious | 0–25% | −20% work speed, and a chance of causing **shenanigans** |

### 5. Literacy

- A pop's literacy rises if it attends an **education centre** and is happy enough.
- Each kind of education centre has a **cap** on how many people it can educate in its local
  community. For churches it is 10%: at most 10% of a church's congregation becomes literate. For
  schoolhouses it is 50%.
- Each level above illiterate gives **+10% work speed**, whatever the job.

| Level | Means | Gained through |
|-------|-------|----------------|
| Illiterate | The default | – |
| Basic education | Functional literacy | Schools and churches |
| High education | Literate, and knows a lot about the world | Universities |

### 6. Classes

| Class | How pops join it |
|-------|------------------|
| **Peasant** | Starting class |
| **Townfolk** | From peasant, with basic education and Happy, once there is room in a townhouse |
| **Cleric** | From any class, with high education and Happy |

What each demands is in [section 3](#3-needs-and-wants). Nobody falls back to a lower class.

Houses of townfolk are upgraded to **town houses**, which house more people. The first
townsperson opens the townsfolk's buildings in all of the player's villages.

### 7. Supply

- Goods and services are produced by **jobs in buildings**.
- **Production:** some goods are primary and need nothing first. Others have complex
  production chains.
- **Job requirements:** some jobs require a level of literacy or a class.
- **Service buildings** can use up resources.
- **People without a job** gather just enough to meet their own basic needs, so a town can
  start in many ways and no opening is a dead end. Those who go hungry or cold in a job quit and do the same.

### 8. Buildings and jobs

Compared with other strategy games, some buildings are also **built automatically** when
demand for a job grows. Each village has a toggle for this.

Inputs and outputs aren't final. Most are given as ratios of other values. Some will depend on
the resources available: farm output, for example, takes the soil into account ([section 9](#9-parcels-have-resources-and-hold-one-village-each)).

**Peasant tier**

| Building | Provides | Worked by | Notes |
|----------|----------|-----------|-------|
| **House** | A home for 4 | – | Free |
| **Woodcutter's hut** | Wood | 2 woodcutters | By how wooded the land is. Trees don't run out |
| **Farm** | Grain | 4 farmers | Built automatically |
| **Orchard** | Fruit, and a little wood | 4 tree keepers | Needs fruit. The wood doesn't depend on forest. Built automatically |
| **Animal farm** | Meat, from grain at 3 to 1 | 2 herders | Built automatically |
| **Huntsman's cabin** | Meat | 3 hunters | Needs hunt, and uses it up. Less with buildings near by |
| **Dock** | Meat, once its boats are sent somewhere to fish | 2 fishers | Needs a shore with water that carries boats. Less from further off |
| **Church** | Community, and basic education | 2 priests who can read | Serves 50 |
| **Trading post** | Connection, and sending goods to other villages | – | Was the marketplace |
| **Quarry** | Stone | 10 diggers | Needs stone. Takes a field |
| **Cider press** | Cider, from fruit | 2 cider makers | |

**Townsfolk tier**

| Building | Provides | Worked by | Notes |
|----------|----------|-----------|-------|
| **Townhouse** | A home for 8 | – | Made out of a house, which is lived in all the while |
| **Bakery** | Bread, from grain at 1 to 2 | 2 bakers | A third kind of food where there is no fruit. The numbers are first guesses |
| **Brewery** | Beer, from grain | 2 brewers, townsfolk | |
| **Alehouse** | Community | 2 bartenders | Needs drinks in the village, but nobody drinks more because of it |
| **Workshop** | Crafts, from stone and wood | 4 crafters, townsfolk | |
| **Iron mine** | Iron | 10 miners | Needs iron. Takes a field |
| **Blacksmith** | Tools, from iron | 2 smiths, townsfolk | Tools double what farms and quarries make, and wear out |
| **Schoolhouse** | Basic education | 2 teachers, townsfolk with a high education | Serves 50 |
| **Urbanise** | Small plots | – | Turns a field into a lane with plots for other buildings. Costs stone. Only goes once all of them are empty |

- **Nobody to teach the teachers:** if a priest or teacher is asked for and nobody has the education, people educate
  themselves to fill the role, one at a time.
- **The village centre is a market place** from the start. It is for show; the trading post does the trade.
- **Stone and bricks are one good.**
- **Land to spare behind a house is used.** On a large enough plot the household has a yard: vegetables, a few animals
  or fruit trees. More land gives more, always well below what a farm does. It takes no job, and what it gives goes to the village.
  Households choose by what the village lacks, so that it is no chore, and the player can choose instead. (Proposed by Stefan, 2026-12-25,
  after the burgage plots of Manor Lords. The details are first guesses.)
- **A townhouse can have a workshop there instead**: a brewhouse, a smithy or a craft shop. It is one more place for the
  brewers, smiths or crafters, paid like any other, and makes the same out of the same goods. Only the player starts one, for
  a little wood and stone. (Stefan said to go ahead, 2026-12-25. Which ones, what they cost and that households start none are first guesses.)

The clerics' buildings will be described later.

### 9. Parcels have resources, and hold one village each

- There is **one village to a parcel**, with its own people, stock and resources.
- **Resources decide what a village can do.** Each has a rule of its own for where it is found, apart from the
  deposits of world generation: **fish** in the sea, **hunt** in large forests, **fruit** where summers are warm,
  **stone** in hills, **iron** in some mountains.
- **Hunt runs out.** It grows back by itself, but once the last game is killed it is gone for good. The others last.
- **A building that its parcel no longer supports turns to ruins,** and takes up its plot until it is taken down. This
  goes for every resource that can run out, now and later.
- **Husbandry is the dependable source of meat,** and a dear one, since the animals eat grain.
- **Some food goes bad:** a little of the grain each day, and more of the fruit, meat and bread. Drinks keep, so pressing and
  brewing save what there is too much of.
- **Every parcel also has soil:** poor, fair or rich. Farms and vegetable gardens go by it, and nothing else does. It is no resource that
  a parcel may lack, so a town can always feed itself, but on poor soil it takes more people, whom it then lacks for other work.
- **Soil follows from the ground** that world generation makes, unlike the resources, so that good land lies where it looks as if it would.

### 10. New villages are founded where the player chooses

- A village can found another in a parcel next door, for the goods and 8 people it takes to start one. From a dock it can
  also found one on a shore across the water: the settlers build a boat for it (60 wood) and sail there
  ([ADR 0045](0045-trade-routes-by-land-and-water.md)).
- **The player picks the spot within the parcel.** The parcel shows how good the ground is, and the streets, plots and
  fields there would be, before anything is paid.
- **Villages are laid out to fit the land.** Streets follow the contours of hills and stop where it is too steep. By
  a lake or the sea a street runs along the shore, with plots at the water. Docks lie where the water carries boats, with a path to them.

### 11. Goods travel by road

- A village with a trading post can send goods to another by road, which takes days.
- **A road carries only so much a day:** a track 30 goods, a cart road 120. The rest waits in the village that sends it
  and goes on the next days, the first sent first. Goods take the quickest way. A cart road also makes a town
  less far away, which counts for its loyalty.
- **A standing route keeps a town stocked** with so many days of a good from another. What is lacking there leaves
  every morning, as far as the sender can spare it and the road has room. The player says what should be so, and nobody
  has to send loads one by one. Keepers with the page of the merchants set routes up too, and end them when a town can
  do without. A decree about what is in store raises what theirs keep.
- **A village lies across the water** where the land has room for one. It is nobody's, no road goes there, and it asks
  and pays for goods as a neighbour does. If the first village has no dock for boats, a town on wider water does.
- **Boats carry goods between docks** on the same water, where it is wide enough for them: at least 40 m, and no
  narrows at sea. A dock on less is for fishing. Such a lane is a way like a road, open while there is a dock at
  both ends and a boat on it. A boat takes 60 wood and 6 days, carries 400 goods a trip at 600 m a day after a day of loading, and has to come
  back for more; up to 4 sail a lane. Goods take the quickest way, and what is too much for it takes the next, if that
  is no more than twice as long.
- **Independent merchants** trade by themselves: they buy where a good is cheap and sell where it is dear, and leave
  each village what it needs to live and build. Each village founded brings one.
- **Villages can ask for goods,** also those they have none of, and pay a little over the price for them. Merchants load what is
  asked for first. A neighbour asks by itself for what it is short of, and the player can send it for money.
- **There is somebody to trade with from the first day:** a neighbour of about 50 people that the player doesn't
  control. It follows the same rules, but cheats a little so that it can't collapse.

### 12. Money: a command economy

- **The treasury owns every good and pays everybody who works.** People buy what they need, then what they want, and
  the money goes back to the treasury. All the player's villages share one treasury.
- **Prices follow supply and demand,** in each village by itself, between a floor (0.10 coins) and a ceiling (3 coins).
  They move slowly. Cheap goods sell more, so too much of something is no disaster.
- **Salaries are set by job.** Each is automatic until the player sets it: it follows the price of what the job makes,
  changes only once a week, and always covers the cost of living.
- **A job can be subsidised:** its salary then rises as far as it takes to fill it. This is for priests and teachers,
  who sell nothing.
- **People choose their jobs** by what they pay, and quit those that pay too little.
- **A tax on savings,** set by class, brings back the money people don't spend.

### 13. Population is modelled as groups, not individuals

- Pops with the same characteristics are **one entry with an amount**. Three alike are a
  single entry with amount 3, not three entries.
- A group is described by its **education level, class, happiness level, needs and wants**, and
  **job**. Needs and wants are less discrete than the others, so they need some maths to track.
- In the future there will be **notable characters**, tracked individually, who belong to a
  particular group.
- On screen, little pops run around doing their jobs. They are **eye candy** and don't stand
  for particular simulated pops, but their number should roughly match the population.

### 14. Winter is harder than summer

- **Homes burn twice the wood in winter** and half in summer and autumn. **Fields, orchards and gardens give half in winter**
  and half as much again in autumn. Seasons are those of [ADR 0026](0026-scale-time-and-units.md), 12 days each.
- **Over a year both come to the same** as without seasons, so that they ask for foresight and not for more of everything.
- **Whoever plans for the player looks ahead:** keepers, merchants, routes and prices go by the weeks to come.

### 15. Scope of the first demo

- It is a demo, not a finished product.
- It covers the peasant and townsfolk tiers, several villages, and trade between them.
- **No new graphics:** that is separate work. Existing graphics are used and labelled as
  placeholders.
- **A barebones, functional interface.** The final UX and UI are made in a different sprint.

## What the demo has shown so far

It has no decrees yet: jobs are set by number and most buildings are placed by hand. Nor does it have
refugees, shenanigans, clerics, wine, mead, saving or multiplayer.

- **Groups work.** Needs are held as a group's average, which moves each day towards the share
  of its people who are supplied. When people move between groups, the averages mix by size.
- **Gathering makes the start forgiving.** In 2,000 simulated villages with random openings, a
  player who reacted to shortages by putting people out of work lost nobody.
- **Averages hide hunger.** Well-fed gatherers mask a starving group in the village's average,
  so the interface has to name the group that goes short.
- **Meat is hard to get by hunting,** which leaves room for husbandry and fishing.
- **Salaries that follow prices every day jump about too much.** Once a week is calm enough.
- **Making too much must not ruin a village,** least of all early on. Paying salaries from the treasury and letting
  prices fall slowly took care of that.
- **A village can still get stuck** if it runs out of food or firewood with no money to pay anybody.

## Consequences

- **sim:** needs groups of pops with needs, wants, happiness, literacy and class, buildings
  with jobs, and in time decrees. Averages and shares must be worked out
  in whole numbers ([ADR 0004](../sim/0004-deterministic-sim.md)).
- **presentation:** has to show what people lack and who lacks it, and to keep the number of
  visible villagers near the real one. New art is needed for the buildings that use
  placeholders.
- **Population size is cheap.** The cost of simulating a town depends on how many kinds of
  people it has, not on how many people.
- **We give up following ordinary individuals.** Only notable characters will have a story of
  their own.
- **Several open questions of ADR 0032 are answered,** in whole or in part: the classes (1),
  what each demands (2), what happens when demands aren't met (3), and the smallest set of
  jobs and goods for the demo (5).

### Conflicts to settle

These need an answer before this record is accepted. None is decided here.

- **Goods on the road and [ADR 0022](0022-logistics-model.md).** There, supply arrives by connection and nothing is in
  transit. Here goods take days on the road. ADR 0032 raised the same conflict.
- **Length and [ADR 0027](0027-tiers-of-play-and-timescales.md).** That record has a medium game
  last about 6 hours, with about 1.5 of them at the settlement tier. Here a game takes 2. Is
  this the whole game, or the town-building part of it?
- **Number of goods and [ADR 0007](0007-design-pillars.md).** Pillar 4 wants few goods, and that
  record rejects many goods and production chains. The demo has eleven goods for two
  classes, some with chains. ADR 0032 raised the same conflict.
- **Decrees and [ADR 0032](0032-core-gameplay-loop.md).** That record wants to find the fun first
  and automate later. Here decrees are the main way to play from the start.
- **Forests and [ADR 0025](0025-deforestation-and-forestry.md).** There, cleared forest is gone
  and timber can run out locally. Here trees aren't depleted, which agrees with ADR 0022's
  sources that never run out. But hunt does run out here.
- **Workers and [ADR 0026](0026-scale-time-and-units.md).** There, players command units of
  workers who walk to their work. Here people have jobs in buildings, and aren't moved about.

## Alternatives considered

- **Modelling every pop individually:** rejected. It costs more as towns grow, and most pops
  are alike. The first version of the demo did this and was changed to groups.
- **Managing individual people and buildings:** rejected as the main way to play. It takes too
  long for a 2-hour game.
- **Pops dying when their needs aren't met:** rejected in favour of leaving, which creates
  refugees.
- **A trading post before anybody moves in:** tried and dropped for now. It held villages back too early.
- **One village per country:** rejected. One per parcel gives each its own resources and a reason to trade.
- **Using the deposits of world generation as resources:** rejected, so that each resource can have its own rule.
- **Salaries by class:** rejected in favour of salaries by job, which let the player steer who does what.
- **Workers living on what they sell,** with a tax on sales: rejected. A glut left them without income and shrank the
  whole economy.
- **A higher price floor to protect farmers:** not needed once the treasury pays salaries. The floor was lowered from 0.25
  to 0.10 coins so that gluts can be sold off.
- **Set places for new villages:** replaced by letting the player choose.

## Open questions

1. What are **shenanigans**, and how likely are they?
2. What happens to **refugees**: where do they go, and can other towns take them in? The demo has a first answer (see "Refugees" in its README).
3. How does **disobedience** to decrees work?
4. Which decrees and laws are there?
5. What else does a **house** do, besides housing a family and what its yard or workshop gives?
6. Is **water** a need of its own? It is among the things people can't live without, but no
   class lists it.
7. Which **animals** are kept, and do they give more than meat? Is 3 grain for 1 meat too dear?
8. How high is the education cap of **universities**?
9. Can pops lose literacy?
10. Which buildings besides farms, orchards and animal farms are built automatically?
11. Does sending goods take people, and are there **standing trade routes**?
12. Can people **move between villages**?
13. How does a village that is **stuck** without food or firewood recover?
14. What are the final numbers: wood costs, how quickly needs wear off, and how long people
    hold out before leaving?
