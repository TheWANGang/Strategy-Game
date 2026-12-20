# networking

Peer mesh transport and game-level protocol reducers for a small table.
Transport spec: [docs/net](../../docs/net/README.md).

| Crate | Path | Role |
|-------|------|------|
| `transport` | `transport/` | Abstraction: signaling socket, peer session handshake, `sg` channel. |
| `transport-native` | `transport-native/` | Native shim from `webrtc` and WebSocket onto `transport`. |
| `transport-web` | `transport-web/` | Browser shim from `RtcPeerConnection` and `WebSocket` onto `transport`. |
| `protocol` | `protocol/` | Protobuf `sg.net.v1` types, framing helpers, and spec constants. |
| `mesh` | `mesh/` | Transport-generic mesh client: advertise, Hello, gossip, ICE relay, message relay. |
| `leadership` | `leadership/` | Game-level fixed-roster quorum elections and referee lifecycle reducer. |
| `turnstate` | `turnstate/` | Game-level action logs, readiness, turn closing, and certificate lifecycle reducer. |

The prototype signaling server lives in [`apps/signaling`](../../apps/signaling).
The browser integration example lives in [`examples/networking`](../../examples/networking).

Apps pick `transport-native` or `transport-web` and hand the implementation to `mesh`.
`mesh` depends on `transport`, not on a backend.
