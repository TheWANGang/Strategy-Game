# game

A turn-based strategy game with hidden information, written in Rust, playable in
the browser and natively.

The working title is a placeholder.

## Layout

| Path             | Role |
|------------------|------|
| `crates/sim`     | Pure, deterministic rules. No IO, no clock, no floats, no hashed-collection iteration (enforced by lints; see `crates/sim/clippy.toml`). |
| `crates/protocol`| Wire messages between peers, with versioning. |
| `crates/net`     | Transport abstraction: reliable, ordered message channels per peer. |
| `crates/session` | Lobby, host election, and the authority and client roles. Every client contains both roles, so any player can be chosen as host. |
| `apps/web`       | Browser (wasm) presentation layer. |
| `apps/native`    | Native presentation layer. |

Design decisions live in [`docs/adr`](docs/adr).

## Development

The toolchain is pinned in `rust-toolchain.toml`; `rustup` installs it on first use.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --target wasm32-unknown-unknown --exclude native -- -D warnings
cargo test --workspace
```
