# signaling-server

The signaling server: lists peers in rooms, and passes messages between them until they have
a connection of their own.

Decision: [ADR 0051](../../docs/adr/netv3/0051-signaling-server.md). What clients can expect
is in [`signaling-protocol`](../../crates/networking/signaling/protocol/README.md), and the
client is [`signaling`](../../crates/networking/signaling/README.md).

## Responsibilities

- Ask peers to prove who they are, and list them for a time.
- Open links between connections, pass messages on, and close links in time.
- Limit what a client can use, and drop those that break the protocol.

## Not responsible for

TLS (the ingress), limits for each network address (also the ingress), what a link carries,
or anything after peers are connected.

## Depends on

`signaling-protocol` and [`crypto`](../../crates/networking/crypto/README.md).

## Running

```bash
cargo run -p signaling-server -- --host 127.0.0.1:9000
```

`--host`, or `SIGNALING_HOST`, is the name in the URL that clients use, with the port if it
is not the default. Proofs of identity are made for it, so with a wrong one **every
advert is rejected as `BAD_PROOF`**. `--help` lists the rest.

- WebSockets are at `/`, on port 9000.
- `/metrics` (Prometheus) and `/healthz` are on port 9001.
- `RUST_LOG` sets what is logged, `info` by default. `debug` adds each connection. What
  links carry is never logged.

The limits are in [`Config`](src/config.rs). They cannot be set from outside yet.

```bash
docker build -f apps/signaling/Dockerfile -t signaling .
docker run --rm -p 9000:9000 -e SIGNALING_HOST=127.0.0.1:9000 signaling
```

It is deployed with the [Helm chart](../../deploy/signaling-helm/README.md). Pushes to `main`
that change it build an image and roll it out.

## How it works

Each connection is one task (`src/connection.rs`), which has all of its own state: its
links, challenges and limits. **Each end of a link belongs to the connection there.** The
ends send each other an `Event`, and close by themselves when the time is up.

A connection never waits for another. If one does not keep up with its events, links to it
close, and a client that does not read is dropped.

## Several instances

Connections share only what is in the [`Backend`](src/backend.rs) trait: a directory of who
is listed where, and a mailbox for each connection. `Memory` keeps both in the process, so
for now there can be **one instance**.

For more, write a backend on a store that they share. Redis, for example, has what it takes:

| `Backend` | Redis |
|-----------|-------|
| `advertise`, `withdraw`, `list`, `find` | A hash or sorted set for each room, with times of expiry |
| `connect`, `deliver` | A channel for each connection. `PUBLISH` says whether anybody listens |

Nothing else has to change. `Event` needs an encoding, ids are random and so do not clash,
and if an instance dies its links and adverts run out by themselves. The tests already run
two instances that share one `Memory`.

## Testing

`tests/rules.rs` checks each rule of the protocol, also with clients that break them.
`tests/clients.rs` uses the real client, on one instance and on two.

```bash
cargo test -p signaling-server
```
