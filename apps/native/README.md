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

Not defined yet. Waiting on the presentation technology decision (see
[presentation decisions](../../docs/adr/presentation/README.md)).
