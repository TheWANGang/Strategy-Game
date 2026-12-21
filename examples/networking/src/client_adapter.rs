use std::fmt;

#[cfg(target_arch = "wasm32")]
use leadership::PersistedState;
use leadership::{GameId, Roster, RosterChangeApproval, RosterChangeCertificate};
use mesh::PeerId;
use netclient::{
    ActionBatch, ClientCodec, ClientMessage, ClientMessageFor, CommittedRosterChange,
    RosterChangeProposal, SignedActionBatch,
};
#[cfg(target_arch = "wasm32")]
use netclient::{ClientAuth, LeadershipStore};
use serde::{Deserialize, Serialize};
use turnstate::{
    Action, ActionOrigin, CertificateBody, LeadershipTerm, ResolvedAction, SeatId,
    SignedCertificate, TurnContext, TurnId,
};

#[cfg(target_arch = "wasm32")]
use crate::identity::Identity;
use crate::wire::DemoMessage;

const CLIENT_WIRE_VERSION: u8 = 1;
const ACTION_BATCH_DOMAIN: &[u8] = b"strategy-game.networking-demo.client-action-batch.v1\0";
const TURN_CERTIFICATE_DOMAIN: &[u8] =
    b"strategy-game.networking-demo.client-turn-certificate.v1\0";

#[derive(Debug)]
pub(crate) struct AdapterError(String);

impl AdapterError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for AdapterError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for AdapterError {}

#[derive(Clone)]
#[cfg(target_arch = "wasm32")]
pub(crate) struct DemoAuth(pub(crate) Identity);

#[cfg(target_arch = "wasm32")]
impl ClientAuth for DemoAuth {
    type Error = AdapterError;

    fn peer_id(&self) -> PeerId {
        self.0.peer_id()
    }

    fn sign(&self, statement: &[u8]) -> Result<Vec<u8>, Self::Error> {
        Ok(self.0.sign_bytes(statement))
    }

    fn verify(
        &self,
        peer: PeerId,
        statement: &[u8],
        signature: &[u8],
    ) -> Result<bool, Self::Error> {
        Ok(Identity::verify_bytes(peer, statement, signature))
    }
}

#[derive(Clone)]
#[cfg(target_arch = "wasm32")]
pub(crate) struct BrowserLeadershipStore(pub(crate) Identity);

#[cfg(target_arch = "wasm32")]
impl LeadershipStore for BrowserLeadershipStore {
    type Error = AdapterError;

    fn load(
        &self,
        game_id: &GameId,
        roster_epoch: u64,
    ) -> Result<Option<PersistedState>, Self::Error> {
        self.0
            .load_vote(game_id, roster_epoch)
            .map(Some)
            .map_err(|error| js_error(&error))
    }

    fn save(&self, state: &PersistedState) -> Result<(), Self::Error> {
        self.0.save_vote(state).map_err(|error| js_error(&error))
    }

    fn load_roster_approval(
        &self,
        game_id: &GameId,
        old_roster_epoch: u64,
    ) -> Result<Option<(PeerId, Vec<u8>)>, Self::Error> {
        self.0
            .load_client_roster_approval(game_id, old_roster_epoch)
            .map_err(|error| js_error(&error))
    }

    fn save_roster_approval(
        &self,
        game_id: &GameId,
        old_roster_epoch: u64,
        added_peer: PeerId,
        signature: &[u8],
    ) -> Result<(), Self::Error> {
        self.0
            .save_client_roster_approval(game_id, old_roster_epoch, added_peer, signature)
            .map_err(|error| js_error(&error))
    }
}

