# Winning without elimination

How war-centred multiplayer games decide a winner without knocking players out.

## Sources read

- Cole Wehrle, Oath designer diaries on victory:
  [part 1](https://ledergames.com/blogs/news/oath-designer-diary-6-oaths-and-visions-victory-part-1),
  [part 2](https://ledergames.com/blogs/news/oath-designer-diary-7-are-you-in-or-out-victory-part-2),
  [part 3](https://ledergames.com/blogs/news/oath-designer-diary-8-destinations-and-paths-victory-part-3),
  Leder Games, November to December 2019.
- Pax Pamir second edition design diaries (Wehrlegig Games, 2018):
  [Why make a Second Edition?](https://wehrlegig.com/blogs/essays/why-make-a-second-edition) and
  [Long Ago and Far Away](https://wehrlegig.com/blogs/essays/long-ago-and-far-away).
- Dan Thurot, [The Greatest Graveyard of Empires](https://spacebiff.com/2019/05/28/pax-pamir-4/)
  (Pax Pamir review), Space-Biff!, 28 May 2019.
- Dan Thurot, [History of the World, Part IV](https://spacebiff.com/2018/06/05/history-of-the-world/)
  (review), Space-Biff!, 5 June 2018.
- [Britannia (board game)](https://en.wikipedia.org/wiki/Britannia_(board_game)), Wikipedia.
- Sam Minh, [Age of Wonders 4 Dev Diary #15](https://www.paradoxinteractive.com/zh-CN/games/age-of-wonders-4/news/age-of-wonders-4-dev-diary-15),
  Paradox Interactive, 27 April 2023.
- Brandon Casteel, [What Are We Fighting For? Winning and Victory Conditions in RTS](https://www.gamedeveloper.com/design/what-are-we-fighting-for-winning-and-victory-conditions-in-rts),
  Game Developer, 6 July 2023 (partly read; the page was truncated).
- [Chapter 12: Victory Conditions](https://lerugray.github.io/wargame-design-book/chapter_12.html),
  A Contemporary Guide to Wargame Design (author not shown).
- Geoff Engelstein, [The Many Faces of Victory](https://gametek.substack.com/p/the-many-faces-of-victory),
  GameTek, 22 August 2023.
- Joe Slack, [Victory Conditions in Board Games Other than Victory Points](https://gamedeveloper.com/game-platforms/victory-conditions-in-board-games-other-than-victory-points),
  Game Developer, 26 May 2022.

Not read (failed to load): Lewis Pulsipher's 2008 articles on Britannia at Fantasy
Flight Games; "Diplomacy: A Board Game for Sociopaths".

## What they say

### Spread a player across several nations: Britannia, History of the World

- **Britannia:** each player controls several nations that "rise and fall" over
  history; "all nations will make their contribution to a player's Victory Point
  total", so losing one nation doesn't knock a player out. Scoring happens in set
  rounds through the game, mostly for holding areas, and each nation has its own
  objectives. Who's winning stays unclear until late. Britannia II added bidding for
  sides because the sides were unequal.
- **History of the World:** each epoch, every player drafts a new empire, lowest
  score picking first. Fallen empires' remains stay on the board, and "your points
  carry over". The reviewer's complaints: fixed empire strengths ("Certain empires
  will always be puny"), and long waits between turns, with someone drifting off
  every game. He calls it "a game of assembling history rather than making it."

### Score repeatedly, and end early when it's decided: Pax Pamir, Oath

- **Pax Pamir** went from a sudden-death game to four **dominance checks**. When a
  coalition dominates, its most loyal members score 5, 3 and 1; if none dominates,
  personal power scores instead. A player leading by four or more after a check wins
  at once. Wehrle wanted the drama spread over the game, but kept "the pressure of a
  sudden-death condition" for risky play. The reviewer was pinned as a loyalist, then
  switched sides and won; third place gets "a pity point", and "a shared elevation is
  still better than absolute failure."
- **Oath** ends at random from round 5, always by round 8, which "punishes
  conservative play" (Wehrle admits it's an old-fashioned method). A secret Vision
  can win instantly.

### Coalitions with a race inside them: Oath

- In Oath, citizens of the Commonwealth score as a team; if it wins, the citizen with
  the most prestige wins. Exiles play alone and are "scrappy and disruptive". A
  runaway leader drives allies out. Wehrle wanted "bad marriages": partners who must
  cooperate and compete at once. Players who lose the main race can pursue a hidden
  alternative win. He accepts that "opportunities for kingmaking abound".

### Vassals: Age of Wonders 4

- A beaten empire can accept vassalage, which "basically means they admit defeat and
  won't be in the race for victory anymore". Vassals keep playing but can't conduct
  their own diplomacy, and their victories go to their overlord. They can be freed by
  their overlord or by its defeat. Vassal territory counts towards the overlord's
  expansion victory only at a deeper level of loyalty, which conquest makes harder to
  reach. A score at a fixed turn is the fallback ending.

### Kinds of victory condition: Casteel, wargame guide, Engelstein, Slack

- **Elimination** (Casteel): the default is winning "by breaking enough of them so
  they feel like they can't catch up", which makes opponents quit.
- **Objectives that favour the leader** (Casteel): multiple protected objectives in
  Dawn of War 3 "reinforced the dominance of the winning player". Locations that
  count when a timer runs out (tabletop Warhammer 40K) are suggested as a better
  model.
- **Parallel paths** (Casteel): separate routes to victory let players "largely
  ignore each other".
- **Mercy rules** (wargame guide): sudden death is "a mercy rule, not a victory
  condition", there "to prevent a game from dragging on after the outcome is
  determined".
- **Scaled victory** (wargame guide): decisive, marginal, draw and so on, which
  "gives the losing side something to play for".
- **Deciding a winner** (Engelstein): "Once players are competing against each
  other, you usually need to have some way to adjudicate who 'wins'". The win
  condition "sets the tone for the entire game".
- **Equal turns** (Slack): most modern games give every player the same number of
  turns.

### Diplomacy (from search results only; the essay failed to load)

A solo win needs 18 of 34 supply centres. Otherwise all remaining players can agree
a shared draw. Sources disagree on how common draws are; one research paper notes
experienced players often coordinate to stop anyone winning outright.

## What it means for us

1. **ADR 0010 doesn't say what a vassal plays for.** AoW4's vassals can't win;
   Oath's citizens can, if their side wins and they lead it. If our vassals only
   count towards their overlord, they're effectively eliminated, and become
   kingmakers. Options: vassals share in an overlord's win by rank (Pax Pamir's 5/3/1),
   or vassals keep their own standing and win by breaking free and finishing ahead.
2. **Controlling several nations across eras** (Britannia) is the most direct answer
   to elimination, and fits a game spanning history. But it changes the game
   fundamentally, from playing one nation to guiding several, and History of the
   World shows the risks: fixed strengths and downtime.
3. **Score at each era's end, not only at the final end.** Dominance checks and
   scoring rounds spread the drama, keep the game readable, and give natural points
   to end early if someone leads by a set margin (Pax Pamir's four-point rule).
4. **Places that matter must not reinforce the leader.** If holding them also makes
   a nation stronger, they become Dawn of War 3's protected objectives. They should be
   worth holding but costly to hold.
5. **Reward second and third place** to reduce kingmaking: a shared elevation beats
   absolute failure.
6. **Shared victory by agreement** (Diplomacy) is a possible ending for allies, and a
   decision to make deliberately.
