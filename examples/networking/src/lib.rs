//! Browser demonstration of the peer mesh, leadership, and turn-state APIs.
#![warn(missing_docs)]

#[cfg(any(target_arch = "wasm32", test))]
mod wire;

#[cfg(target_arch = "wasm32")]
mod clock;
#[cfg(target_arch = "wasm32")]
mod identity;
#[cfg(target_arch = "wasm32")]
mod runtime;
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
    Vote,
    AddAction(wire::DemoAction),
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
    ui.set_local_peer(identity.slot(), identity.peer_id());

    let (commands_tx, commands_rx) = mpsc::unbounded();
    ui.bind(commands_tx)?;
    wasm_bindgen_futures::spawn_local(runtime::run(ui, identity, commands_rx));
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn identity_slot() -> Result<String, JsValue> {
    let search = web_sys::window()
        .ok_or_else(|| JsValue::from_str("browser window is unavailable"))?
        .location()
        .search()?;
    let slot = search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|parameter| parameter.split_once('='))
        .find_map(|(key, value)| (key == "identity").then_some(value));
    Ok(slot.unwrap_or("player-1").to_owned())
}

#[cfg(test)]
mod tests {
    use super::wire::{DemoAction, DemoMessage, decode_message, encode_message};

    #[test]
    fn demo_messages_round_trip() {
        let message = DemoMessage::ActionAdded {
            game_id: "a1b2".into(),
            turn: 3,
            term: 2,
            seat: 1,
            action: DemoAction::MoveUnit { unit: 4, to: 9 },
        };
        let bytes = encode_message(&message).expect("encode demo message");
        assert_eq!(
            decode_message(&bytes).expect("decode demo message"),
            message
        );
    }

    #[test]
    fn rejects_unknown_demo_protocol_versions() {
        let bytes = br#"{"version":99,"message":{"type":"ready","game_id":"x","turn":1,"term":1,"seat":0,"revision":0,"ready":true}}"#;
        assert!(decode_message(bytes).is_err_and(|error| {
            error
                .to_string()
                .contains("unsupported demo protocol version")
        }));
    }
}
