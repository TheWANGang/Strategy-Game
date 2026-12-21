//! Browser demonstration of the peer mesh, leadership, and turn-state APIs.
#![warn(missing_docs)]

#[cfg(any(target_arch = "wasm32", test))]
mod wire;

#[cfg(any(target_arch = "wasm32", test))]
mod election_grace;

#[cfg(any(target_arch = "wasm32", test))]
mod election_timeout;

#[cfg(any(target_arch = "wasm32", test))]
mod leadership_continuity;

#[cfg(any(target_arch = "wasm32", test))]
mod player_alias;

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
    NominateSelf,
    Vote(String),
    SetAlias(String),
    SelectElectionCandidate(String),
    ApproveAdmission,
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
    ui.set_alias_input(identity.alias());
    ui.set_local_peer(identity.slot(), identity.peer_id(), identity.alias());

    let (commands_tx, commands_rx) = mpsc::unbounded();
    ui.bind(commands_tx)?;
    if legacy_mode()? {
        wasm_bindgen_futures::spawn_local(runtime::run(ui, identity, commands_rx));
    } else {
        wasm_bindgen_futures::spawn_local(client_runtime::run(ui, identity, commands_rx));
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn legacy_mode() -> Result<bool, JsValue> {
    let search = web_sys::window()
        .ok_or_else(|| JsValue::from_str("browser window is unavailable"))?
        .location()
        .search()?;
    let params = web_sys::UrlSearchParams::new_with_str(&search)?;
    Ok(params.get("legacy").as_deref() == Some("1"))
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
    use super::wire::{
        AcceptedAction, ActionBundle, CheckpointTurnWindow, DemoAction, DemoMessage,
        GameCheckpoint, GameStateSnapshot, RosterChangeProof, RosterChangeProposal,
        SignedActionBundle, SignedGameCheckpoint, SignedRosterChangeApproval, UnsignedCertificate,
        action_bundle_bytes, decode_message, encode_message, unsigned_certificate_bytes,
    };

    #[test]
    fn action_bundle_messages_round_trip() {
        let bundle = ActionBundle {
            game_id: "a1b2".into(),
            roster_epoch: 2,
            turn: 3,
            term: 4,
            seat: 1,
            actions: vec![
                DemoAction::MoveUnit { unit: 4, to: 9 },
                DemoAction::Construct {
                    structure: 2,
                    at: 11,
                },
            ],
        };
        let signed = SignedActionBundle {
            bundle: bundle.clone(),
            signature: vec![1, 2, 3],
        };
        let certificate = UnsignedCertificate {
            game_id: "a1b2".into(),
            turn: 3,
            term: 4,
            previous_turn: Some(2),
            bundles: vec![signed.clone()],
            accepted: bundle
                .actions
                .iter()
                .cloned()
                .map(|action| AcceptedAction {
                    seat: 1,
                    action,
                    origin: "player".into(),
                })
                .collect(),
            result: "2 actions accepted".into(),
        };
        let certificate_bytes =
            unsigned_certificate_bytes(&certificate).expect("encode unsigned certificate");
        let mut changed_certificate = certificate.clone();
        changed_certificate.bundles[0].bundle.actions.reverse();
        assert_ne!(
            certificate_bytes,
            unsigned_certificate_bytes(&changed_certificate).expect("encode changed certificate")
        );
        let messages = [
            DemoMessage::ActionBundleRequest {
                bundle: bundle.clone(),
            },
            DemoMessage::ActionBundleSigned {
                bundle: signed.clone(),
            },
            DemoMessage::ActionBundleBroadcast {
                bundle: signed.clone(),
            },
            DemoMessage::TurnCertificate {
                body: certificate,
                signature: vec![8, 9, 10],
            },
        ];
        for message in messages {
            let bytes = encode_message(&message).expect("encode action bundle message");
            assert_eq!(
                decode_message(&bytes).expect("decode action bundle message"),
                message
            );
        }
    }

    #[test]
    fn action_bundle_signature_binds_the_ordered_actions_and_context() {
        use ed25519_dalek::{Signer, SigningKey, Verifier};

        let key = SigningKey::from_bytes(&[7; 32]);
        let bundle = ActionBundle {
            game_id: "a1b2".into(),
            roster_epoch: 2,
            turn: 3,
            term: 4,
            seat: 1,
            actions: vec![
                DemoAction::MoveUnit { unit: 4, to: 9 },
                DemoAction::Construct {
                    structure: 2,
                    at: 11,
                },
            ],
        };
        let statement = action_bundle_bytes(&bundle).expect("encode action bundle");
        let signature = key.sign(&statement);
        key.verifying_key()
            .verify(&statement, &signature)
            .expect("verify signed bundle");

        let mut reordered = bundle.clone();
        reordered.actions.reverse();
        let reordered_statement = action_bundle_bytes(&reordered).expect("encode reordered bundle");
        assert!(
            key.verifying_key()
                .verify(&reordered_statement, &signature)
                .is_err()
        );

        let mut stale_context = bundle;
        stale_context.turn += 1;
        let stale_statement = action_bundle_bytes(&stale_context).expect("encode stale bundle");
        assert!(
            key.verifying_key()
                .verify(&stale_statement, &signature)
                .is_err()
        );
    }

    #[test]
    fn player_alias_messages_round_trip() {
        let message = DemoMessage::PlayerAlias {
            alias: "AmberFox-1234".into(),
        };
        let bytes = encode_message(&message).expect("encode player alias");
        assert_eq!(
            decode_message(&bytes).expect("decode player alias"),
            message
        );
    }

    #[test]
    fn game_discovery_and_late_join_messages_round_trip() {
        let proposal = RosterChangeProposal {
            game_id: "a1b2".into(),
            old_epoch: 1,
            new_epoch: 2,
            proposer: "leader".into(),
            added_peer: "joiner".into(),
            new_roster: vec!["leader".into(), "joiner".into()],
        };
        let signed_approval = SignedRosterChangeApproval {
            proposal: proposal.clone(),
            voter: "leader".into(),
            signature: vec![1, 2, 3],
        };
        let messages = [
            DemoMessage::GameStateRequest {
                requester: "joiner".into(),
            },
            DemoMessage::NoActiveGame {
                requester: "joiner".into(),
            },
            DemoMessage::GameStateSnapshot {
                snapshot: GameStateSnapshot {
                    game_id: "a1b2".into(),
                    initial_roster: vec!["leader".into()],
                    initial_roster_epoch: 1,
                    roster: vec!["leader".into()],
                    roster_epoch: 1,
                    candidate: "leader".into(),
                    leader: "leader".into(),
                    term: 1,
                    turn: 0,
                    previous_turn: None,
                    turn_phase: "Open".into(),
                    last_result: None,
                    leadership_proof: Vec::new(),
                    history: Vec::new(),
                },
            },
            DemoMessage::RosterChangeProposal {
                proposal: proposal.clone(),
            },
            DemoMessage::RosterChangeApproval {
                approval: signed_approval.clone(),
            },
            DemoMessage::RosterChangeCertificate {
                certificate: RosterChangeProof {
                    proposal: proposal.clone(),
                    approvals: vec![signed_approval.clone()],
                },
            },
            DemoMessage::RosterActivated {
                certificate: RosterChangeProof {
                    proposal,
                    approvals: vec![signed_approval],
                },
                turn: UnsignedCertificate {
                    game_id: "a1b2".into(),
                    turn: 0,
                    term: 1,
                    previous_turn: None,
                    bundles: Vec::new(),
                    accepted: Vec::new(),
                    result: "0 actions accepted".into(),
                },
                turn_signature: vec![4, 5, 6],
            },
        ];
        for message in messages {
            let bytes = encode_message(&message).expect("encode admission message");
            assert_eq!(
                decode_message(&bytes).expect("decode admission message"),
                message
            );
        }
    }

    #[test]
    fn game_checkpoint_messages_round_trip() {
        let message = DemoMessage::GameCheckpoint {
            checkpoint: Box::new(SignedGameCheckpoint {
                checkpoint: GameCheckpoint {
                    sequence: 4,
                    game_id: "a1b2".into(),
                    initial_roster: vec!["leader".into()],
                    initial_roster_epoch: 1,
                    roster: vec!["leader".into()],
                    roster_epoch: 1,
                    candidate: "leader".into(),
                    leader: "leader".into(),
                    term: 1,
                    turn: 3,
                    previous_turn: Some(2),
                    last_result: Some("turn complete".into()),
                    turn_window: CheckpointTurnWindow::Open,
                    leadership_proof: vec![1, 2, 3],
                    history: Vec::new(),
                    signed_bundles: Vec::new(),
                    collected_bundles: Vec::new(),
                    readiness: Vec::new(),
                    coordinator: None,
                    pending_roster_change: None,
                },
                signature: vec![4, 5, 6],
            }),
        };
        let bytes = encode_message(&message).expect("encode checkpoint message");
        assert_eq!(
            decode_message(&bytes).expect("decode checkpoint message"),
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
