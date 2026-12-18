# client

The player's side of a game.

## Responsibilities

- Sending the player's commands to the host and tracking whether each was accepted.
- Keeping the player's view up to date from the host's messages.
- Detecting desyncs by comparing state hashes.
- Reconnecting and catching up.
- Exposing state and events in a form the presentation can draw from.

## Not responsible for

Rendering or input handling (apps), or deciding the outcome of commands (`host`).

## Depends on

`sim`, `protocol`, `net`.

## Interface

Not defined yet. Waiting on [ADR 0002](../../docs/adr/multiplayer/0002-authority-voted-host.md) and
[ADR 0006](../../docs/adr/multiplayer/0006-host-disconnect.md).

## Testing

Against the in-memory transport and a scripted fake host, including dropped
connections and rejected commands.
