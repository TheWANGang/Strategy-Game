# Strategy-Game

A relaxed strategy game in slow real time, or by turns, with hidden information, written in Rust, playable
natively. Mesh transport is specified in [docs/net](docs/net/README.md).

## Play the town-building demo

**[Play it in the browser](https://thewangang.github.io/Strategy-Game/main/?town=1)** (needs WebGPU: a recent Chrome or Edge, or Safari 26), or run it
yourself, which is faster.

There is a playable demo about running a small medieval town. You need
[Rust](https://rustup.rs). On macOS or Linux:

```bash
VIEWER_TOWN=1 cargo run --profile fast --manifest-path worldgen/viewer/Cargo.toml -- continents 42
```

The first build takes a few minutes. On Windows, leave out `VIEWER_TOWN=1` and click **Play the
village demo** in the World panel instead. The game starts paused: press Space to begin.

How to play, what is done and what comes next: [docs/iulia-demo](docs/iulia-demo/README.md).

## Where to start

- [ARCHITECTURE.md](ARCHITECTURE.md): how the program is divided, and the rules
  between the parts.
- [Networking browser demo](examples/networking/README.md): run the WebRTC mesh,
  leadership election, and turn-state example in multiple browser instances.
- Each crate's `README.md`: what that crate is responsible for.
- [docs/adr](docs/adr): decisions made and still open.
- [docs/research](docs/research/README.md): notes on existing essays and talks,
  read before settling decisions.
- [CONTRIBUTING.md](CONTRIBUTING.md): how to make changes.

Most core decisions are still open, so the crates are mostly empty on purpose.

## Development

The toolchain is pinned in `rust-toolchain.toml`; `rustup` installs it on first use.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --target wasm32-unknown-unknown --exclude native --exclude transport-native --exclude signaling -- -D warnings
cargo test --workspace
./scripts/check-architecture.sh
```
