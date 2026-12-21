//! Browser demonstration of the peer mesh, leadership, and turn-state APIs.
#![warn(missing_docs)]

#[cfg(any(target_arch = "wasm32", test))]
mod client_adapter;
#[cfg(any(target_arch = "wasm32", test))]
mod client_types;
#[cfg(any(target_arch = "wasm32", test))]
// Protobuf output is generated during the build and should not receive manual lint fixes.
#[allow(clippy::all, clippy::pedantic, dead_code)]
mod proto {
    include!(concat!(env!("OUT_DIR"), "/networking_demo.rs"));
}
#[cfg(target_arch = "wasm32")]
mod client_runtime;
#[cfg(target_arch = "wasm32")]
mod clock;
#[cfg(any(target_arch = "wasm32", test))]
mod demo_action;
#[cfg(target_arch = "wasm32")]
mod identity;
#[cfg(any(target_arch = "wasm32", test))]
mod player_alias;
#[cfg(target_arch = "wasm32")]
mod ui;

#[cfg(target_arch = "wasm32")]
use futures_channel::mpsc;
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
pub(crate) enum Command {
    Connect {
        signaling_url: String,
        room_id: String,
    },
    Disconnect,
    StartGame,
    NominateSelf,
    Vote(String),
    SetAlias(String),
    SelectElectionCandidate(String),
    ApproveAdmission,
    AddAction(demo_action::DemoAction),
    ToggleReady,
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
/// Initialize the browser UI and networking event loop.
///
/// # Errors
///
/// Returns an error if browser storage, the page elements, or UI event handlers
/// cannot be initialized.
pub fn start() -> Result<(), JsValue> {
    let ui = Rc::new(ui::Ui::new()?);
    let slot = match identity_slot() {
        Ok(slot) => slot,
        Err(error) => {
            ui.set_error(&format!("Could not read identity slot: {error:?}"));
            return Err(error);
        }
    };
    let identity = match identity::Identity::load(slot) {
        Ok(identity) => identity,
        Err(error) => {
            ui.set_error(&format!("Could not load browser identity: {error:?}"));
            return Err(error);
        }
    };
    ui.set_alias_input(identity.alias());
    ui.set_local_peer(identity.slot(), identity.peer_id(), identity.alias());

    let (commands_tx, commands_rx) = mpsc::unbounded();
    ui.bind(commands_tx)?;
    wasm_bindgen_futures::spawn_local(client_runtime::run(ui, identity, commands_rx));
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn identity_slot() -> Result<String, JsValue> {
    const TAB_IDENTITY_KEY: &str = "strategy-game.networking-demo.tab-identity.v1";

    let search = web_sys::window()
        .ok_or_else(|| JsValue::from_str("browser window is unavailable"))?
        .location()
        .search()?;
    let params = web_sys::UrlSearchParams::new_with_str(&search)?;
    if let Some(slot) = params.get("key").or_else(|| params.get("identity")) {
        return Ok(slot);
    }

    let window =
        web_sys::window().ok_or_else(|| JsValue::from_str("browser window is unavailable"))?;
    let storage = window
        .session_storage()?
        .ok_or_else(|| JsValue::from_str("browser session storage is unavailable"))?;
    if let Some(slot) = storage.get_item(TAB_IDENTITY_KEY)? {
        return Ok(slot);
    }

    let slot = format!(
        "tab-{}",
        identity::encode_hex(&identity::random_bytes::<16>()?)
    );
    storage.set_item(TAB_IDENTITY_KEY, &slot)?;
    Ok(slot)
}
