//! Two browser peers connected to each other.
#![cfg(target_arch = "wasm32")]

mod common;

use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

common::all_scenarios!(#[wasm_bindgen_test]);
