# client

The game-facing client-logic crate. Networking session behavior is implemented
by [`netclient`](../networking/netclient/README.md); this crate currently
re-exports that API to preserve existing imports while providing a separate
home for game-specific client logic.

Game-specific rules, application state, UI behavior, and network-independent
player logic belong here or in the presentation application. Transport,
peer mesh, leadership, turns, and session event handling belong in `netclient`.

Run `cargo test -p client` for this crate's compatibility exports.
