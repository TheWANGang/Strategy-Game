# native

The native presentation layer.

## Responsibilities

- Drawing the game and handling input.
- Wiring: choosing a transport, running the lobby, then starting the `client`
  peer runtime with the lobby's result.

## Not responsible for

Game rules or network logic.

## Depends on

`sim`, `protocol`, `mesh`, `transport`, `transport-native`, `lobby`, `client`.

## Interface

The presentation plane is a playable native demo of the region mechanic
([ADR 0029](../../docs/adr/architecture/0029-game-programming-framework.md)),
composed with standalone `bevy_ecs` and drawn with `eframe`/`egui`:

```bash
cargo run -p native
```

Modules in `src/`:

- `main.rs` - logger, demo world, eframe entry point.
- `demo.rs` - the 8x8 static parcel grid, two seeded regions, and one human seat
  in a `LocalTable`.
- `art.rs` - `ArtManifest`: semantic ids (parcel terrain and owner, region,
  event kind) to colours, label styles and sounds, with documented placeholders
  and one warning per missing id. It adds no gameplay facts.
- `audio.rs` - `AudioRequest` (a buffered bevy message), the `AudioBackend`
  trait with `LogAudioBackend`, and the systems that route new sim events to
  sounds.
- `proxy.rs` - ECS proxies keyed by sim ids (`ParcelProxy`, `RegionProxy`) and
  `sync_from_view`, which spawns, updates and despawns them from the seat's
  view.
- `input.rs` - UI intents (`Selection`, `UiIntents`, `Notice`) and the systems
  that draft grow/shrink orders or end the turn through the session.
- `app.rs` - the `eframe::App`: draws the grid and HUD from proxy components and
  session summaries.

The ECS schedule is chained in this order: `draft_grow` → `draft_shrink` →
`undo_clear` → `end_turn` → `sync_from_view` → `route_events_to_audio` →
`play_audio`. Presentation never reads `GameState`: it renders the seat's
`PlayerView` and `TurnReport` and sends orders back through `Seat` and
`LocalTable`.

Only `PlayerId(0)` has a seat, so End Turn resolves a turn once the human
submits. Left click selects an owned region or grows it into a bordering free
parcel; right click gives up an owned parcel.
