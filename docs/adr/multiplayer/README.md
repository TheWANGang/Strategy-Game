# Multiplayer decisions

Who is in charge of a game, how players get into one, and what happens when someone
leaves or the connection fails. Covers the `lobby`, `host` and `client` crates.

## Records

- [0002: Authority: a voted host](0002-authority-voted-host.md)
- [0006: When the host disconnects](0006-host-disconnect.md)

## Open questions

| Question | Also affects |
|----------|--------------|
| Does the host also play, or can a non-playing friend host? | game-design |
| Where save games and replays are kept | presentation |
| Whether games last one session or several days is a game-design question, but its answer shapes most of this category | game-design |
