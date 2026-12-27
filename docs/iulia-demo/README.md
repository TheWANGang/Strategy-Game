# Iulia's town-building demo

A playable demo about running a small medieval town: give people jobs, put up buildings, and
keep everybody fed, warm and happy. It is being built towards a **full vertical demo**.

This describes the demo, not the finished game. What was decided along the way, and why, is proposed in
[ADR 0041](../adr/game-design/0041-town-building.md). Nothing here binds the rest of the project.

- [Run it](#run-it)
- [How to play](#how-to-play)
- [Where it stands](#where-it-stands)
- [The design](#the-design)
- [Open questions](#open-questions)
- [For developers](#for-developers)

## Run it

**[Play it in the browser](https://thewangang.github.io/Strategy-Game/main/)**: it needs WebGPU, so a recent Chrome or Edge, or Safari 26. Running it
yourself is faster:

You need [Rust](https://rustup.rs) and a graphics card with Vulkan, Metal or DirectX 12. From the
root of the repository:

```bash
cargo run --profile fast --manifest-path apps/game/Cargo.toml --features net
```

The first build takes a few minutes. `--features net` is for playing together. The game opens on its main menu, where a
new game lets you choose the world.

To build the browser version yourself, see the
[viewer's README](../../apps/game/README.md#run-locally).

## How to play

**You start with a band of 8 settlers** in a world you choose under **New game**. Click the ground to send them. They carry food and
wood, and see what the land has as they go by. **Settle here** shows the village there would be, and
founds it if you like it. Some places have water for boats, and most do not.

You can play for secret ambitions: press the cards by the clock, and keep two of four. The first to fulfil both ends the game, and
a bell rings whenever anybody fulfils one. Six of the twelve cannot be fulfilled yet,
and say so, so the game does not ask you to. The full larder, The old village, The lettered town, The long line, The full market and The quiet hand can.

The game is played in slow real time: a day takes 10 seconds, a season two minutes, and nothing asks you to hurry. You can pause
whenever you like, and give orders meanwhile, or let time go 3 or 10 times as fast.

- **Each season leaves a report** on what changed and what needs you. It waits by the clock until you click it or the date.
- **When something new goes wrong,** or gets so bad that people will leave, time slows down to 1×.
- **You can step away.** If you touch nothing for two minutes, the world goes on while all is well. As soon as something goes wrong it stops and
  waits. When you are back, a report says what you missed. In a window or tab that is hidden the world stands still.

Or play by turns, under Settings. Then nothing moves until you press **Next turn**; the days go by at the
speed you choose while you go on giving orders, until they are over or you press **End turn**, which lets the rest go by in a
moment. A turn can be anything from 4 days to a year, and ends with the same report.

**Playing with others.** In the main menu, press **Play together**, say what you are called, and open a lobby. Send the others the link, choose
the world, and press **Set out** when all are ready. There is room for 8. You are all in the same world from the start, each with a band on
land of your own a few days' walk from the others, and see each other walk. Others can still join later by the same link. Whoever opened the
lobby has to have the game in front for the first ones to get in.

- You share one clock. It goes as slowly as the slowest of you wants, and stands still while one of you has paused.
- You see each other's towns on the map, but not how they are doing: that is their own affair. NPC villages are open to all.
- You can send each other goods. If you settle within reach, a road joins you. By boat, you both need a dock.
- **Players**, by the clock or in Settings, lists who plays, who is here and how many towns they have.
- If one of you steps away, the world goes on for the others.
- Each of you keeps your own game. When one leaves, also the one who opened the lobby, the others play on. Their villages stay theirs and look after themselves, and **Continue** brings you together again.
- Not yet: seeing each other's boats, and people who move from one of you to the other. Two who settle in the very same moment get no road between them.

Your village begins with the 8 of them, 2 houses and what they carried. Later you can found
more in the parcels around it. A neighbour of 48 people lives next door from the start. It is not yours, but
its merchant is already in your village.

| Control | Does |
|---------|------|
| Enter | By turns: start the next turn, or end this one |
| Space | Pause and go on |
| 1 / 2 / 3 | Speed: 1×, 3×, 10× (by turns 1×, 2×, 3×, 5×, with 4 too) |
| A tab on the left | Open its window, or close it. Drag a window to move it |
| B, or the arrow on the drawer | Fold the buildings away, or out |
| V, or one of your towns' banners at the top | Go to the next town, or to that one |
| Click a town from far off, or the map | Go there |
| R | Back to the middle of this one |
| M, or the buttons by the map | A view of the map: resources, soil, people, wants, waterways, and borders once there are two towns |
| C, or the cards by the clock | Choose your two ambitions, or look at them |
| Click a building in the drawer, then a marked plot | Build |
| Right-click or Esc | Put the tool away |
| The cog by the clock | Settings: the interface's size, its style, ending the demo |
| Drag, right-drag, scroll | Pan, rotate, zoom |

The tabs on the left are People, Work, Stores, Merchants and Chronicle. A guild hall adds one. The buildings are in the drawer
below them. The panel over them is about the town in the middle of the view, and everything takes that town's style, which for
now goes by its climate. Zoom out and it sums up all your towns, and the tab
Balance sheet shows what each earns, who lives there, how many can read and how happy they are. The other tabs have a row for each
town there. Click a town's name in any of them to go there. Go close to land where nobody lives, and a card says what is
there and which towns a new one would be joined to.

On a narrow window, as on a phone, all this is in a ledger on the right instead, which L folds away. T, or "All" in it, has all your towns
on one page, once you have two.

- **Put up buildings, and people staff them.** Each opens posts; + and − open more or fewer. People pick jobs
  themselves: the best paid of what is open to them. Those without one gather their own food and wood.
- **You pay everybody who works,** and get what they spend at the market. Once a week salaries follow prices by themselves, so people
  go where something is short. Drag a salary to set it yourself, and tick "auto" to let it go again.
  Tick "subsidy" to have a job always pay enough to fill its posts, which suits priests and teachers.
- **Growing too much is no disaster:** farmers keep their jobs and get enough to live on. Food just gets cheap, so you
  earn less from it, and some goes bad.
- **Get ready for winter.** Homes burn twice the wood then, and fields give half. Autumn gives the most grain and fruit: store it.
- **Keep food cheap.** Prices rise when a good runs short and fall when it piles up. When food is dear, people have less
  left for what they want, and ask for more pay. More food, or food sent from another village, brings the price down.
- **Watch the treasury.** If it runs dry, people are paid in part and start to quit: close posts, lower the salaries you
  set, raise the savings tax, or have more for people to buy.
- **To grow,** build a house and provide one want: a second kind of food, a church with priests, or a
  trading post.
- **To make people happy,** provide three wants: a trading post, a church with priests, and a second
  kind of food. Or cider: a press makes it from fruit.
- **Watch the slips under the clock.** They say who goes short of what, and when they will leave. The
  Chronicle has them all. If
  in doubt, close some posts: those without one feed themselves.
- **For a second kind of food,** plant an orchard where there is fruit, or get meat.
- **For meat,** hunt where there is hunt, fish from a dock (build it on a marked shore, then click it and choose a stretch of sea), or keep animals. Hunting brings in the
  most, but the game can run out for good: take hunters off when the Chronicle warns of overhunting.
- **Build houses on large plots.** With "House" in hand, pointing at a plot says how much land is left for a yard.
  A household grows vegetables, keeps a few animals or plants fruit trees there, by what the village lacks. Click the house to
  choose for it.
- **Put a workshop behind a townhouse.** Click the townhouse and choose a brewhouse, a smithy or a craft shop. It takes less wood
  and stone than a building of its own, and no plot, but has room for only one worker.
- **An animal farm** turns 3 grain into 1 meat. Animals only get
  the grain that is left once 5 days' worth is put by for people, so they need a good surplus.
- **To get townsfolk,** make peasants happy where a church teaches. Once one of them can read, the Chronicle
  says so. A quarry gives stone, in any parcel that has it. With 4 stone and 4 wood, pick
  "Townhouse" and click a house. The happy who can read become townsfolk in it.
- **Out of plots?** Townsfolk can urbanise a field: press "Urbanise" and click one that is marked.
- **For the townsfolk's own buildings,** you need one townsperson, in any of your villages. Brewers,
  crafters and smiths have to be townsfolk. A parcel without stone or iron can be sent some from another.
- **People may ask to live with you.** Those who had to leave their homes, in your towns, at a neighbour's or far away, wait at the
  gates for 12 days. A card asks whether to take them in, give them food for the way or turn them away. It also sets a rule for all your towns,
  which the page of the people has too.
- **To found a village**, save up 320 grain and 240 wood and have 8 people idle. Then press "Found a
  town". The parcels next door are coloured: green has room for a village, yellow is a tight
  fit, and red has hardly any. Point anywhere in them to see the streets, plots and fields there would be, with
  places for docks in blue, and click to found it there. The rings mark good places.
- **Merchants trade for you.** One comes from your neighbour, and one with every village you found. They buy what one village can do without and
  sell it where it is dear, so let each village make what its land is good for.
- **To send goods** yourself to another village, build a trading post, then use the buttons on the
  page Merchants. They leave at once and arrive some days later. Only the sender needs a trading post. A road carries
  only so much a day: the rest waits, and you can call it off.
- **To keep a village stocked,** press Keep beside a good. What is lacking there then leaves every morning, as far as
  you can spare it. Press + or - to keep more or fewer days' worth. Whoever keeps your page Merchants sets up such routes too.
- **To have goods brought,** ask for them on the page Merchants, whether your village has any or not. The next merchant who can
  loads them first, and you pay a little more than they cost.
- **Your neighbour asks for goods too.** Send them from a trading post, and you are paid when they arrive.
- **To have somebody run things for you,** build a guild hall. Three people come forward: choose one, then hand them any page. They say what they mean to do some days before. Press "Not this" to strike it out, or take the page back.
  Tell them what to work towards, if you like: more people, goods or money, or happier people.
- **To settle across the water,** build a dock, then choose Found a town. Good shores are marked "By boat". Your settlers
  build a boat and sail there. Build a dock in the new town soon: until then nothing can be sent there.
- **A mayor founds the next village.** Whoever keeps every page of a town hall is its mayor. When 48 people live there, or the town has no plots left, they pick a
  place next door and send 8 settlers ten days later. A card asks whether they should go now or stay here. One of the
  settlers leads the new village: they build a guild hall and keep it, until you take a page back.
- **To look after several towns,** zoom out. Work tells how long food and wood last in each, and on The Hall you say what each
  should work towards.
- **A mayor can govern other towns.** Zoom out, open The Hall and choose a governor under a town that has a guild hall. It is
  then run their way, and so is every village founded from it. In time their hall grows another range.
- **To want something of all towns at once,** decree it there: food in store, more houses, a church for each, lower taxes and
  more. Up to three hold at a time. What you set by hand, or ask of one town, counts for more.
- **Every town but your first has a view of you.** The page of the people says how loyal it is and why. One that is let down for long drags
  its feet, then says some turns ahead that it will leave. It then looks after itself, and still trades. Send it goods and keep your
  own people happy, and it may ask to come back.
- **A kingdom builds great works,** which all its towns carry together. Begin one on the page of the halls, for all towns.
- **From ten towns your kingdom has regions,** each ruled by a governor from its own capital. See to them under the choices for
  your kingdom: a restless one warns you, then rises, and all its disloyal towns leave together.
- **To choose where to settle,** open the resources on the map. Every parcel shows what it has, and what none of your towns has
  yet is ringed in gold. Click a resource on the card to see only where there is some. The other views show how many people live
  where, what each town asks for or runs out of, and which rivers and lakes a small barge could use. Nothing sails on them yet:
  the limits, in [`waterways.rs`](../../apps/game/src/waterways.rs), are first guesses. On a phone the buttons are under the clock, while the ledger is folded away.
- Zoom out to see each village's name, with how many live there and how happy they are.
- A town's banner has a red mark when life there is too hard.
- Hover over things for their numbers.
- To hide the names on buildings, press the signpost by the clock, or N. Pointing at a
  building still shows its name.

## Where it stands

| Part | State |
|------|-------|
| Peasant tier: all its buildings and their jobs, with a dock and an orchard | Done |
| Needs, wants and the four stages of happiness | Done, except wine and mead, shenanigans, and warmth by temperature |
| Seasons | Firewood, fields and orchards follow them. So does the world: leaves, crops, grass, and snow where it is cold enough |
| Basic education, priests and teachers teaching themselves, work speed from literacy | Done |
| Population as groups | Done |
| Farms, orchards and animal farms built automatically, with a toggle | Done |
| Yards behind houses with land to spare | Done: food, and workshops behind townhouses |
| Money: a market, savings tax by class, salaries by job, by hand or automatic | Done |
| Prices that follow supply and demand | Done |
| Food that goes bad | Done, but not on the road |
| People choosing their jobs | Done |
| Decrees and laws | Ten decrees for all towns, three at a time, where somebody looks after the page. Laws are not started |
| Refugees | Done: they walk to other towns, some come from afar, and you say who may stay |
| Townsfolk tier: townhouses and all its buildings, jobs and demands | Done, except wine and mead |
| Schoolhouses | Done |
| Urbanised fields | Done |
| Clerics, universities | Not started: only teachers get a high education, by themselves |
| Guild hall, its keeper and the town hall | Done, up to governor |
| Loyalty: towns that leave and come back | Done. Rival realms and battles are not started |
| The crown, its council and its borders | Done, from five towns |
| Regions, risings, the royal hall and the palace | Done, regions from ten towns |
| Great works: roads, a granary, a cathedral | Done, one at a time in a kingdom |
| Towns whose mayors found more, and a ledger of all of them | Done |
| Founding villages in the parcels around | Done |
| Sending goods between villages by road | Done, one load at a time |
| Merchants who trade between villages | Done |
| Villages asking for goods | Done, for your villages by hand or by their keepers, and for the neighbour by itself |
| A neighbour that runs itself | Done, one, next to the first village |
| Resources of parcels | Fish, hunt, fruit, stone and iron |
| Standing trade routes | Not started |
| Production chains | Cider, bread, beer, crafts and tools |
| Fertility | Done: poor, fair and rich soil by parcel. Soil that wears out or is improved is not started |
| Animal husbandry | Done, for meat only |
| Villagers on screen matching the population and its jobs | Done: one for each person, at their own job. Whoever changes job or house is somewhere else at once |
| Building graphics | Placeholders |
| Interface | Barebones on purpose |
| Saving | Done: the game saves itself |
| Multiplayer | Two players in one world, each from their own band of settlers on |

## The design

A **pop** is one person in the simulated population.

### Overview

This is a logistics, town-building and management game. It should be completable in **2 hours**,
so most decisions are made at the macro level through **decrees and laws**, rather than by
managing individual people or buildings.

- Players set decrees such as "build 10 more houses" or "expand wood production" instead of
  doing these things by hand.
- The existing parcel system is great for this, as it already lets towns grow organically.
- Villagers follow decrees perfectly for now. In the future there should be a system for
  **disobedience**.

The short-term goal is to keep people happy, by providing goods and services according to their
needs. A pop that is satisfied enough and has access to education can rise in class, which lets
it take more advanced jobs.

### Needs, wants and happiness

- **Needs** are what pops can't live without: food, water, shelter, warmth. Without them pops
  **leave, creating [refugees](#refugees)**. Pops whose needs are met never leave.
- **Wants** are luxuries. They raise happiness and let pops advance in class. They differ by
  class.

Each demand can be met by several goods or services. Classes differ in how many different ones they
ask for. With fewer than that, the demand is met in part; with more, it is still met just once, and
all of them are used equally.

| Demand | Met by | Peasant | Townfolk | Cleric |
|--------|--------|---------|----------|--------|
| Food (need) | Grain, fruit, meat, bread | 1 | 2 | 1 |
| Warmth (need) | Wood, by the house | ¼ | ⅛ | ¼ |
| Shelter (need) | A home | – | – | – |
| Varied food (want), once the need is met | As for food | +1 | +1 | +1 |
| Community (want) | Church, alehouse | 1 | 2 | 1 |
| Drinks (want) | Beer, cider, wine, mead | 1 | 2 | 2 |
| Connection (want) | Trading post | 1 | 1 | 1 |
| Crafts (want) | Workshop | 0, but enjoys 1 | 1 | 0 |

In the demo so far, for peasants:

- Each eats 1 food a day to live on and 1 more of another kind if there is any, 2 in all. Everybody
  is fed before anybody has a second kind.
- Each home of 4 burns 1 wood a day, but for [the season](#seasons), whatever the temperature.
- Each has 1 cider or beer a day, if there is any.
- They do not ask for crafts, but enjoy 1 a day: that makes them up to 5% happier, and nobody is less happy without. They
  spend up to a tenth of the money they have left on them, so everybody buys when crafts are cheap and few when they are dear.

And for townsfolk:

- Each eats 2 different foods a day and 1 more of the third kind, 3 in all. With one kind only, the need is half met.
- Eight of them burn 1 wood a day, but for the season. Whatever there is too little of, townsfolk get theirs first, then peasants.
- Each has 1 beer and 1 cider a day. With only one of the two, the want is half met. Everybody has a first drink before anybody has a second.
- A church and an alehouse each give half of the community they want. Peasants are content with either.
- Each takes 1 craft a day.

With all needs supplied a pop has **35%** happiness. Wants fill the rest.

| Stage | Happiness | Effect |
|-------|-----------|--------|
| Happy | 75–100% | Rises to higher-class jobs and gains literacy, if there are slots available |
| Content | 50–75% | None: the default level |
| Unhappy | 25–50% | −10% work speed |
| Rebellious | 0–25% | −20% work speed, and a chance of causing **shenanigans** |

While there is a bed to spare somebody moves in every 6 days, every 3 where people are content and every 2 where they are happy.
Nobody comes where people lack what they cannot live without. So a plain village grows slowly, and seeing to any one want makes it grow
twice as fast.

### Refugees

Where life is too hard, one person leaves a day. They no longer disappear:

- **They go together.** Those who leave a town within 6 days walk the roads to the town where life looks best: by happiness,
  free beds and how near it is. A neighbour takes in as many as it has beds for. They keep their class, schooling and money.
- **From afar:** from the third year on, three winters in five drive some people to one of the player's towns, on the first day
  of spring. They are 3 to 6 at first and up to 12 later, a few of them can read, and they have 5 coins each.
- **At a town of the player's** they wait 12 days. Nobody else is kept from moving in meanwhile.

| Answer | What it does |
|--------|--------------|
| Take them in | All stay, also those there is no bed for. Too few homes make everybody there unhappy, and in the end people leave again |
| Send them on with food | 5 food each. They try the next town |
| Turn them away | They try the next town. All the player's towns are 2% less loyal, and the one they left 5% |
| None | As many as there are free beds for stay, and the rest go on |

- **A rule for all towns** can say so once and for all: ask, up to the free beds, or nobody.
- Those who find no town to go to leave the land for good.

The numbers are first guesses, in `refugees` in [`balance.rs`](../../crates/sim/src/town/balance.rs).

### Seasons

A game begins in spring. A season has 12 days, and changes two things:

| | Spring | Summer | Autumn | Winter |
|---|---|---|---|---|
| Wood a home burns a day | 1 | ½ | ½ | 2 |
| What farms, orchards and gardens give | 1× | 1× | 1½× | ½× |

- **A year comes to the same** as if there were no seasons. What changes is that there has to be enough in store by the end of
  autumn. Hunting, fishing, animals, woodcutting and an orchard's wood are the same all year.
- **Those without a job** gather what they need in winter too.
- **Prices, keepers, merchants and routes** go by the weeks ahead, not by today. So firewood gets dearer before winter comes, and
  keepers put more by.
- **From autumn on** a note says if food or firewood will run out before the winter is over.
- **Pay:** a fire costs more in winter. Automatic salaries see to that before it begins. One you set by hand may be too low then.

The numbers are first guesses, in `season` in [`balance.rs`](../../crates/sim/src/town/balance.rs).

### How long a game takes

A game is meant to fit in an evening: about 900 days, which take two and a half hours in real time at 1×. By turns of a season that is
75 turns at two minutes each. A turn here is a season of 12 days. A player who opens sensibly, hands everything over
and refuses nothing gets this far, on land with room for all of it:

| Stage | Turn |
|-------|------|
| Somebody keeps the guild hall | 6 |
| A mayor | 10 |
| A second town | 21 to 26 |
| Five towns, enough for a crown | 38 to 43 |
| Ten towns, enough for regions | 55 to 58 |

After a change to the numbers, `cargo test --release -p sim a_game_fits_in_an_evening -- --nocapture` measures this again. The turns wanted
are at the top of [`pace_tests.rs`](../../crates/sim/src/town/pace_tests.rs).

### Money

A command economy: the player's treasury owns every good and pays everybody who works.

1. **The market:** people buy what they need first (food, then wood), then what they want (another kind of food,
   drinks, crafts), as far as their money goes. One of anything has a price, as does a home's wood for a day,
   which those who share it split. They eat and drink more of the kinds that are cheap. The money goes to the treasury.
2. **Prices** are each village's own. All start at 1 coin, which is what a good is worth when there is enough for 30
   days of what people would buy and workshops use. With half of that it is worth twice as much, with twice of that half.
   What the idle gather for themselves counts as wanted. A price moves towards that by 2% a day at most, and stays
   between 0.10 and 3 coins.
3. **Salaries** are set by job and paid each evening. Each is automatic until the player sets it, and can be made so again:
   - What an automatic salary pays follows the price of what the job makes: at 1 coin, twice what people ask for.
   - It changes once every 7 days. Nobody quits in between because living has become a little dearer.
   - Priests, builders and bartenders, who make nothing that has a price, get 4 coins, and teachers 8.
   - It is always a fifth more than living costs, however much there is of what they make, so that it still does when
     something gets dearer during the week.
   - While the treasury holds less than 20 days of salaries, automatic ones come down towards that.
   - A job can be **subsidised** ("subsidy" on the page Goods & Work). If it has empty posts and nobody idle to fill them, or another job
     could draw its people away, its automatic salary goes 0.10 above that other job's. It rises the same day, and comes
     down with the others once a week. This cannot get people a job they are not able to do, or keep them where there
     is no food or firewood to buy. Subsidised jobs do not outbid each other. Setting a salary by hand ends it.
   - One the player sets is the same in all villages, and so is a subsidy. Automatic ones follow each village's own prices.
4. **Savings tax** takes a share of the money people have left each evening, set by class (5% to begin with).

- The treasury starts with 500 coins and is shared by all your villages. The neighbour has its own. Everybody comes with 20, and
  takes what they have if they leave. No other money is made or lost, so a growing village gets its money from newcomers.
- **What people ask for:** peasants 1.25 a day and townsfolk 2.25, or what their food and firewood cost
  a day if that is more. Each level of education adds 0.50. Of those who get less, one in ten quits each day.
- **Choosing a job:** the idle take the best paid of the open jobs they may do, and of those that pay the same the one
  that makes what is dearest. One person a day leaves a job for one that pays more.
- Nobody takes a job while there is no food or no wood to buy, unless the job makes some.
- A new building opens all its posts, but a quarry or an iron mine only 3 of its 10, as each costs a salary.
- Builders are paid even with nothing to build. Close their posts to save the money.
- **If the treasury runs dry,** everybody gets the same part of their salary, nobody is taken on, and one in ten
  quits each day until all are paid in full.

### Food that goes bad

Each day 0.5% of the grain in stock goes bad, 2% of the fruit and the meat, and 4% of the bread. So stocks stop growing by themselves: where
10 more grain is grown than eaten each day, there will never be more than 2,000. Drinks keep, so pressing fruit and
brewing grain saves what there is too much of. All other goods keep too, as does food on the road between villages.

### Literacy

A pop's literacy rises if it attends an **education centre** and is happy enough. Each kind of
centre has a cap on how many people it can educate in its local community. For churches it is
10%: at most 10% of a congregation becomes literate. For schoolhouses it is 50%, and those beyond
what it takes to serve everybody teach the other half. So with twice the schools the whole village can read.

| Level | Means | Gained through |
|-------|-------|----------------|
| Illiterate | The default | – |
| Basic education | Functional literacy | Schools and churches |
| High education | Literate, and knows a lot about the world | Universities. For now, teachers by themselves |

Each level above illiterate gives **+10% work speed**, whatever the job.

### Classes

| Class | How pops join it |
|-------|------------------|
| **Peasant** | Starting class |
| **Townfolk** | From peasant, with basic education and Happy |
| **Cleric** | From any class, with high education and Happy |

What each wants is in the table [above](#needs-wants-and-happiness). Houses of townfolk are upgraded to **town houses**, which house more people.

### Supply

- Goods and services are produced by jobs in buildings.
- **Production:** some goods are primary and need nothing first. Others will have complex
  production chains.
- **Job requirements:** some jobs require a level of literacy or a class.
- **Service buildings** can use up resources.
- **People without a job** gather just enough for their own basic needs. Those who go hungry or cold in a job quit and
  do the same. The game should not
  require a very specific build to start.

### Jobs and buildings

Compared with other strategy games, some buildings are also built automatically when demand for
a job grows, with a toggle for each village.

Inputs and outputs aren't final. Outputs are for a day, fully staffed; with fewer people a building does
its share.

**Peasant tier**

| Building | Provides | Jobs required | Output | Building cost |
|----------|----------|---------------|--------|---------------|
| **House** | A home for a family of 4 pops | – | – | – |
| **Animal farm** | Meat | 2 herders | 10 meat, for 3 grain each | A bit of wood |
| **Woodcutter's hut** | Wood | 2 woodcutters | 10 wood, in proportion to the trees around it | – |
| **Farm** | Grain | 4 farmers | 18 grain, by [the soil](#resources) | A bit of wood |
| **Orchard** | Fruit, and some wood | 4 tree keepers | 12 fruit and 4 wood, however wooded the land is. Needs fruit | A bit of wood |
| **Huntsman's cabin** | Meat | 3 hunters | 20 meat, in proportion to how few buildings are around it. Needs hunt, and uses it up | – |
| **Dock** | Meat, once its boats are sent out | 2 fishers | 10 meat, less from further off. Needs a shore with water that carries boats | – |
| **Church** | Church, and basic education | 2 priests, with basic education | Serves 50 pops; educates 10% of them | A moderate amount of wood |
| **Trading post** | Trading post | – | Serves the whole village | A lot of wood |
| **Quarry** | Stone | 10 diggers | 40 stone. Needs stone, and takes a field | 60 wood |
| **Cider press** | Cider | 2 cider makers | 40 cider, for 1 fruit per 4 | 60 wood |
| **Guild hall** | A keeper ([below](#the-hall-and-its-keeper)) | – | One to a village | 60 wood |

- **Woodcutter's hut:** trees aren't depleted in the simulation, but showing them being cut and
  replanted would be nice.
- **House:** on a plot with 150 m² or more to spare behind it, the household has a **yard**: vegetables (counted as
  grain), animals (meat, for 3 grain each) or fruit trees (where there is fruit). For each 100 m² it gives 0.5 grain, 0.2 meat or
  0.4 fruit a day, up to 400 m², into the village's store. It takes 30 days to grow and nobody's job, but gives less
  where there are fewer people than beds. Households choose by themselves, one every 5 days: vegetables while there is less than
  10 days' grain, and otherwise whichever of fruit and meat there is least of. What the player chooses stays. So does the yard
  when the house becomes a townhouse.
- **Townhouse:** on such a plot it can have a **workshop** instead of the yard, if the player chooses one: a brewhouse (20 beer a
  day), a smithy (5 tools) or a craft shop (15 crafts). It costs 20 wood and 20 stone, is ready in 30 days without builders, and
  has a place for one worker, who takes what a worker in the full building does. The size of the yard makes no difference.
  Households never start one by themselves. What was paid is not given back when it goes.
- **Farm, orchard, animal farm:** placed automatically if more people are needed there.
- **Church:** if a priest is requested and no pop with basic education is available, pops
  educate themselves to fill the role, one at a time.
- **Village centre:** every village has a market in the middle from the start: stalls round the well
  and the fire. It is only for show, and people without a job stroll about it. The need for a
  trading post still takes the building.
- **Cider press:** fruit is kept from it only if there would be less than 5 days' food without.
- **Trading post:** lets the village send goods to others ([below](#villages-and-trade)), and will be
  expanded in the future.

**Townsfolk tier**

Open for good, in all villages, once one townsperson lives in any of them. The townhouse comes
sooner: as soon as a peasant there is happy and can read.

| Building | Provides | Jobs required | Output | Building cost |
|----------|----------|---------------|--------|---------------|
| **Townhouse** | A home for 8 pops | – | – | 4 stone, 4 wood, and a finished house |
| **Bakery** | Bread | 2 bakers | 24 bread, for 1 grain per 2 | 60 stone, 60 wood |
| **Brewery** | Beer | 2 brewers, townsfolk who can read | 40 beer, for 1 grain per 4 | 60 stone, 60 wood |
| **Alehouse** | Community | 2 bartenders | Serves 70 pops, of those who have a beer or cider that day | 60 stone, 60 wood |
| **Workshop** | Crafts | 4 crafters, townsfolk who can read | 60 crafts, for 1 stone and 1 wood per 10 | 60 stone, 60 wood |
| **Iron mine** | Iron | 10 miners | 20 iron. Needs iron, and takes a field | 60 wood |
| **Blacksmith** | Tools | 2 smiths, townsfolk who can read | 10 tools, for 1 iron each | 60 stone, 60 wood |
| **Schoolhouse** | Basic education | 2 teachers, townsfolk with a high education | Serves 50 pops; educates 50% of them, or all with twice the schoolhouses | 20 stone, 60 wood |
| **Urbanise** | 5 to 6 small plots in a field, as a rule | – | Turns a field into a paved lane with small plots along it, for any building that stands by a street | 40 stone |

- **Townhouse:** made out of a house, which is lived in all the while. Happy peasants who can read rise
  by themselves when there is room in one, and keep their jobs. Anybody can live in any house, and
  townsfolk never go back to being peasants.
- **Tools** double what farms and quarries make. Each that is worked in wears out one a day, farms first.
- **Bakery:** bread is one more kind of food. Townsfolk want three, and without fruit there are only grain and meat. Anybody can
  bake. Bakers get only the grain that is left when 5 days' worth is put by, after the animals and before the brewers. A keeper
  builds one when townsfolk miss a third kind, and another only once bread runs short.
- **Alehouse:** it needs beer or cider in the village, but no more is drunk because of it: people have
  their drink there and not at home.
- **Brewers and crafters** get only the grain and wood that is left when 5 days' worth is put by for people, as animals do.
- **Urbanise:** the small plots can be built on once the lane is finished. It can only be demolished once nothing
  stands on any of them, and is a field again then. The stone is not given back. Not every field can be urbanised: over
  a third are too small, too steep or have no way in from a street.
- **Schoolhouse:** if a teacher is requested and no townsperson with a high education is available, one who
  can read educates themselves to fill the role, one at a time, in 20 days. Each teacher then teaches one
  happy pop at a time to read, also in 20 days. A church still teaches 10% of the pops the schools have no
  place for.
- **Stone** and bricks are one good.

Clerics will be described later.

### The hall and its keeper

What is decided, and why, is proposed in [ADR 0043](../adr/game-design/0043-the-hall-and-its-keeper.md).

- Three people come forward when a guild hall is finished, each with two traits. The first trait often goes with their job. If nobody
  is chosen, others come forward every 30 days.
- The keeper looks after the pages they are handed. They plan one thing at a time on each, do it 4 days later, and then rest from that
  page for 5 days, or 2 once the hall has a room for it.
- A room takes 48 days of looking after a page. With all four the hall is a town hall, and its keeper is mayor while they have every page.
- What the player strikes out, sets or takes down on a page they look after is left alone for 60 days.
- Letting the keeper go gives every page back, and others come forward.

The player can give the keeper an aim, on top of what they are like:

| Aim | What they do |
|-----|--------------|
| More people | Houses first, more beds kept free, three buildings at once, not two |
| More goods | The same, and a quarry, a schoolhouse, and what makes drinks, crafts and tools |
| More money | 30% more savings tax, houses, and one builder while nothing is going up |
| Happier people | Company, varied food, drinks and crafts first, and 1% savings tax |

| Trait | What they do |
|-------|--------------|
| Thrifty | 10% savings tax, not 5%, more in store, luxuries later |
| Stone-minded | A quarry early, townhouses as soon as may be |
| Devout | Church and school before trade |
| Fond of trade | A trading post and workshops first, less in store |
| At home in the woods | Few woodcutters' huts and hunters, fields left as they are |
| Restless | More houses, and three buildings at once, not two |
| Open-handed | 1% savings tax, an alehouse early |

### Loyalty

Every town but the first, or the capital of a kingdom, is somewhat loyal, from 0% to 100%, and starts at 70%. What counts for and against the player adds up to where it is
going, and it follows by up to 0.5% a day upwards and 0.3% downwards. The numbers are in `loyalty` in
[`balance.rs`](../../crates/sim/src/town/balance.rs).

| Counts | How much |
|--------|----------|
| Any town, to begin with | 45% |
| Happiness | 0.7% for each percent above 50%, and 1.4% against for each below |
| Food, warmth and homes | Up to 50% against, for whichever is met worst |
| Savings tax | 2% against for each percent above 5%, up to 30%; 1% for each below |
| Distance by road from the first town, or the capital | 6% against for each kilometre beyond 1.5 km, up to 25%. Half of it from a governor's town, if that is less. A kilometre of cart road counts as half of one |
| A governor | 10%, 5% more once their hall has its range, 4% more if open-handed, 3% less if thrifty |
| Decrees | 3% for each that saw to something the town has; 8% against "No more villages" where there are no plots left |
| Goods sent there that it was short of | 1% for 20 goods, up to 15%, forgotten little by little |
| What the council decided | Up to 20% either way, forgotten by 0.1% a day |

- **Below 40% it drags its feet,** until it is back at 45%: it heeds no decrees, half its tax stays there, and keepers rest 12 days between things.
- **Below 25% it says it will leave,** in four turns and no less than 48 days. No day counts on which its loyalty grows, and from 30% on it stays.
- **Once it has left** it takes its share of the treasury, up to 1,500 coins, and its keeper sees to everything. It thinks of the player from 35% on, by how
  much happier people are in the player's towns, by goods sent that it was short of (1% for 10, up to 30%) and by distance. From 60% on it would come back, and does when the player says so.
- **The player's towns together** are a town, and from two on a confederation. A kingdom takes [a crown](#the-crown).

### The realm

One town is a town, two or more are a confederation, and a crown makes them a kingdom. When it changes for the better a screen goes across the whole window and the game
waits; so it does once when a crown could be raised. The same screen has all that can be chosen for the towns together, and opens again from Settings, from the page of
the halls for all towns and, on a computer, with the heart beside the clock. Settings also say what the next step takes, and which version of the game it is.

| Choice | From | What it does |
|--|--|--|
| Name and colours | Confederation | Over the ledger and on the banners. On the map only a kingdom has one colour |
| Dues: light, usual or heavy | Confederation | Towns pay 25% less of their tax, and it counts 4% for the player, or 30% more, and 8% against |
| Food: each its own, or shared | Confederation | Carts go by themselves from a town with 40 days of food to one with less than 8. It counts 3% against the player where there is plenty, and 3% for them elsewhere |
| The border | Kingdom | As below |
| Small matters: the crown's, or the council's | Kingdom | The council settles roads, food, relief and fairs by itself. It spends up to a tenth of the treasury on one. The border and towns that would leave still come before the crown |

The numbers are in `charter` and `council` in [`balance.rs`](../../crates/sim/src/town/balance.rs).

### The crown

Once people live in five of the player's towns, the player can raise a crown: a name, colours and a capital, which can be any town with a guild hall. Its hall
is the council house, it never leaves, and distance counts from there. The first town can leave from then on, if it is not the capital. With fewer than three towns
left the crown is lost. The numbers are in `crown` and `council` in [`balance.rs`](../../crates/sim/src/town/balance.rs).

Borders work differently before and after:

| | Confederation | Kingdom |
|--|--|--|
| Whose | Each town's own | One, the crown's, round all towns and the land that touches two of their parcels |
| Merchants from outside | Come and go freely | Freely, or for a toll of 20% of what they are paid, or not at all |
| A town whose warning is over | Leaves with its land | Is heard by the council first, and can be held back once, for 96 days |

A toll counts 4% against the player in villages that have left, and a closed border 12%. Both kinds of border are drawn on the ground from far off, and there is a view
of the map for them, as woods hide the lines.

**The council** sits once a turn, or once a season in real time, and no more often than every 12 days. Governors and mayors bring what follows from how things are, up to two matters at a time, and the
same not again for 120 days, though a governor asks again after 72. There are two turns, and no fewer than 24 days, to answer. What nobody answers counts 3% against the player in the towns concerned.

| Matter | When | Answers |
|--------|------|---------|
| A road | Two towns next to each other, once in 120 days | Side with one: 6% there, 6% against in the other. Or the crown pays 60 coins a kilometre: 4% in both |
| Food | Less than 8 days of it, where another town has 40 | It is sent by cart: 8%, and 3% against in the other town. Refused: 5% against |
| Relief | Taxes of 10% or more | 3 coins for each person: 8%. Refused: 5% against |
| A fair | 70% happy, nothing else to hear, and none for 480 days | 2 coins for each person: 6%. Refused: 3% against |
| The border | Makers of crafts and tools want a toll, towns that only trade an open border | 8%. Refused: 5% against |
| Leaving | A warning is over | Let go, or held back: 4% against in every other town |
| Home rule | A region's unrest is at 50% | Granted, paid off with coins, or refused, which makes it angrier |
| A wish | A governor or mayor wants something for themselves, see below | Granted: 8%. A gift of 2 coins for each person, more each time. Refused: 5% against, and a grudge |
| A lighter load | A town has a heavy share of a great work | It has a fair one from then on, or thinks less of you |

**Governors want things.** Every governor, and every mayor who is under none, wants something, and what they are like decides what: a great road to their town, a
cathedral in it, to be a warden of the realm, or to govern a town that is now another's. It is told on the page of the halls and with their region. What the player
does for them unasked counts as well.

- **Each refusal is a grudge,** up to three, as is losing a town to another governor or a promised work that is given up. Each counts 3% against the player in all
  towns of that governor, and is forgiven after 240 days, or at once when they get what they want. They then want nothing for 180 days.
- **An able governor is dangerous.** Those who have governed for 48 days, learned it from the keeper before them or are wardens make their region 0.2% more restless a day
  for each grudge, and others 0.1%. With two grudges an able one leads the region when it rises, and only towns that are at least 75% loyal stay.

The numbers are in `wishes` in [`balance.rs`](../../crates/sim/src/town/balance.rs).

**The capital's town hall** can be made into a royal hall in 48 days, for 120 wood, 60 stone and 300 coins: its tower is built higher, of stone, with a turret at
either side. With regions it can become a palace in 84 days, for 200 wood, 150 stone and 900 coins: the hall is built anew in stone and slate, with two more turrets.
They count 2% and 4% for the player in every town, and calm every region. The numbers are in `palace` in [`balance.rs`](../../crates/sim/src/town/balance.rs).

### Laws

A kingdom has room for two lasting laws, and with a palace for a third. People take to one over 96 days, and it cannot be taken back for 240. Who likes a law is told
before it is made. They fall with the crown.

| Law | What it does | Who likes it | Who minds |
| --- | --- | --- | --- |
| Free movement | Every 6 days two people without work go from an unhappy town to the happiest one with beds | Towns at least as happy as the realm, and a market: 3% | Towns less happy by 5% or more: 4% |
| A grain reserve | Each town puts by a fifth of a day's food a day beyond 15 days of grain, up to 30 days. None goes bad, and it is opened when food runs short | Towns with fewer people in food than the realm: 3% | Those with more, and a breadbasket: 4% |
| The rights of guilds | 25% more crafts and tools, 5% less of all else | Towns with more people in workshops than the realm, and a forge: 5% | The others: 2% |
| Local customs | Towns pay 15% less in dues, and regions are 0.1% calmer a day | Towns more than 1.5 km from the capital: 4% | Those nearer: 3% |

The numbers are in `laws` in [`balance.rs`](../../crates/sim/src/town/balance.rs).

### Great works

A kingdom can have one great work under way at a time. It pays the coins at once, and its towns do the rest: they send wood and stone they can spare over the
roads, and some of their people, who do that much less at home. The player says how much of it each town carries: nothing, a fair share (5% of its people) or a
heavy one (15%, and more goods), which counts 6% against the player there. A work goes only as far as the goods that have come.

| Work | Takes | Gives |
| --- | --- | --- |
| A great road from the capital to a town | For each 100 m: 6 wood, 10 stone, 36 days of work, 20 coins | Goods go four times as fast as on a track, 300 a day, and towns along it are nearer |
| A royal granary | 400 wood, 160 stone, 500 days of work, 200 coins | Up to 2,000 grain that does not go bad, sent to any town with food for less than 8 days. It counts 2% in every town |
| A cathedral, out of a finished church | 900 wood, 600 stone, 1,200 days of work, 500 coins | Room for 200 more. It counts 3% in every town |

A granary or a cathedral counts 3% more in its own town. With a fair share from everybody a granary took a scripted player six turns, right after the crown, and
a cathedral about as long some twenty turns later. All three are seen in the world, and rise
there as the work goes on: the granary on the market green, where some stalls make way for it, the cathedral around its church and then in its place, and the
great road in pale paving, a stretch at a time. The numbers are in `works` in
[`balance.rs`](../../crates/sim/src/town/balance.rs).

### Regions

A kingdom with people living in ten of the player's towns has regions, until fewer than six are left. A region is a governor's town, which is its capital, with the towns
given to it. What the capital governs itself is not one. The player can have regions drawn up, the mayors furthest from each other ruling about four towns each, or give
towns to governors by hand. Each has a name, a colour in the view of the borders, and **unrest** from 0% to 100%:

| Counts | A day |
|--------|-------|
| How loyal its towns are | Up to 0.6% either way, from 55% |
| More than a quarter of the kingdom's people | Up to 0.4% more |
| Distance from the capital | Up to 0.3% more |
| How it is ruled | Closely 0.3% less, with home rule 0.1% more |
| A royal hall or a palace | 0.1% or 0.2% less |
| People keep their own customs by law | 0.1% less |
| Its governor bears grudges | 0.1% more for each, or 0.2% if they are able |
| Another region has risen, for 120 days | 0.2% more |
| Time | 0.1% less |

- **Ruled closely,** its towns think 5% less of the player. With **home rule** they think 6% more, but pay half their dues.
- **At 40% it is restless,** which is told among what needs the player, with the days that are left. At 50% it asks the council for home rule.
- **At 100% it rises.** All its towns that are less than 60% loyal, or 75% if its governor leads it, leave at once, and the loyal ones too if it ruled itself. They become villages of nobody's, as any town that
  leaves, and can be won back one by one.
- **A visit** costs 2 coins for each person and takes 20% off. **Another capital** takes 30% off, and the old one minds. Each does so once in 120 days.

A region can also do something for the whole realm. Only one can be each, and people take to it over 48 days:

| It is the realm's | It makes more | It makes less |
| --- | --- | --- |
| Breadbasket | 40% more food and drink | 30% less stone, iron, tools and crafts |
| Forge | 50% more stone, iron, tools and crafts | 25% less food and drink |
| Market | It pays 60% more dues | 15% less of everything |

Wood is made as before everywhere. Goods get to the others by the roads and routes there are. Such a region knows its worth, which makes it 0.1% more restless a
day, and if it rises the realm loses what it did.

A large kingdom is therefore harder to hold than a small one: a single town leaves by itself, but a region takes several. The numbers are in `region` in
[`balance.rs`](../../crates/sim/src/town/balance.rs).

### Animal husbandry

Hunting is limited by the game in the parcel, and fishing to the coast. That leaves husbandry its
place as the dependable source when a town grows. An **animal farm** is much like a farm, but keeps animals: it turns grain
into meat at **3 to 1**.

By the numbers so far that is dear: a full animal farm eats most of what two farms grow, so 10 meat a day take
about 9 people. An orchard gives 12 fruit and 4 wood for 4.

### Resources

Each parcel has its own resources, which decide what a village there can do. Each resource has its
own rule for where it is found, apart from the deposits that world generation puts in the ground.

| Resource | Found in | Allows | Runs out |
|----------|----------|--------|----------|
| **Fish** | The sea; lakes don't count. A parcel shows it if it touches the sea | Fishing from a dock, up to 3 km off | No |
| **Hunt** | Parcels with a large forest: 60 ha or more, some 2 in 5 of them | Huntsman's cabins | Yes |
| **Fruit** | Parcels with warm summers: 15 °C or more on average in the warmest month, some half of them | Orchards | No |
| **Stone** | Parcels with hills: the highest land 80 m or more above the lowest, some 2 in 3 of them | Quarries | No |
| **Iron** | Half of the parcels with mountains (400 m or more), and always the one nearest to where a player starts | Iron mines | No |

**Soil** is not among them, as every parcel has some. It decides what farms and vegetable gardens give, and nothing else:

| Soil | Gives | Found in |
|------|-------|----------|
| Poor | 40% less | Some 1 parcel in 4: thin, sour, wet or cold ground, as in the mountains |
| Fair | As in the tables above | About half |
| Rich | 40% more | Some 1 in 4: deep loam or silt that drains well, where summers are warm |

It follows from the ground that world generation makes: depth, lime, drainage, texture and the warmth of summer. The map has a view of it, and
so do the card of a parcel and that of a farm. On poor soil more people have to farm to feed a town, and grain is dearer. Settlers sent by a mayor like
rich soil, though a resource that none of your towns has counts for as much. Towns in games saved before there was any difference have fair soil. The numbers are in
`soil` in [`balance.rs`](../../crates/sim/src/town/balance.rs).

**Docks** go on a shore of their own, not on a plot in the village: by the sea, a lake, or a river at least
20 m wide that carries boats. A village has up to three such places, no more than 500 m from a street, and a path is
worn to each dock. Some villages have none. Without a dock a town has no boats.

**Fishing is an order.** A dock makes nothing by itself. Click it, press "Choose where to fish" and pick one of the
marked stretches of sea; all docks of the town fish there until you say otherwise. Within 800 m the catch is
full, and at 3 km, the furthest boats go, it is 40%. Each dock has two boats, if there are fishers for them, and they
are seen where they fish (six to a town at most). A keeper who looks after work sends idle boats to the nearest water, and so does the neighbour.

**Hunt** starts at 1500 meat, and everything hunters bring in comes out of it. It grows back by
itself, fastest when half is left (15 a day) and slower the nearer it is to full or empty. Once the
last of it is killed it never comes back. A cabin close to other buildings can hunt for ever; a full
one on its own, or two, will empty the parcel in some months.

**A building that its parcel no longer supports turns to ruins,** finished or not. This goes for
every resource that can run out, now and in the future. Those who worked there are idle again, and
the ruin takes up its plot until it is demolished.

### Villages and trade

Each parcel has its own town, with its own people and its own resources. Towns share nothing by
themselves. A town with a trading post can send any of its goods to another along the road.

The demo starts with one, and [a neighbour](#the-neighbour). Any village of yours can found another in a parcel that borders on its own and has
no village yet; there is only ever one to a parcel. You choose where in the parcel it starts: any place will do that
is dry, 900 m from other villages, and has room for 14 plots and 6 fields and a road to it. Near a stream or a shore the
middle of the village moves back a little, to leave room at the water. Up to three good places are marked in each parcel: by a
stream, on open land and in the woods, as far as it has them. It costs what a village needs to start: 320
grain, 240 wood and 8 idle people, the least educated first. They all go to the new village, which
has 2 houses for them, but no meat or anything else that people only want. At least one person has
to stay behind. A road is laid between the two.

**Settlers can also go by sea.** From a town with a finished dock, shores up to 9 km off by water can be settled too, where no
road from the town goes. Up to four good ones are marked "By boat", and any other place there can be tried the same way. The
settlers take the same goods and 60 wood for a boat. They build it in 6 days and are at sea for at least 4, at the pace of
cargo boats. Nobody else can settle there meanwhile, and if there is no room when they land, they come home. The new town has no
way to any other until it has a dock: then the boat they came in carries goods between the two. The rules are in
[`voyage.rs`](../../crates/sim/src/town/voyage.rs).

Goods cover 200 m of road a day, by the quickest way, through other villages if need be. Sending them takes no people and
costs nothing. A track carries 30 goods a day, both ways together. What is more than that waits in the village that
sends it, and goes on the next days, the first sent first. The Merchants page lists what waits and lets you call it off.
Merchants carry their own goods, which do not count. Labels show how far goods have come, and traders walk the road behind them. The
traders are only for show: goods travel much faster than anybody walks.

A **standing route** keeps a village stocked with 10 to 120 days of a good, 30 to begin with. It counts what is there and
on its way, and allows for the days the way takes. It never sends what the sender's own people use in 30 days, what is decreed to be in store, what
its settlers will take, or what another route is to keep there. Nothing waits for the road: what cannot go today stays
in stock. When a village leaves, its routes stop until you start them again. The rules are in
[`routes.rs`](../../crates/sim/src/town/routes.rs).

**Cargo boats** sail between two villages with a dock on the same water. "Of roads and water" on the Merchants page
lists the way, and Build a boat adds one, up to 4, for 60 wood and 6 days. A boat takes 400 goods a trip and goes three
times as far in a day as people on a track. It is loaded for a day first, and is at sea for at least 4. Goods take the
quickest way; what does not fit goes by the next, if that is not over twice as long. A boat stays where it unloaded until
there is something to bring back, or goods wait where it came from: then it comes empty.

The boats on the map are those of the rules, with the goods they carry and the days until they are there. They sail as the
days go by, in turns and in real time alike, and stand still when the days do. Faint dots show the way each is
on. Two that meet give way to starboard, and boats at one dock lie side by side.

A new road is a **track**. The Merchants page can make it a **cart road**, for 2 wood and 3 stone per
100 m. It is built 100 m a day from one end, and stays open meanwhile. Once it is done, goods go twice
as far on it in a day, on ox carts instead of traders' backs, and it carries 120 of them a day.

#### The neighbour

A village of 48 people that the player does not control, in a parcel next to the first one. It is there to trade with
from day one. It has (NPC) after its name, and is grey on the map from far off. You can look at its people, stock and prices, but not give it orders, and send it only [what it asks for](#asking-for-goods).

- It follows the same rules as your villages, with its own treasury (1,500 coins at the start), its own salaries and
  its own prices. It never builds and has a bed for everybody and none to spare, so it stays as large as it is.
- It has farms, animal farms, woodcutters, a church and a trading post, and an orchard, a cider press and a dock if
  its parcel allows. If there are fewer than 20 plots by its streets, fewer people live there.
- **It cheats a little,** so that it cannot collapse. With less than 400 coins it finds 10 a day. With less than 5 days of grain
  or firewood it finds half of what it needs for a day. It never holds more than 2,500 of a good.
- It takes up one of the parcels next to yours. If there is nowhere else to found a village, the places offered are
  those beyond the neighbour, and the way there goes through its village.

#### Merchants

Merchants belong to no village. One comes with each village that is founded. The neighbour's is in the first village from the start.

- They carry up to 120 goods, go as fast as other goods do, and stay 3 days in each village. No trading post is needed.
- They go where they earn the most for each day it takes. If there is nothing to buy where they are, they fetch it from
  another village, and if there is nothing anywhere, they go on to the next.
- They take only what costs at least 0.25 coins more elsewhere, and only as much as is of use there: up to 30 days'
  worth, less what is on its way already.
- They leave a village 30 days of what it uses, and never less than 320 grain, 240 wood and 40 stone, so
  that it can still build and found another.
- The treasury pays for what they sell and gets what they pay, at the prices of each village. It buys nothing with
  the money for the next 5 days of salaries; they then keep what they have and try elsewhere.
- They come with 100 coins and keep no more than that. The rest they spend where they sell, which goes to the
  treasury. So trade takes no money from the player in the long run.
- They do not bring building materials to a village that only wants to build with them, unless it asks for them.

#### Asking for goods

A good that a village has none of is not missed there, so its price does not rise and merchants see no reason to bring any. So
villages can ask.

- Ask for up to 500 of each good on the page Merchants. It needs no trading post. The page tells who has some to spare.
- What is asked for costs 0.50 coins more than the good costs in the village, or where it comes from if it is dearer there.
  It is paid for on arrival, and the price can change until then.
- Merchants load what is asked for before anything else, but still go where they earn the most. They take none of it out of a
  village that asks for it itself, and leave every village what it needs as always.
- A request stays until all of it has arrived, from merchants or from another village of yours, or until you take it back.
- **Keepers** who look after the page Merchants ask by themselves, once a good is below half of what there should be and somebody has
  some to spare: enough for 30 days, and stone and wood to build with. Those who like trade ask as soon as there is less than that. What
  nobody in the village can make comes first, but while there is too little to eat they ask for food and firewood only. They ask for up to
  120 each of three goods, say so four days before, and drop it when it is no longer needed. The page tells their requests from yours. If
  you ask for something yourself, or take their request back, they leave that good alone for 60 days.
- **The neighbour** thinks about it every 30 days, from day 10 on. It asks for up to 60 each of the two goods it is shortest
  of, if it has less than a third of what it should, and only for what you could make by then. It pays as above, but offers no more than an
  eighth of its treasury for each.
- Merchants can bring that as well, or you can send it from a village with a trading post. The neighbour puts the money by when the
  goods leave, and you get it when they arrive.

### Population

Population is modelled as **groups**, not individuals. Three pops with the same characteristics
are a single entry with amount 3, not three entries. The demo tracks:

- education level
- class
- happiness level
- needs and wants
- job

Needs and wants are less discrete than the others. The demo holds them as the group's average,
which moves each day towards the share of its people who are supplied. When people move between
groups, the averages mix by size.

In the future, **notable characters** will be tracked, each part of a particular group.

On screen, little pops should run around doing their jobs. They are eye candy and don't stand for
particular simulated pops, but their number should roughly match the population. In the demo there is
one for each person, dressed for their job and mostly at it. They stand still while it is paused.

### Scope

- It is a demo, not a finished product.
- **No new graphics:** that is separate work. Use existing graphics and label them as
  placeholders.
- **A barebones, functional interface.** The final UX and UI are made in a different sprint.

## Open questions

1. What are shenanigans, and how likely are they?
2. Which decrees and laws are there?
3. Where do refugees go? A first answer is [above](#refugees). Should those who flee a rising or a war join them?
4. What else does a house do, besides housing a family? Food from its yard, or a workshop behind a townhouse, is a first answer.
5. Is water a need of its own? Pops can't live without it, but no class lists it.
6. Which animals are kept, do they give more than meat, and are sausages made from it? Is 3 grain
   for 1 meat too dear, now that fruit does as well?
7. How high is the education cap of universities?
8. Which buildings besides farms are built automatically?
9. Does sending goods take people, and can a load be sent again every few days by itself?
10. Can people move from one village to another?
11. Which other resources are there, and can fish run out too?
12. Should it take a trading post for people to move in? For now it doesn't.
13. One in ten of a congregation can read, priests included. Of 50 people that is 5: enough
    to get going, but it takes a schoolhouse to staff all the townsfolk's buildings. Is that the right pace?
14. Should a woodcutter's hut still make 10 wood? A home burns 1 a day, so one hut heats 40 people and
    the rest piles up.

## For developers

- **Balance:** the numbers of the rules are in [`balance.rs`](../../crates/sim/src/town/balance.rs), those of real time at the top of [`watch.rs`](../../apps/game/src/town/watch.rs), and those of turns at the top of [`turns.rs`](../../apps/game/src/town/turns.rs).
- **Rules:** [`crates/sim/src/town`](../../crates/sim/src/town/mod.rs), pure and deterministic, one
  step a day. The balance numbers are the constants at the top of `mod.rs` and the tables in
  `components.rs`. Wood costs, distances and days are first guesses.
- **More villages:** [`county.rs`](../../crates/sim/src/town/county.rs) holds them, their roads and
  what is on those, [`merchants.rs`](../../crates/sim/src/town/merchants.rs) what merchants do, [`hall.rs`](../../crates/sim/src/town/hall.rs) the guild hall, [`keeper.rs`](../../crates/sim/src/town/keeper.rs) what its keeper decides, [`loyalty.rs`](../../crates/sim/src/town/loyalty.rs) what towns think of the player, [`crown.rs`](../../crates/sim/src/town/crown.rs) and [`council.rs`](../../crates/sim/src/town/council.rs) what a kingdom has, [`works.rs`](../../crates/sim/src/town/works.rs) its great works, [`region.rs`](../../crates/sim/src/town/region.rs) its regions, [`palace.rs`](../../crates/sim/src/town/palace.rs) the hall of its capital, and [`settled.rs`](../../crates/sim/src/town/settled.rs) what the neighbour is. [`neighbour.rs`](../../apps/game/src/cdlod/neighbour.rs) finds places for
  new ones and lays them out where the player points, and [`citizens_traders.rs`](../../apps/game/src/cdlod/citizens_traders.rs) draws
  the traders.
- **Streets and plots:** [`settlement.rs`](../../apps/game/src/cdlod/settlement.rs) lays them out. On slopes and
  along shores it goes by [`lie.rs`](../../apps/game/src/cdlod/lie.rs): streets follow the contours and turn back on
  themselves where it is steep, no plot rises more than 7 m, and a street along the shore has a row of plots at the water.
- **Resources:** [`resources.rs`](../../apps/game/src/resources.rs) has the rule for where each
  is found. The list is `Resource` in `components.rs`.
- **Fishing boats:** [`boats.rs`](../../apps/game/src/cdlod/boats.rs). The places for docks and
  their paths are found in [`settlement/docks.rs`](../../apps/game/src/cdlod/settlement/docks.rs), the waters to fish in
  [`grounds.rs`](../../apps/game/src/cdlod/grounds.rs), both by the network of [`waters.rs`](../../apps/game/src/waters.rs). The rules are in
  [`fishing.rs`](../../crates/sim/src/town/fishing.rs).
- **Interface:** [`apps/game/src/town.rs`](../../apps/game/src/town.rs): the clock, the
  clicks, and which placeholder graphic each building uses.
  [`town/desk.rs`](../../apps/game/src/town/desk.rs) is the layout on a computer,
  [`town/ledger.rs`](../../apps/game/src/town/ledger.rs) the pages and the ledger on a phone, and
  [`style.rs`](../../apps/game/src/style.rs) the towns' styles, typefaces and icons
  ([where they come from](../../apps/game/art/ui/README.md)).
- **Tests:**

  ```bash
  cargo test -p sim town
  ```

  `no_opening_is_a_dead_end` plays 200 random openings and checks that a player who reacts to
  shortages loses nobody. Run it after changing any number.
- **The design is still a proposal** ([ADR 0041](../adr/game-design/0041-town-building.md)). It differs from current proposals on game length
  ([ADR 0027](../adr/game-design/0027-tiers-of-play-and-timescales.md)), the number of goods
  ([ADR 0007](../adr/game-design/0007-design-pillars.md)), when to automate
  ([ADR 0032](../adr/game-design/0032-core-gameplay-loop.md)), forests running out
  ([ADR 0025](../adr/game-design/0025-deforestation-and-forestry.md)) and commanding workers
  ([ADR 0026](../adr/game-design/0026-scale-time-and-units.md)).
