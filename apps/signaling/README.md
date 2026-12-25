# signaling

In-memory WebSocket signaling server for a small table.

Spec: [docs/net/connect.md](../../docs/net/connect.md).

## Responsibilities

- Accept binary WebSocket connections and require `Advertise` first.
- Answer non-WebSocket HTTP requests with `426 Upgrade Required`.
- Reject oversized WebSocket handshake headers with `431 Request Header Fields
  Too Large`.
- Keep a live map of `room_id` to currently advertised peers.
- Refresh a peer on later advertisements and drop it after
  `SIGNALING_PEER_TTL_MS` or socket close.
- Reply to `ListPeers` with the live room members.
- Unicast `Dial`, `AcceptDial`, `RejectDial`, `IceCandidate`, `Finish`, and
  `HandshakeError` to a live peer in the same room.

## Not responsible for

Handshake state, SDP storage, mesh relay, gameplay, TLS, or accounts.
`room_id` is a shared secret exchanged out of band.

## Depends on

`protocol`.

## Interface

```bash
cargo run -p signaling -- --bind 127.0.0.1:9000
```

The server also exposes Prometheus metrics at `http://127.0.0.1:9001/metrics`.
Use `--metrics-bind` to change that listener. Set `LOG_FORMAT=json` for JSON
tracing output; the default is the standard text formatter. `RUST_LOG` controls
the tracing filter (default: `info`).

Accepted advertisements and metrics scrapes are logged at `info`. Per-message
client send logs are at `debug` to keep frequent signaling traffic out of the
default logs; set `RUST_LOG=debug` to enable them.

For example:

```bash
LOG_FORMAT=json RUST_LOG=debug cargo run -p signaling -- \
  --bind 127.0.0.1:9000 --metrics-bind 127.0.0.1:9001
```

Build and run the Docker image from the workspace root:

```bash
docker build -f apps/signaling/Dockerfile -t signaling .
docker run --rm -p 9000:9000 -p 9001:9001 signaling
```

The Helm chart exposes a `metrics` service port with Prometheus scrape
annotations. Configure `logFormat: json` and `logLevel: debug` in chart values
to use JSON logs and debug-level output.

Pushes to `main` or `dev` that change signaling, its build inputs, or the Helm
chart publish a commit-SHA tag and a branch tag. `main` also updates `latest`.
On `main`, the signaling pipeline also publishes a chart snapshot pinned to
that image on the `deployment` branch, then syncs it through the Argo CD API
and waits for the deployment to become healthy. On `dev`, only the image is
built; chart publication and deployment jobs are skipped. Manually dispatch
the pipeline on `main` with a deployment revision to sync an existing chart
without rebuilding it.

The library entry point is [`serve`](src/lib.rs). Tests bind an ephemeral
port and may shorten the peer TTL.

## Testing

Raw WebSocket clients: advertise, list, TTL expiry, dial forwarding, reject
reasons, and protocol close conditions.
