# netclient

The transport-generic networking session facade. Applications hold a
[`Client`](src/lib.rs) and use its queries, commands, and event stream. The
client owns the mesh event loop and adapts leadership and turn-state reducers,
keeping game logic and presentation independent of those runtime details.

The public API is defined in `src/lib.rs`; the runtime is divided into
responsibility-specific modules under `src/runtime/`.

## Responsibilities

- Join and leave a signaling room, discover peers, and expose the local
  topology view.
- Start a game by fixing the currently known peer set as its initial roster.
- Coordinate quorum-certified one-peer roster additions and activate them at
  signed turn boundaries while preserving existing seat assignments.
- Own reconnect grace and replacement-election retry timers using the
  configured clock.
- Own the single mesh event loop and execute leadership and turn-state effects.
- Expose leadership, roster, and turn state through read-only queries and an
  ordered asynchronous event stream.
- Sign ordered action batches locally, validate and relay the signed final
  logs, and send transient application events.
- Accept application-defined action, transient-event, and turn-result types
  without binding the API to game-specific data.

## Not responsible for

Rendering or input handling, a production wire schema, game-specific rules,
cryptographic key storage, or durable game saves. The application supplies
game-specific data, rule behavior, message encoding, signature operations, and
durable leadership-vote storage. The client does not make referee signatures
a proof that game rules were followed.

## Depends on

`mesh`, `leadership`, and `turnstate`. The `lobby` crate remains an independent
discovery component until it exposes a runtime API; this initial client joins
a mesh room directly.

## Interface contract

`Client` uses associated types for game-specific data, while keeping
`PeerId`, `Roster`, `LeadershipState`, `TurnContext`, and `TurnPhase` concrete.
The networking signature format remains the existing byte-vector signature.

| API | Contract |
|-----|----------|
| `join_network` | Join signaling and mesh discovery; joining a room alone does not create game membership. The returned `ClientTask` must be polled exactly once on an executor. |
| `start_game` | Lock the current local peer view into an initial roster and begin the initial election. |
| `network_graph`, `roster`, `local_seat`, `leadership`, `leader`, `current_turn_id`, `current_turn` | Read current local state; topology is a local, eventually updated view, seat IDs remain stable across roster expansion, and the turn identifier remains queryable while leadership is paused. |
| `request_game_admission`, `propose_roster_addition`, `approve_roster_change` | Request late admission, propose one addition, and durably approve the exact next-epoch transition. |
| `confirm_admission_state_restored` | Confirm app-owned snapshot restoration; admission activates only after this and the signed turn boundary. |
| `ElectionTiming`, `election_timing_status` | Configure and observe reconnect grace and replacement-election timeout state. Defaults are 10 seconds, 15 seconds, and 1-second status updates. |
| `sign_action_batch` | Sign an ordered batch locally for the current game, seat, turn, and leadership term. |
| `broadcast_signed_actions` | Submit a signed final log after action entry closes; the referee verifies and relays it to the roster. |
| `set_ready` | Publish the local seat's latest ready or unready vote for the turn. |
| `expire_turn_timer`, `expire_log_collection` | Let the active referee's application timer advance turn closure and missing-log handling. |
| `submit_ai_log`, `resolve_turn` | Supply referee-generated missing-seat logs, then application-validated resolution. |
| `broadcast_non_logged`, `send_non_logged` | Send application events outside the authoritative turn log; direct sends may fail when the peer is unreachable. |
| `nominate_self`, `vote_for`, `restart_election` | Request explicit election actions; nominations and votes remain subject to the leadership reducer's term, roster, persistence, and quorum rules. |
| `events` | Consume ordered state and network updates through one event stream. |
| `leave_network` | Stop the session and leave the room. |

Commands report immediate failures through their returned `Result`. Runtime
failures are also reported on the event stream; fatal failures close it. The
stream is single-consumer and ordered. Runtime implementations apply
backpressure rather than silently dropping events, so the application must
continue polling while connected. Event delivery is observational and is not
used to acknowledge protocol persistence or message delivery.

## Protocol boundaries and status

The client is the adapter for
[`leadership`](../leadership) and [`turnstate`](../turnstate). The builder
supplies transport, clock, authenticator, vote storage, and codec. The caller
drives `ClientTask::run`, provides application timers, generates AI logs when
requested, validates game rules, and returns turn resolutions. The client
persists leadership ballots before the leadership reducer emits signatures or
votes.

The networking browser demo in
[`examples/networking`](../../../examples/networking/README.md) is a reference
for current prototype behavior, not a production protocol contract. The client
supports late admission through an old-roster strict majority and a signed
turn-boundary certificate; snapshot creation, transfer, and restoration remain
application-owned. Reconnecting and restoring an in-progress game's full state
also remain application-owned. The initial roster is chosen from each starter's
local mesh view; applications should not treat that initial selection as a
consensus-backed admission protocol. The outer client-message frame is version
2; peers must use compatible client protocol implementations.

The client starts a reconnect grace only when its mesh reports the active
referee unreachable. It gates replacement nominations and votes during that
grace, then retries split or expired replacement elections using the
prototype's deterministic candidate rotation. Initial elections remain
untimed. Implementations of `LeadershipStore` must durably persist both
election ballots and one roster-approval decision per game and old epoch before
the corresponding signature is published.
Setting reconnect grace to zero permits immediate replacement voting; setting
the replacement timeout to zero disables automatic timeout retries, and a zero
status interval disables periodic countdown updates.

## Testing

Run `cargo test -p netclient` for the networking API and generic action-model
tests.
