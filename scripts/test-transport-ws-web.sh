#!/usr/bin/env bash
# Tests the transport-ws crate in a real browser, against a native test server.
#
# Needs what scripts/test-transport-rtc-web.sh needs.
set -euo pipefail
cd "$(dirname "$0")/.."

export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner
export WASM_BINDGEN_TEST_TIMEOUT="${WASM_BINDGEN_TEST_TIMEOUT:-90}"

target=wasm32-unknown-unknown
cargo build -p transport-ws --example server
cargo test -p transport-ws --target "$target" --test web --no-run

"${CARGO_TARGET_DIR:-target}/debug/examples/server" &
server=$!
trap 'kill "$server" 2>/dev/null || true' EXIT

cargo test -p transport-ws --target "$target" --test web
