# Mesh transport

This directory specifies how players find each other and move bytes. It is the
transport for the prototype: a WebRTC full mesh, protobuf on the wire, a signaling
server for the first handshake, and peer relays when a direct path cannot be
opened.

The spec is written so an implementer can build against it. Game messages, proofs,
and lobby rules sit above this layer and are out of scope here.

## What this covers

- WebRTC peer connections in a full mesh, and how the `sg` data channel is used
- STUN for public addresses; no TURN
- Protobuf framing and the control messages on signaling and on the mesh
- How a player advertises through the signaling server and opens the first links
- How peers gossip signed, versioned direct links and reachability
- How a connected peer forwards SDP and ICE so two other peers can handshake
- How a connected peer forwards application bytes when two peers cannot ICE
  each other

## Overlays

Three overlays sit on top of each other.

```mermaid
flowchart LR
  joiner[Joiner]
  sig[SignalingServer]
  peerA[PeerA]
  peerB[PeerB]
  joiner -->|"Advertise ListPeers Dial"| sig
  sig -->|"unicast handshake"| peerA
  peerA ---|"sg data channel"| peerB
  peerA -->|"gossip IceRelay MsgRelay"| peerB
  joiner -.->|"direct ICE after handshake"| peerA
```

1. **Signaling overlay.** Each peer keeps a WebSocket to the signaling server.
   The server carries presence advertisements, peer lists, and unicast dial
   handshake messages. It never carries gameplay.
2. **Mesh overlay.** After ICE succeeds and both sides complete `Hello`, the pair
   has a reliable ordered data channel named `sg`. Direct neighbors exchange
   control messages and application payloads on that channel.
3. **Logical overlay.** Two peers that cannot open ICE still count as connected
   if a path of `sg` links joins them. Application bytes then travel as
   `MsgRelay`. ICE handshakes for a missing pair can travel as `IceRelay`.

A peer that cannot ICE to any other mesh member cannot join. Relays help only
when a peer can reach some members and not others.

## Documents

| Document | Contents |
|----------|----------|
| [transport.md](transport.md) | Mesh topology, STUN, channels, when a link is usable |
| [wire.md](wire.md) | Framing, `Envelope`, decode rules, worked examples |
| [proto/sg/net/v1/transport.proto](proto/sg/net/v1/transport.proto) | Protobuf schema |
| [connect.md](connect.md) | Signaling server, advertise and dial, `Hello`, state machine |
| [gossip.md](gossip.md) | Neighbor announcements and the local link graph |
| [ice-relay.md](ice-relay.md) | Mesh-carried SDP/ICE between peers that are not yet linked |
| [relay.md](relay.md) | Application message relay for pairs that fail ICE |

Read [transport.md](transport.md) and [wire.md](wire.md) first. The later
documents assume those two.

## Constants

Use these names in implementations. Other documents in this directory refer to
them.

| Name | Value | Meaning |
|------|-------|---------|
| `PROTOCOL_VERSION` | 1 | Required `Envelope.version` and `Hello.protocol_version` |
| `MAX_FRAME_BYTES` | 65536 | Maximum mesh frame size, including the 4-byte length prefix |
| `MAX_PEERS` | 8 | Maximum peers in one signaling room |
| `PEER_ID_BYTES` | 32 | Length of a peer id and of a public key |
| `SIGNATURE_BYTES` | 64 | Length of required Ed25519 signatures on application envelopes and topology claims |
| `HELLO_TIMEOUT_MS` | 10000 | Time to receive a valid remote `Hello` after `sg` opens |
| `ICE_TIMEOUT_MS` | 20000 | Time from local offer or answer start until `sg` is open and `Hello` completes |
| `GOSSIP_INTERVAL_MS` | 15000 | Period for refreshing a versioned self `PeerAnnounce` to each direct peer |
| `ICE_RELAY_TTL` | 3 | Initial TTL on `IceRelay` |
| `MSG_RELAY_TTL` | 8 | Initial TTL on `MsgRelay` |
| `SEEN_CACHE_MS` | 60000 | Window for dropping duplicate ids |
| `ICE_RETRY_MS` | 30000 | Interval for retrying direct ICE while a peer is only relay-reachable |
| `SIGNALING_ADVERTISE_MS` | 30000 | Period for re-advertising presence to the signaling server |
| `SIGNALING_LIST_MS` | 5000 | Period for polling `ListPeers`; shorter than `ICE_TIMEOUT_MS` |
| `SIGNALING_PEER_TTL_MS` | 60000 | Time after the last advertisement before the server drops a peer |
| Data channel label | `sg` | The only mesh data channel |

The topology snapshot fields are additions to the prototype's version-1
messages. `PROTOCOL_VERSION` remains 1; clients are expected to upgrade
together.

Identity key: 32-byte Ed25519 public key, unless a later crypto spec replaces
the algorithm. The peer id **is** that public key. The private key never appears
on the wire. Mesh application envelopes and each `MsgRelay` hop are signed with
the identity key; caller-provided signer and verifier implementations keep
private-key handling outside the mesh. Origin-signed topology snapshots and
edge removals use the same identity key. This does not define game-action
signatures or ZK-proof signatures.

## Identity

Each player holds a key pair before joining. The public key is the peer id used
in roster entries, ICE glare avoidance, gossip, and relay addressing.

After DTLS, each side sends `Hello` with the peer id, public key, protocol
version, and the SHA-256 fingerprint of the local DTLS certificate. The receiver
checks that the fingerprint matches the certificate negotiated on that
`RTCPeerConnection`. That binds the claimed key to this DTLS session.

A signaling attacker who rewrites SDP fingerprints can still sit in the middle
of DTLS. Stopping that needs a later signature over the fingerprint. This spec
leaves that signature out.

## Scale

The mesh is for a small table, at most `MAX_PEERS` players. Each peer holds one
`RTCPeerConnection` per other seated player. Gossip and relay assume that a full
link graph fits in memory and that shortest-path routing on that graph is cheap.

## Out of scope

- ZK proofs, signatures on game actions, hidden state
- Game messages, lobby roster lock, turn protocol
- Game-state reconnect persistence and authority
- Implementation, STUN hosting, signaling-server deployment
- TURN, SFU, and media
