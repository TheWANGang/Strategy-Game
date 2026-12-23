# ADR 0033: Civic life, leisure, and belief

Status: **Proposed**

Proposed by Tay, 2026-12-22.

This record gathers early ideas for what people do beyond work, trade, and war. It
extends the demand-and-progress loop in [ADR 0032](0032-core-gameplay-loop.md), but
does not settle its open questions or commit these ideas to implementation.

## Context

The current design concentrates on logistics and settlement growth. Tay suggested
ways to make towns feel more inhabited and culturally distinctive: aquariums and
coliseums with gladiator matches as leisure; cats and fish; religion, including a
playful “religion for Claude”; sectarianism; and a flat-earth secret ending.

These are a brainstorm, not a feature list. Some could be economic systems, some
ambient life, and some optional jokes. The game should make that distinction clear
before any are built.

## Decision

Keep the following as candidate directions for future design and playtesting:

### Leisure and public venues

- Aquariums could display local fish and provide a public leisure service.
- Coliseums could host gladiator matches as a public spectacle and leisure service.
- If matches become a feature, decide separately how combat is represented and
  whether participation is voluntary; this proposal does not specify their rules.

### Fish and cats

- Fish could be wildlife as well as food, trade goods, or a resource for aquariums.
- Cats should be part of town life: ordinary town cats, with occasional named or
  distinctive cats as ambient character.
- AI-generated Jamaican cats are a specific playful suggestion. If pursued, the
  Jamaican theme should be researched and reviewed so it feels affectionate and
  locally grounded rather than relying on caricature. AI generation is not required
  by this proposal.
- A first, presentation-only version is in the world viewer (View > People; `art/cats.wgsl`):
  yard cats in ordinary coats, and in each village one everybody knows, Parson Puss, black with
  a white collar, bib, muzzle and socks. Two things come from Jamaican folk tales as collected: the name, from "Parson
  Puss and Parson Dog" in Jekyll's *Jamaican Song and Story*, and the cats' hunting of lizards,
  which "Puss and Dog" in Beckwith's *Jamaica Anansi Stories* accounts for. Both were found by a
  web search for their titles and summaries only; nobody who knows Jamaica has reviewed this yet.

### Religion and sectarianism

- Religious life could give communities shared rituals, institutions, and identity.
- “Religion for Claude” is an optional in-world joke, not a claim about a real AI
  system or a requirement that players adopt a faith.
- Sectarianism could emerge as tension between groups within or across religions.
  It should be a social and political possibility, not an automatic property of any
  one faith or culture.

### Secret ending

- A flat-earth secret ending could be an optional, discoverable easter egg. It must
  not replace the ordinary world model or confuse the game's main presentation of
  geography.

None of these directions is accepted as a rule or implementation commitment yet.

## Consequences

- Leisure, wildlife, and belief could make settlement growth about more than
  production, and create new kinds of demand for the loop in ADR 0032.
- Simulated fish, venues, religious institutions, or sectarian tensions would add
  state and balancing work. Ambient cats and a secret ending could remain
  presentation-only.
- AI-assisted content would need review, appropriate cultural context, and a
  deterministic or curated way to appear in multiplayer games.
- Treating religion and sectarianism carefully is necessary to avoid making
  stereotypes into game rules.

## Alternatives considered

- **Implement every suggestion as a full system:** deferred; the ideas have not
  been tested against the core loop or the game's scope.
- **Make all of them cosmetic jokes:** not chosen; fish, leisure, and belief may
  support meaningful play, but their roles need discussion first.
- **Make the flat-earth idea ordinary setting lore:** rejected for now; it is
  proposed only as a hidden ending so it cannot undermine the normal geography.

## Open questions

1. Are aquariums and coliseums buildings, services, events, or all three?
2. Are fish principally wildlife, food, trade goods, or an ecosystem with several
   roles?
3. What does “AI-generated Jamaican cats” mean in practice: names, descriptions,
   images, or procedural character variety?
4. How do religions affect community identity and public life without prescribing
   a single real-world model of faith?
5. What gameplay effects, if any, should sectarianism have, and how can conflict
   be represented without making it inevitable?
6. What discovery and tone would make a flat-earth ending feel like a deliberate
   easter egg rather than a contradiction?
