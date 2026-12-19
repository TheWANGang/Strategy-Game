# networking

Mesh transport for a small table. Spec: [docs/net](../../docs/net/README.md).

| Crate | Path | Role |
|-------|------|------|
| `transport` | `transport/` | Traits for WebRTC peer connections and the signaling WebSocket. |
| `transport-native` | `transport-native/` | Native implementations of those traits. |
| `transport-web` | `transport-web/` | Browser bindings of those traits. |
| `protocol` | `protocol/` | Protobuf `sg.net.v1` types, framing helpers, and spec constants. |
| `mesh` | `mesh/` | Transport-generic mesh client: join, Hello, gossip, ICE relay, message relay. |

Apps pick `transport-native` or `transport-web` and hand the implementations to `mesh`.
`mesh` does not depend on either backend.
