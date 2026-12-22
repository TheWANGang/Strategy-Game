# ADR 0032: The core gameplay loop: supply, demand and progress

Status: **Proposed**

Proposed by Iulia, 2026-12-22.

Builds on [ADR 0007](0007-design-pillars.md) (power through logistics),
[ADR 0022](0022-logistics-model.md) (logistics) and
[ADR 0027](0027-tiers-of-play-and-timescales.md) (tiers of play). It conflicts with
parts of them; see [Conflicts to settle](#conflicts-to-settle).

## Context

The most important gameplay question is: **what do you do in this game?** The earlier
records describe the world, the network and the scale, but none answers that directly.

This is a logistics game, so it needs to model **supply and demand**. The records so
far cover supply. They don't say what people want, or why a player would want to give
it to them.

## Decision

### 1. What you do: assign people to jobs and make trade routes

These are the player's two main activities.

### 2. Why: to get new goods and services for your people

People demand goods and services. Jobs and trade routes are how the player supplies
them.

### 3. Meeting demand is what drives progress

When people's demands are met, they **upgrade themselves**, and civilisation
progresses. Peasants become city folk, and so on. The Anno games are the inspiration.

The loop:

1. People demand goods and services.
2. The player assigns jobs and makes trade routes to supply them.
3. Once their demands are met, people upgrade themselves.
4. Civilisation progresses, and the loop repeats.

### 4. Find the fun first, automate later

Bureaucracy comes later, as a way to **automate repetitive tasks**. First we need to
find out which gameplay tasks are fun and which aren't.

### 5. First step: a small village demo

A basic demo where the player manages a small village, planned to start on 2026-12-23.
Its purpose is to try the loop and learn which tasks are fun.

## Consequences

- **sim:** needs to model demand as well as supply: people with a level, what each
  level demands, and upgrading when demands are met.
- **presentation:** players need to see what people demand, what is missing, and how
  close they are to upgrading.
- **Automation waits for playtesting.** What the bureaucracy automates is decided by
  what the demo shows to be repetitive.

### Conflicts to settle

These need an answer before this record is accepted. None is decided here.

- **Trade routes and ADR 0022.** There, supply arrives by connection and goods don't
  physically travel. Is a trade route a connection the player sets up, which fits that
  model, or does it carry goods, which would change it?
- **Number of goods and ADR 0007.** Pillar 4 wants few goods, and that record rejects
  many goods and production chains. Anno relies on both. How far do we follow it?
- **Technology and ADR 0020.** There, nations progress by investing in technology and
  through contact. Does meeting demand replace that, or work alongside it?
- **Automation and ADR 0027.** There, automating lower tiers is "part of the core, not
  an extra". Here it comes later. This may only be a difference in build order.
- **First demo and ADR 0027.** Its open question 1 assumes the first demo is a single
  roaming band. This record proposes a village, which is its settlement tier.

## Alternatives considered

- **Design the bureaucracy first:** rejected, because we don't yet know which tasks are
  worth automating and which are the fun of the game.

## Open questions

1. What are the levels of people between peasants and city folk, and after them?
2. Which goods and services does each level demand?
3. What happens when demands stop being met: do people downgrade, leave, or just stop
   progressing?
4. Who does a village trade with when it is the only one the player has?
5. What is the smallest set of jobs, goods and routes the demo needs to test the loop?
