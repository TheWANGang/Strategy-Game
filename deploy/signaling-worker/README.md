# signaling-worker

**This speaks the version 2 protocol.** The version 3 server is
[`apps/signaling`](../../apps/signaling/README.md), and clients of one cannot use the other.
This stays until the game has moved to version 3.

The signaling server ([docs/net/connect.md](../../docs/net/connect.md)) as a Cloudflare
Worker with one Durable Object, so it can run on Cloudflare's free plan. It does the
job of the version 2 server: admit `Advertise`, answer `ListPeers`,
forward the dial handshake within a room, store nothing else.

Sockets use the WebSocket hibernation API, so the object sleeps between messages.

## Run locally

```bash
npm install
npx wrangler dev --port 8787
```

Then point clients at `ws://127.0.0.1:8787`. The viewer's two-client test can use it:

```bash
cd ../../apps/game && VIEWER_TEST_SIGNAL=ws://127.0.0.1:8787 cargo test --release two_clients
```

## Deploy (free)

```bash
npx wrangler login      # or set CLOUDFLARE_API_TOKEN
npx wrangler deploy
```

Wrangler prints the URL, for example `https://strategy-game-signaling.<account>.workers.dev`.
Clients use it with `wss://` in place of `https://`.
