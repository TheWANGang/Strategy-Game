# Strategy-Game

A turn-based strategy game with hidden information, written in Rust, playable
natively. Mesh transport is specified in [docs/net](docs/net/README.md).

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
