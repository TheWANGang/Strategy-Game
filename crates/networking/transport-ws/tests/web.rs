//! The scenarios in a browser. They need `examples/server.rs` running;
//! `scripts/test-transport-ws-web.sh` runs both.
#![cfg(target_arch = "wasm32")]

mod common;

use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

async fn run<F: Future<Output = ()>>(scenario: impl FnOnce(String) -> F) {
    scenario("ws://127.0.0.1:9178".into()).await;
}

common::all_scenarios!(#[wasm_bindgen_test]);
