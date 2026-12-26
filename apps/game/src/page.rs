//! The loading notice of the page the viewer runs in (index.html `viewerPage`).

use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// What is being done until the world shows.
    #[wasm_bindgen(js_namespace = viewerPage)]
    pub fn stage(what: &str);

    /// The world shows: takes the notice away.
    #[wasm_bindgen(js_namespace = viewerPage)]
    pub fn ready();

    /// The viewer cannot go on.
    #[wasm_bindgen(js_namespace = viewerPage)]
    pub fn failed(why: &str);
}