#[cfg(target_arch = "wasm32")]
fn js_error(error: &wasm_bindgen::JsValue) -> AdapterError {
    AdapterError::new(format!("{error:?}"))
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DemoCodec;

#[derive(Debug, Serialize, Deserialize)]
struct Envelope<A, N, R> {
    version: u8,
    message: WireMessage<A, N, R>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
enum WireMessage<A, N, R> {
    GameStarted {
        game_id: Vec<u8>,
        roster_epoch: u64,
        roster: Vec<String>,
    },
    JoinGameRequest {
        game_id: Vec<u8>,
    },
    RosterChangeProposal(RosterChangeWire),
    RosterChangeApproval {
        proposal: RosterChangeWire,
        voter: String,
        signature: Vec<u8>,
    },
    RosterChangeCertificate(RosterChangeWire),
    RefereeRestored {
        game_id: Vec<u8>,
        term: u64,
        signature: Vec<u8>,
    },
    ActionBatchBroadcast {
        batch: BatchWire<A>,
        signature: Vec<u8>,
    },
    Ready {
        context: ContextWire,
        seat: u32,
        revision: u64,
        ready: bool,
    },
    TurnClosing {
        context: ContextWire,
        reason: String,
    },
    TurnCertificate {
        certificate: CertificateWire<A, R>,
        roster_change: Option<RosterChangeWire>,
        roster_change_signature: Option<Vec<u8>>,
    },
    NonLogged(N),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RosterChangeWire {
    game_id: Vec<u8>,
    proposer: String,
    added_peer: String,
    old_epoch: u64,
    old_roster: Vec<String>,
    new_epoch: u64,
    new_roster: Vec<String>,
    seat_assignments: Vec<(String, u32)>,
    leadership_term: u64,
    proposer_signature: Vec<u8>,
    approvals: Vec<ApprovalWire>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ApprovalWire {
    voter: String,
    signature: Vec<u8>,
}

#[derive(Debug, Serialize, Deserialize)]
struct BatchWire<A> {
    context: ContextWire,
    seat: u32,
    actions: Vec<A>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ContextWire {
    game_id: Vec<u8>,
    turn: u64,
    term: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct CertificateWire<A, R> {
    context: ContextWire,
    previous_turn: Option<u64>,
    accepted_actions: Vec<ResolvedActionWire<A>>,
    result: R,
    signature: Vec<u8>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ResolvedActionWire<A> {
    seat: u32,
    origin: String,
    action: A,
}

impl ClientCodec for DemoCodec {
    type Action = crate::wire::DemoAction;
    type NonLoggedEvent = DemoMessage;
    type TurnResult = String;
    type Error = AdapterError;

    fn encode(&self, message: &ClientMessageFor<Self>) -> Result<Vec<u8>, Self::Error> {
        let envelope = Envelope {
            version: CLIENT_WIRE_VERSION,
            message: to_wire(message)?,
        };
        serde_json::to_vec(&envelope).map_err(|error| AdapterError::new(error.to_string()))
    }

    fn decode(&self, bytes: &[u8]) -> Result<ClientMessageFor<Self>, Self::Error> {
        let envelope: Envelope<Self::Action, Self::NonLoggedEvent, Self::TurnResult> =
            serde_json::from_slice(bytes).map_err(|error| AdapterError::new(error.to_string()))?;
        if envelope.version != CLIENT_WIRE_VERSION {
            return Err(AdapterError::new(format!(
                "unsupported client demo message version {}",
                envelope.version
            )));
        }
        from_wire(envelope.message)
    }

    fn action_batch_signing_bytes(
        &self,
        batch: &ActionBatch<Self::Action>,
    ) -> Result<Vec<u8>, Self::Error> {
        let wire = BatchWire {
            context: context_to_wire(&batch.context),
            seat: batch.seat.0,
            actions: batch.actions.clone(),
        };
        let mut bytes = ACTION_BATCH_DOMAIN.to_vec();
        bytes.extend(
            serde_json::to_vec(&wire).map_err(|error| AdapterError::new(error.to_string()))?,
        );
        Ok(bytes)
    }

    fn turn_certificate_signing_bytes(
        &self,
        body: &CertificateBody<Self::TurnResult, Self::Action>,
    ) -> Result<Vec<u8>, Self::Error> {
        let wire = certificate_body_to_wire(body)?;
        let mut bytes = TURN_CERTIFICATE_DOMAIN.to_vec();
        bytes.extend(
            serde_json::to_vec(&wire).map_err(|error| AdapterError::new(error.to_string()))?,
        );
        Ok(bytes)
    }
}

fn to_wire(
    message: &ClientMessageFor<DemoCodec>,
) -> Result<WireMessage<crate::wire::DemoAction, DemoMessage, String>, AdapterError> {
    Ok(match message {
        ClientMessage::GameStarted {
            game_id,
            roster_epoch,
            roster,
        } => WireMessage::GameStarted {
            game_id: game_id.clone(),
            roster_epoch: *roster_epoch,
            roster: roster.iter().map(ToString::to_string).collect(),
        },
        ClientMessage::JoinGameRequest { game_id } => WireMessage::JoinGameRequest {
            game_id: game_id.clone(),
        },
        ClientMessage::RosterChangeProposal(proposal) => {
            WireMessage::RosterChangeProposal(proposal_to_wire(proposal))
        }
        ClientMessage::RosterChangeApproval { proposal, approval } => {
            WireMessage::RosterChangeApproval {
                proposal: proposal_to_wire(proposal),
                voter: approval.voter().to_string(),
                signature: approval.signature().to_vec(),
            }
        }
        ClientMessage::RosterChangeCertificate(committed) => {
            WireMessage::RosterChangeCertificate(certificate_to_wire(committed))
        }
        ClientMessage::RefereeRestored {
            game_id,
            term,
            signature,
        } => WireMessage::RefereeRestored {
            game_id: game_id.clone(),
            term: *term,
            signature: signature.clone(),
        },
        ClientMessage::ActionBatchBroadcast(SignedActionBatch { batch, signature }) => {
            WireMessage::ActionBatchBroadcast {
                batch: BatchWire {
                    context: context_to_wire(&batch.context),
                    seat: batch.seat.0,
                    actions: batch.actions.clone(),
                },
                signature: signature.clone(),
            }
        }
        ClientMessage::Ready(update) => WireMessage::Ready {
            context: context_to_wire(&update.context),
            seat: update.seat.0,
            revision: update.revision,
            ready: update.ready,
        },
        ClientMessage::TurnClosing { context, reason } => WireMessage::TurnClosing {
            context: context_to_wire(context),
            reason: format!("{reason:?}"),
        },
        ClientMessage::TurnCertificate {
            certificate,
            roster_change,
            roster_change_signature,
        } => WireMessage::TurnCertificate {
            certificate: signed_certificate_to_wire(certificate)?,
            roster_change: roster_change.as_ref().map(certificate_to_wire),
            roster_change_signature: roster_change_signature.clone(),
        },
        ClientMessage::NonLogged(event) => WireMessage::NonLogged(event.clone()),
    })
}

fn from_wire(
    message: WireMessage<crate::wire::DemoAction, DemoMessage, String>,
) -> Result<ClientMessageFor<DemoCodec>, AdapterError> {
    Ok(match message {
        WireMessage::GameStarted {
            game_id,
            roster_epoch,
            roster,
        } => ClientMessage::GameStarted {
            game_id,
            roster_epoch,
            roster: roster
                .iter()
                .map(|peer| parse_peer(peer))
                .collect::<Result<_, _>>()?,
        },
        WireMessage::JoinGameRequest { game_id } => ClientMessage::JoinGameRequest { game_id },
        WireMessage::RosterChangeProposal(proposal) => {
            ClientMessage::RosterChangeProposal(proposal_from_wire(proposal)?)
        }
        WireMessage::RosterChangeApproval {
            proposal,
            voter,
            signature,
        } => ClientMessage::RosterChangeApproval {
            proposal: proposal_from_wire(proposal)?,
            approval: RosterChangeApproval::new(parse_peer(&voter)?, signature),
        },
        WireMessage::RosterChangeCertificate(certificate) => {
            ClientMessage::RosterChangeCertificate(roster_certificate_from_wire(certificate)?)
        }
        WireMessage::RefereeRestored {
            game_id,
            term,
            signature,
        } => ClientMessage::RefereeRestored {
            game_id,
            term,
            signature,
        },
        WireMessage::ActionBatchBroadcast { batch, signature } => {
            ClientMessage::ActionBatchBroadcast(SignedActionBatch {
                batch: ActionBatch {
                    context: context_from_wire(batch.context)?,
                    seat: SeatId(batch.seat),
                    actions: batch.actions,
                },
                signature,
            })
        }
        WireMessage::Ready {
            context,
            seat,
            revision,
            ready,
        } => ClientMessage::Ready(turnstate::ReadyUpdate {
            context: context_from_wire(context)?,
            seat: SeatId(seat),
            revision,
            ready,
        }),
        WireMessage::TurnClosing { context, reason } => ClientMessage::TurnClosing {
            context: context_from_wire(context)?,
            reason: match reason.as_str() {
                "AllReady" => turnstate::TurnClosingReason::AllReady,
                "TimerExpired" => turnstate::TurnClosingReason::TimerExpired,
                _ => return Err(AdapterError::new("unsupported turn-closing reason")),
            },
        },
        WireMessage::TurnCertificate {
            certificate,
            roster_change,
            roster_change_signature,
        } => ClientMessage::TurnCertificate {
            certificate: turn_certificate_from_wire(certificate)?,
            roster_change: roster_change
                .map(roster_certificate_from_wire)
                .transpose()?,
            roster_change_signature,
        },
        WireMessage::NonLogged(event) => ClientMessage::NonLogged(event),
    })
}

fn proposal_to_wire(proposal: &RosterChangeProposal) -> RosterChangeWire {
    RosterChangeWire {
        game_id: proposal.game_id.clone(),
        proposer: proposal.proposer.to_string(),
        added_peer: proposal.added_peer.to_string(),
        old_epoch: proposal.old_roster.epoch(),
        old_roster: proposal
            .old_roster
            .members()
            .map(|peer| peer.to_string())
            .collect(),
        new_epoch: proposal.new_roster.epoch(),
        new_roster: proposal
            .new_roster
            .members()
            .map(|peer| peer.to_string())
            .collect(),
        seat_assignments: proposal
            .seat_assignments
            .iter()
            .map(|(peer, seat)| (peer.to_string(), seat.0))
            .collect(),
        leadership_term: proposal.leadership_term,
        proposer_signature: proposal.proposer_signature.clone(),
        approvals: Vec::new(),
    }
}

fn certificate_to_wire(committed: &CommittedRosterChange) -> RosterChangeWire {
    let certificate = &committed.certificate;
    let mut wire = proposal_to_wire(&committed.proposal);
    wire.game_id = certificate.game_id().as_bytes().to_vec();
    wire.proposer = certificate.proposer().to_string();
    wire.added_peer = certificate.added_peer().to_string();
    wire.old_epoch = certificate.old_roster().epoch();
    wire.old_roster = certificate
        .old_roster()
        .members()
        .map(|peer| peer.to_string())
        .collect();
    wire.new_epoch = certificate.new_roster().epoch();
    wire.new_roster = certificate
        .new_roster()
        .members()
        .map(|peer| peer.to_string())
        .collect();
    wire.approvals = certificate
        .approvals()
        .iter()
        .map(|approval| ApprovalWire {
            voter: approval.voter().to_string(),
            signature: approval.signature().to_vec(),
        })
        .collect();
    wire
}

fn proposal_from_wire(wire: RosterChangeWire) -> Result<RosterChangeProposal, AdapterError> {
    Ok(RosterChangeProposal {
        game_id: wire.game_id,
        proposer: parse_peer(&wire.proposer)?,
        added_peer: parse_peer(&wire.added_peer)?,
        old_roster: roster_from_wire(wire.old_epoch, &wire.old_roster)?,
        new_roster: roster_from_wire(wire.new_epoch, &wire.new_roster)?,
        seat_assignments: wire
            .seat_assignments
            .iter()
            .map(|(peer, seat)| Ok((parse_peer(peer)?, SeatId(*seat))))
            .collect::<Result<_, AdapterError>>()?,
        leadership_term: wire.leadership_term,
        proposer_signature: wire.proposer_signature,
    })
}

fn roster_certificate_from_wire(
    wire: RosterChangeWire,
) -> Result<CommittedRosterChange, AdapterError> {
    let proposal = proposal_from_wire(RosterChangeWire {
        approvals: Vec::new(),
        ..wire.clone()
    })?;
    let certificate = RosterChangeCertificate::new(
        GameId::new(wire.game_id).map_err(|error| AdapterError::new(error.to_string()))?,
        parse_peer(&wire.proposer)?,
        parse_peer(&wire.added_peer)?,
        roster_from_wire(wire.old_epoch, &wire.old_roster)?,
        roster_from_wire(wire.new_epoch, &wire.new_roster)?,
        wire.approvals
            .into_iter()
            .map(|approval| {
                Ok(RosterChangeApproval::new(
                    parse_peer(&approval.voter)?,
                    approval.signature,
                ))
            })
            .collect::<Result<_, AdapterError>>()?,
    )
    .map_err(|error| AdapterError::new(error.to_string()))?;
    Ok(CommittedRosterChange {
        proposal,
        certificate,
    })
}

fn roster_from_wire(epoch: u64, peers: &[String]) -> Result<Roster, AdapterError> {
    Roster::new(
        epoch,
        peers
            .iter()
            .map(|peer| parse_peer(peer))
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|error| AdapterError::new(error.to_string()))
}

fn parse_peer(peer: &str) -> Result<PeerId, AdapterError> {
    if peer.len() != 64 {
        return Err(AdapterError::new(
            "peer id must contain 64 hexadecimal characters",
        ));
    }
    let bytes = peer
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let pair =
                std::str::from_utf8(pair).map_err(|error| AdapterError::new(error.to_string()))?;
            u8::from_str_radix(pair, 16).map_err(|error| AdapterError::new(error.to_string()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    PeerId::from_slice(&bytes).map_err(|error| AdapterError::new(error.to_string()))
}

fn context_to_wire(context: &TurnContext) -> ContextWire {
    ContextWire {
        game_id: context.game_id.as_bytes().to_vec(),
        turn: context.turn_id.0,
        term: context.leadership_term.0,
    }
}

fn context_from_wire(context: ContextWire) -> Result<TurnContext, AdapterError> {
    if context.game_id.is_empty() || context.game_id.len() > 256 {
        return Err(AdapterError::new("invalid game id in client message"));
    }
    Ok(TurnContext {
        game_id: turnstate::GameId::new(context.game_id),
        turn_id: TurnId(context.turn),
        leadership_term: LeadershipTerm(context.term),
    })
}

fn certificate_body_to_wire(
    body: &CertificateBody<String, crate::wire::DemoAction>,
) -> Result<CertificateWire<crate::wire::DemoAction, String>, AdapterError> {
    Ok(CertificateWire {
        context: context_to_wire(&body.context),
        previous_turn: body.previous_turn.map(|turn| turn.0),
        accepted_actions: body
            .accepted_actions
            .iter()
            .map(|resolved| {
                let Action::Custom(action) = &resolved.action else {
                    return Err(AdapterError::new(
                        "turn certificate contains a non-application action",
                    ));
                };
                Ok(ResolvedActionWire {
                    seat: resolved.seat.0,
                    origin: match resolved.origin {
                        ActionOrigin::Player => "player",
                        ActionOrigin::RefereeAi => "referee_ai",
                    }
                    .to_owned(),
                    action: action.clone(),
                })
            })
            .collect::<Result<_, AdapterError>>()?,
        result: body.result.clone(),
        signature: Vec::new(),
    })
}

fn signed_certificate_to_wire(
    certificate: &SignedCertificate<String, crate::wire::DemoAction>,
) -> Result<CertificateWire<crate::wire::DemoAction, String>, AdapterError> {
    let mut wire = certificate_body_to_wire(&certificate.body)?;
    wire.signature.clone_from(&certificate.signature);
    Ok(wire)
}

fn turn_certificate_from_wire(
    certificate: CertificateWire<crate::wire::DemoAction, String>,
) -> Result<SignedCertificate<String, crate::wire::DemoAction>, AdapterError> {
    Ok(SignedCertificate {
        body: CertificateBody {
            context: context_from_wire(certificate.context)?,
            previous_turn: certificate.previous_turn.map(TurnId),
            accepted_actions: certificate
                .accepted_actions
                .into_iter()
                .map(|action| {
                    Ok(ResolvedAction {
                        seat: SeatId(action.seat),
                        origin: match action.origin.as_str() {
                            "player" => ActionOrigin::Player,
                            "referee_ai" => ActionOrigin::RefereeAi,
                            _ => return Err(AdapterError::new("invalid action origin")),
                        },
                        action: Action::Custom(action.action),
                    })
                })
                .collect::<Result<_, AdapterError>>()?,
            result: certificate.result,
        },
        signature: certificate.signature,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::DemoAction;

    fn peer(value: u8) -> PeerId {
        PeerId::from([value; 32])
    }

    fn context() -> TurnContext {
        TurnContext {
            game_id: turnstate::GameId::new(b"client-demo".to_vec()),
            turn_id: TurnId(3),
            leadership_term: LeadershipTerm(2),
        }
    }

    fn proposal() -> RosterChangeProposal {
        let old_roster = Roster::new(1, [peer(1), peer(2)]).expect("old roster");
        let new_roster = Roster::new(2, [peer(1), peer(2), peer(3)]).expect("new roster");
        RosterChangeProposal {
            game_id: b"client-demo".to_vec(),
            proposer: peer(1),
            added_peer: peer(3),
            old_roster,
            new_roster,
            seat_assignments: vec![
                (peer(1), SeatId(0)),
                (peer(2), SeatId(1)),
                (peer(3), SeatId(2)),
            ],
            leadership_term: 2,
            proposer_signature: vec![9, 8, 7],
        }
    }

    #[test]
    fn client_messages_round_trip_through_the_example_codec() {
        let proposal = proposal();
        let approval = RosterChangeApproval::new(peer(1), vec![4, 5, 6]);
        let certificate = RosterChangeCertificate::new(
            GameId::new(b"client-demo".to_vec()).expect("game id"),
            peer(1),
            peer(3),
            proposal.old_roster.clone(),
            proposal.new_roster.clone(),
            vec![approval.clone()],
        )
        .expect("roster certificate");
        let committed = CommittedRosterChange {
            proposal: proposal.clone(),
            certificate,
        };
        let action = DemoAction::MoveUnit { unit: 5, to: 8 };
        let body = CertificateBody {
            context: context(),
            previous_turn: Some(TurnId(2)),
            accepted_actions: vec![ResolvedAction {
                seat: SeatId(1),
                origin: ActionOrigin::Player,
                action: Action::Custom(action.clone()),
            }],
            result: "accepted".to_owned(),
        };
        let messages = [
            ClientMessage::GameStarted {
                game_id: b"client-demo".to_vec(),
                roster_epoch: 1,
                roster: vec![peer(1), peer(2)],
            },
            ClientMessage::JoinGameRequest {
                game_id: b"client-demo".to_vec(),
            },
            ClientMessage::RosterChangeProposal(proposal.clone()),
            ClientMessage::RosterChangeApproval {
                proposal: proposal.clone(),
                approval,
            },
            ClientMessage::RosterChangeCertificate(committed.clone()),
            ClientMessage::RefereeRestored {
                game_id: b"client-demo".to_vec(),
                term: 2,
                signature: vec![1, 2, 3],
            },
            ClientMessage::ActionBatchBroadcast(SignedActionBatch {
                batch: ActionBatch {
                    context: context(),
                    seat: SeatId(1),
                    actions: vec![action],
                },
                signature: vec![3, 2, 1],
            }),
            ClientMessage::Ready(turnstate::ReadyUpdate {
                context: context(),
                seat: SeatId(1),
                revision: 4,
                ready: true,
            }),
            ClientMessage::TurnClosing {
                context: context(),
                reason: turnstate::TurnClosingReason::AllReady,
            },
            ClientMessage::TurnCertificate {
                certificate: SignedCertificate {
                    body,
                    signature: vec![6, 5, 4],
                },
                roster_change: Some(committed),
                roster_change_signature: Some(vec![7, 8, 9]),
            },
            ClientMessage::NonLogged(DemoMessage::PlayerAlias {
                alias: "AmberFox".to_owned(),
            }),
        ];

        for message in messages {
            let encoded = DemoCodec.encode(&message).expect("encode client message");
            let decoded = DemoCodec.decode(&encoded).expect("decode client message");
            assert_eq!(decoded, message);
        }
    }

    #[test]
    fn signing_encodings_bind_action_order_and_certificate_result() {
        let first = ActionBatch {
            context: context(),
            seat: SeatId(1),
            actions: vec![
                DemoAction::MoveUnit { unit: 5, to: 8 },
                DemoAction::Construct {
                    structure: 2,
                    at: 11,
                },
            ],
        };
        let mut reordered = first.clone();
        reordered.actions.reverse();
        assert_ne!(
            DemoCodec
                .action_batch_signing_bytes(&first)
                .expect("signing bytes"),
            DemoCodec
                .action_batch_signing_bytes(&reordered)
                .expect("reordered signing bytes")
        );

        let mut certificate = CertificateBody {
            context: context(),
            previous_turn: Some(TurnId(2)),
            accepted_actions: Vec::new(),
            result: "accepted".to_owned(),
        };
        let original = DemoCodec
            .turn_certificate_signing_bytes(&certificate)
            .expect("certificate signing bytes");
        certificate.result = "different result".to_owned();
        assert_ne!(
            original,
            DemoCodec
                .turn_certificate_signing_bytes(&certificate)
                .expect("changed certificate signing bytes")
        );
    }

    #[test]
    fn decoder_rejects_an_unsupported_client_wire_version() {
        let bytes = br#"{"version":99,"message":{"type":"game_started","data":{"game_id":[],"roster_epoch":1,"roster":[]}}}"#;
        assert!(
            DemoCodec
                .decode(bytes)
                .is_err_and(|error| error.to_string().contains("unsupported client demo"))
        );
    }
}
