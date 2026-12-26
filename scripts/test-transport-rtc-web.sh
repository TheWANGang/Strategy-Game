#!/usr/bin/env bash
# Tests the transport-rtc crate in a real browser, and between a browser and a native peer.
#
# Needs Firefox with geckodriver, or Chrome with chromedriver, and the
# wasm-bindgen-cli version that matches Cargo.lock. GECKODRIVER or CHROMEDRIVER
# choose the driver.
set -euo pipefail
cd "$(dirname "$0")/.."

export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner
export WASM_BINDGEN_TEST_TIMEOUT="${WASM_BINDGEN_TEST_TIMEOUT:-60}"

target=wasm32-unknown-unknown
cargo build -p transport-rtc --example interop
cargo test -p transport-rtc --target "$target" --test web --test interop --no-run

"${CARGO_TARGET_DIR:-target}/debug/examples/interop" &
native=$!
trap 'kill "$native" 2>/dev/null || true' EXIT

# Each in a browser of its own, at the same time.
cargo test -p transport-rtc --target "$target" --test web &
web=$!
status=0
cargo test -p transport-rtc --target "$target" --test interop -- --include-ignored || status=1
wait "$web" || status=1
exit "$status"
