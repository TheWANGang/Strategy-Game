use std::fmt;

#[cfg(target_arch = "wasm32")]
use leadership::PersistedState;
use leadership::{GameId, Roster, RosterChangeApproval, RosterChangeCertificate};
use mesh::PeerId;
use netclient::{
    ActionBatch, ClientCodec, ClientMessage, ClientMessageFor, CommittedRosterChange,
    RestoredGameState, RosterChangeProposal, SignedActionBatch,
};
#[cfg(target_arch = "wasm32")]
use netclient::{ClientAuth, LeadershipStore};
use prost::Message;
use turnstate::{
    Action, ActionOrigin, AttributedLog, CertificateBody, LeadershipTerm, LogEntry, ResolvedAction,
    SeatId, SignedCertificate, TurnContext, TurnId, TurnPhase,
};

use crate::client_types::{
    ClientActionBundle, ClientActionTurn, ClientAppEvent, ClientGameStateSnapshot,
};
use crate::demo_action::DemoAction;
#[cfg(target_arch = "wasm32")]
use crate::identity::Identity;
use crate::proto;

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

impl ClientCodec for DemoCodec {
    type Action = DemoAction;
    type NonLoggedEvent = ClientAppEvent;
    type TurnResult = String;
    type Error = AdapterError;

    fn encode(&self, message: &ClientMessageFor<Self>) -> Result<Vec<u8>, Self::Error> {
        Ok(to_wire(message)?.encode_to_vec())
    }

    fn decode(&self, bytes: &[u8]) -> Result<ClientMessageFor<Self>, Self::Error> {
        let envelope = proto::ClientEnvelope::decode(bytes)
            .map_err(|error| AdapterError::new(error.to_string()))?;
        from_wire(envelope)
    }

    fn action_batch_signing_bytes(
        &self,
        batch: &ActionBatch<Self::Action>,
    ) -> Result<Vec<u8>, Self::Error> {
        let wire = proto::ActionBatch {
            context: Some(context_to_wire(&batch.context)),
            seat: batch.seat.0,
            actions: batch.actions.iter().map(action_to_wire).collect(),
        };
        let mut bytes = ACTION_BATCH_DOMAIN.to_vec();
        bytes.extend(wire.encode_to_vec());
        Ok(bytes)
    }

    fn turn_certificate_signing_bytes(
        &self,
        body: &CertificateBody<Self::TurnResult, Self::Action>,
    ) -> Result<Vec<u8>, Self::Error> {
        let wire = certificate_body_to_wire(body)?;
        let mut bytes = TURN_CERTIFICATE_DOMAIN.to_vec();
        bytes.extend(wire.encode_to_vec());
        Ok(bytes)
    }
}

fn to_wire(message: &ClientMessageFor<DemoCodec>) -> Result<proto::ClientEnvelope, AdapterError> {
    use proto::client_envelope::Message;

    let message = match message {
        ClientMessage::GameStarted {
            game_id,
            roster_epoch,
            roster,
        } => Message::GameStarted(proto::GameStarted {
            game_id: game_id.clone(),
            roster_epoch: *roster_epoch,
            roster: roster.iter().map(|peer| peer.as_bytes().to_vec()).collect(),
        }),
        ClientMessage::JoinGameRequest { game_id } => {
            Message::JoinGameRequest(proto::JoinGameRequest {
                game_id: game_id.clone(),
            })
        }
        ClientMessage::RosterChangeProposal(proposal) => {
            Message::RosterChangeProposal(proposal_to_wire(proposal))
        }
        ClientMessage::RosterChangeApproval { proposal, approval } => {
            Message::RosterChangeApproval(proto::RosterChangeApproval {
                proposal: Some(proposal_to_wire(proposal)),
                voter: approval.voter().as_bytes().to_vec(),
                signature: approval.signature().to_vec(),
            })
        }
        ClientMessage::RosterChangeCertificate(committed) => {
            Message::RosterChangeCertificate(certificate_to_wire(committed))
        }
        ClientMessage::RefereeRestored {
            game_id,
            term,
            signature,
        } => Message::RefereeRestored(proto::RefereeRestored {
            game_id: game_id.clone(),
            term: *term,
            signature: signature.clone(),
        }),
        ClientMessage::ActionBatchBroadcast(signed) => {
            Message::ActionBatchBroadcast(signed_batch_to_wire(signed))
        }
        ClientMessage::Ready(update) => Message::Ready(proto::ReadyUpdate {
            context: Some(context_to_wire(&update.context)),
            seat: update.seat.0,
            revision: update.revision,
            ready: update.ready,
        }),
        ClientMessage::TurnClosing { context, reason } => {
            let reason = match reason {
                turnstate::TurnClosingReason::AllReady => proto::TurnClosingReason::AllReady as i32,
                turnstate::TurnClosingReason::TimerExpired => {
                    proto::TurnClosingReason::TimerExpired as i32
                }
            };
            Message::TurnClosing(proto::TurnClosing {
                context: Some(context_to_wire(context)),
                reason,
            })
        }
        ClientMessage::TurnCertificate {
            certificate,
            signed_batches,
            roster_change,
            roster_change_signature,
        } => {
            let mut wire = signed_certificate_to_wire(certificate)?;
            wire.signature.clone_from(&certificate.signature);
            Message::TurnCertificate(proto::TurnCertificate {
                certificate: Some(wire),
                roster_change: roster_change.as_ref().map(certificate_to_wire),
                roster_change_signature: roster_change_signature.clone(),
                signed_batches: signed_batches.iter().map(signed_batch_to_wire).collect(),
            })
        }
        ClientMessage::NonLogged(event) => Message::NonLogged(application_event_to_wire(event)?),
    };
    Ok(proto::ClientEnvelope {
        message: Some(message),
    })
}

#[allow(clippy::too_many_lines)]
fn from_wire(envelope: proto::ClientEnvelope) -> Result<ClientMessageFor<DemoCodec>, AdapterError> {
    use proto::client_envelope::Message;

    Ok(
        match envelope
            .message
            .ok_or_else(|| AdapterError::new("client protobuf message is empty"))?
        {
            Message::GameStarted(message) => ClientMessage::GameStarted {
                game_id: message.game_id,
                roster_epoch: message.roster_epoch,
                roster: message
                    .roster
                    .iter()
                    .map(|peer| parse_peer(peer))
                    .collect::<Result<_, _>>()?,
            },
            Message::JoinGameRequest(message) => ClientMessage::JoinGameRequest {
                game_id: message.game_id,
            },
            Message::RosterChangeProposal(proposal) => {
                ClientMessage::RosterChangeProposal(proposal_from_wire(proposal)?)
            }
            Message::RosterChangeApproval(message) => {
                let proposal = message
                    .proposal
                    .ok_or_else(|| AdapterError::new("roster approval has no proposal"))?;
                ClientMessage::RosterChangeApproval {
                    proposal: proposal_from_wire(proposal)?,
                    approval: RosterChangeApproval::new(
                        parse_peer(&message.voter)?,
                        message.signature,
                    ),
                }
            }
            Message::RosterChangeCertificate(certificate) => {
                ClientMessage::RosterChangeCertificate(roster_certificate_from_wire(certificate)?)
            }
            Message::RefereeRestored(message) => ClientMessage::RefereeRestored {
                game_id: message.game_id,
                term: message.term,
                signature: message.signature,
            },
            Message::ActionBatchBroadcast(message) => {
                ClientMessage::ActionBatchBroadcast(signed_batch_from_wire(message)?)
            }
            Message::Ready(message) => ClientMessage::Ready(turnstate::ReadyUpdate {
                context: context_from_wire(
                    message
                        .context
                        .ok_or_else(|| AdapterError::new("ready update has no context"))?,
                )?,
                seat: SeatId(message.seat),
                revision: message.revision,
                ready: message.ready,
            }),
            Message::TurnClosing(message) => ClientMessage::TurnClosing {
                context: context_from_wire(
                    message
                        .context
                        .ok_or_else(|| AdapterError::new("turn-close message has no context"))?,
                )?,
                reason: match proto::TurnClosingReason::try_from(message.reason)
                    .map_err(|error| AdapterError::new(error.to_string()))?
                {
                    proto::TurnClosingReason::AllReady => turnstate::TurnClosingReason::AllReady,
                    proto::TurnClosingReason::TimerExpired => {
                        turnstate::TurnClosingReason::TimerExpired
                    }
                    proto::TurnClosingReason::Unspecified => {
                        return Err(AdapterError::new("turn-close message has no reason"));
                    }
                },
            },
            Message::TurnCertificate(message) => {
                let certificate = message.certificate.ok_or_else(|| {
                    AdapterError::new("turn-certificate message has no certificate")
                })?;
                ClientMessage::TurnCertificate {
                    certificate: turn_certificate_from_wire(certificate)?,
                    signed_batches: message
                        .signed_batches
                        .into_iter()
                        .map(signed_batch_from_wire)
                        .collect::<Result<_, _>>()?,
                    roster_change: message
                        .roster_change
                        .map(roster_certificate_from_wire)
                        .transpose()?,
                    roster_change_signature: message.roster_change_signature,
                }
            }
            Message::NonLogged(event) => {
                ClientMessage::NonLogged(application_event_from_wire(event)?)
            }
        },
    )
}

fn application_event_to_wire(
    event: &ClientAppEvent,
) -> Result<proto::ApplicationEvent, AdapterError> {
    use proto::application_event::Event;

    let event = match event {
        ClientAppEvent::PlayerAlias(alias) => Event::PlayerAlias(proto::PlayerAlias {
            alias: alias.clone(),
        }),
        ClientAppEvent::ClientStateRequest => {
            Event::ClientStateRequest(proto::ClientStateRequest {})
        }
        ClientAppEvent::NoActiveGame => Event::NoActiveGame(proto::NoActiveGame {}),
        ClientAppEvent::ClientStateSnapshot(snapshot) => {
            Event::ClientStateSnapshot(snapshot_to_wire(snapshot)?)
        }
    };
    Ok(proto::ApplicationEvent { event: Some(event) })
}

fn application_event_from_wire(
    event: proto::ApplicationEvent,
) -> Result<ClientAppEvent, AdapterError> {
    use proto::application_event::Event;

    Ok(
        match event
            .event
            .ok_or_else(|| AdapterError::new("client application event is empty"))?
        {
            Event::PlayerAlias(message) => ClientAppEvent::PlayerAlias(message.alias),
            Event::ClientStateRequest(_) => ClientAppEvent::ClientStateRequest,
            Event::NoActiveGame(_) => ClientAppEvent::NoActiveGame,
            Event::ClientStateSnapshot(snapshot) => {
                ClientAppEvent::ClientStateSnapshot(Box::new(snapshot_from_wire(snapshot)?))
            }
        },
    )
}

fn snapshot_to_wire(
    snapshot: &ClientGameStateSnapshot,
) -> Result<proto::ClientStateSnapshot, AdapterError> {
    Ok(proto::ClientStateSnapshot {
        game_id: snapshot.game_id.clone(),
        sequence: snapshot.sequence,
        last_completed_turn: snapshot.last_completed_turn,
        history: snapshot
            .history
            .iter()
            .map(|turn| {
                Ok(proto::ActionTurn {
                    turn: turn.turn,
                    bundles: turn
                        .bundles
                        .iter()
                        .map(|bundle| proto::ActionBundle {
                            seat: bundle.seat,
                            actions: bundle.actions.iter().map(action_to_wire).collect(),
                        })
                        .collect(),
                })
            })
            .collect::<Result<_, AdapterError>>()?,
        network_checkpoint: Some(network_checkpoint_to_wire(&snapshot.network_state)?),
        signature: snapshot.signature.clone(),
    })
}

pub(crate) fn snapshot_signing_bytes(
    snapshot: &ClientGameStateSnapshot,
) -> Result<Vec<u8>, AdapterError> {
    let mut unsigned = snapshot.clone();
    unsigned.signature.clear();
    let mut statement = b"strategy-game.networking-demo.client-state-snapshot.v1\0".to_vec();
    statement.extend_from_slice(&snapshot_to_wire(&unsigned)?.encode_to_vec());
    Ok(statement)
}

fn snapshot_from_wire(
    snapshot: proto::ClientStateSnapshot,
) -> Result<ClientGameStateSnapshot, AdapterError> {
    Ok(ClientGameStateSnapshot {
        game_id: snapshot.game_id,
        sequence: snapshot.sequence,
        last_completed_turn: snapshot.last_completed_turn,
        history: snapshot
            .history
            .into_iter()
            .map(|turn| {
                Ok(ClientActionTurn {
                    turn: turn.turn,
                    bundles: turn
                        .bundles
                        .into_iter()
                        .map(|bundle| {
                            Ok(ClientActionBundle {
                                seat: bundle.seat,
                                actions: bundle
                                    .actions
                                    .iter()
                                    .map(action_from_wire)
                                    .collect::<Result<_, _>>()?,
                            })
                        })
                        .collect::<Result<_, AdapterError>>()?,
                })
            })
            .collect::<Result<_, AdapterError>>()?,
        network_state: network_checkpoint_from_wire(
            snapshot
                .network_checkpoint
                .ok_or_else(|| AdapterError::new("client snapshot has no network checkpoint"))?,
        )?,
        signature: snapshot.signature,
    })
}

fn network_checkpoint_to_wire(
    state: &RestoredGameState<DemoAction, String>,
) -> Result<proto::ClientNetworkCheckpoint, AdapterError> {
    Ok(proto::ClientNetworkCheckpoint {
        game_id: state.game_id.clone(),
        roster_epoch: state.roster.epoch(),
        roster: state
            .roster
            .members()
            .map(|peer| peer.as_bytes().to_vec())
            .collect(),
        seat_assignments: state
            .seat_assignments
            .iter()
            .map(|(peer, seat)| proto::SeatAssignment {
                peer: peer.as_bytes().to_vec(),
                seat: seat.0,
            })
            .collect(),
        referee: state.referee.as_bytes().to_vec(),
        term: state.term,
        turn_id: state.turn_id.0,
        previous_turn: state.previous_turn.map(|turn| turn.0),
        initial_roster_epoch: state.initial_roster.epoch(),
        initial_roster: state
            .initial_roster
            .members()
            .map(|peer| peer.as_bytes().to_vec())
            .collect(),
        initial_leadership_proof: state.initial_leadership_proof.clone(),
        history: state
            .history
            .iter()
            .map(|record| {
                Ok(proto::ClientHistoryRecord {
                    turn: Some(proto::TurnCertificate {
                        certificate: Some(signed_certificate_to_wire(&record.certificate)?),
                        roster_change: record.roster_change.as_ref().map(certificate_to_wire),
                        roster_change_signature: record.roster_change_signature.clone(),
                        signed_batches: record
                            .signed_batches
                            .iter()
                            .map(signed_batch_to_wire)
                            .collect(),
                    }),
                    leadership_proof: record.leadership_proof.clone(),
                })
            })
            .collect::<Result<_, AdapterError>>()?,
        current_leadership_proof: state.current_leadership_proof.clone(),
        pending_signed_batches: state
            .pending_signed_batches
            .iter()
            .map(signed_batch_to_wire)
            .collect(),
        turn_checkpoint: state
            .turn_checkpoint
            .as_ref()
            .map(turn_checkpoint_to_wire)
            .transpose()?,
    })
}

fn network_checkpoint_from_wire(
    state: proto::ClientNetworkCheckpoint,
) -> Result<RestoredGameState<DemoAction, String>, AdapterError> {
    let roster = roster_from_wire(state.roster_epoch, &state.roster)?;
    let initial_roster = roster_from_wire(state.initial_roster_epoch, &state.initial_roster)?;
    let seat_assignments = state
        .seat_assignments
        .iter()
        .map(|assignment| Ok((parse_peer(&assignment.peer)?, SeatId(assignment.seat))))
        .collect::<Result<_, AdapterError>>()?;
    let history = state
        .history
        .into_iter()
        .map(|record| {
            let turn = record
                .turn
                .ok_or_else(|| AdapterError::new("history record has no turn certificate"))?;
            let certificate = turn
                .certificate
                .ok_or_else(|| AdapterError::new("history turn has no certificate"))?;
            Ok(netclient::RestoredTurnRecord {
                certificate: turn_certificate_from_wire(certificate)?,
                signed_batches: turn
                    .signed_batches
                    .into_iter()
                    .map(signed_batch_from_wire)
                    .collect::<Result<_, _>>()?,
                roster_change: turn
                    .roster_change
                    .map(roster_certificate_from_wire)
                    .transpose()?,
                roster_change_signature: turn.roster_change_signature,
                leadership_proof: record.leadership_proof,
            })
        })
        .collect::<Result<_, AdapterError>>()?;
    Ok(RestoredGameState {
        game_id: state.game_id,
        initial_roster,
        initial_leadership_proof: state.initial_leadership_proof,
        history,
        roster,
        seat_assignments,
        referee: parse_peer(&state.referee)?,
        term: state.term,
        current_leadership_proof: state.current_leadership_proof,
        turn_id: TurnId(state.turn_id),
        previous_turn: state.previous_turn.map(TurnId),
        pending_signed_batches: state
            .pending_signed_batches
            .into_iter()
            .map(signed_batch_from_wire)
            .collect::<Result<_, _>>()?,
        turn_checkpoint: state
            .turn_checkpoint
            .map(turn_checkpoint_from_wire)
            .transpose()?,
    })
}

fn turn_checkpoint_to_wire(
    checkpoint: &netclient::TurnCoordinatorCheckpoint<String, DemoAction>,
) -> Result<proto::TurnReducerCheckpoint, AdapterError> {
    let phase = match checkpoint.phase {
        TurnPhase::Open => proto::TurnReducerPhase::Open,
        TurnPhase::CollectingLogs => proto::TurnReducerPhase::CollectingLogs,
        TurnPhase::WaitingForAiLogs => proto::TurnReducerPhase::WaitingForAiLogs,
        TurnPhase::AwaitingResolution => proto::TurnReducerPhase::AwaitingResolution,
        TurnPhase::AwaitingSignature => proto::TurnReducerPhase::AwaitingSignature,
        TurnPhase::Certified => proto::TurnReducerPhase::Certified,
    };
    Ok(proto::TurnReducerCheckpoint {
        context: Some(context_to_wire(&checkpoint.context)),
        previous_turn: checkpoint.previous_turn.map(|turn| turn.0),
        participants: checkpoint.participants.iter().map(|seat| seat.0).collect(),
        readiness: checkpoint
            .readiness
            .iter()
            .map(|(seat, revision, ready)| proto::Readiness {
                seat: seat.0,
                revision: *revision,
                ready: *ready,
            })
            .collect(),
        logs: checkpoint
            .logs
            .iter()
            .map(|log| {
                Ok(proto::AttributedLog {
                    seat: log.seat.0,
                    origin: match log.origin {
                        ActionOrigin::Player => proto::ActionOrigin::Player as i32,
                        ActionOrigin::RefereeAi => proto::ActionOrigin::RefereeAi as i32,
                    },
                    actions: log
                        .entries
                        .iter()
                        .map(|entry| {
                            let Action::Custom(action) = &entry.action else {
                                return Err(AdapterError::new(
                                    "turn checkpoint contains a non-application action",
                                ));
                            };
                            Ok(action_to_wire(action))
                        })
                        .collect::<Result<_, AdapterError>>()?,
                })
            })
            .collect::<Result<_, AdapterError>>()?,
        missing_ai_logs: checkpoint
            .missing_ai_logs
            .iter()
            .map(|seat| seat.0)
            .collect(),
        phase: phase as i32,
        pending_certificate: checkpoint
            .pending_certificate
            .as_ref()
            .map(certificate_body_to_wire)
            .transpose()?,
    })
}

fn turn_checkpoint_from_wire(
    checkpoint: proto::TurnReducerCheckpoint,
) -> Result<netclient::TurnCoordinatorCheckpoint<String, DemoAction>, AdapterError> {
    let phase = match proto::TurnReducerPhase::try_from(checkpoint.phase)
        .map_err(|error| AdapterError::new(error.to_string()))?
    {
        proto::TurnReducerPhase::Open => TurnPhase::Open,
        proto::TurnReducerPhase::CollectingLogs => TurnPhase::CollectingLogs,
        proto::TurnReducerPhase::WaitingForAiLogs => TurnPhase::WaitingForAiLogs,
        proto::TurnReducerPhase::AwaitingResolution => TurnPhase::AwaitingResolution,
        proto::TurnReducerPhase::AwaitingSignature => TurnPhase::AwaitingSignature,
        proto::TurnReducerPhase::Certified => TurnPhase::Certified,
        proto::TurnReducerPhase::Unspecified => {
            return Err(AdapterError::new("turn checkpoint has no reducer phase"));
        }
    };
    let logs = checkpoint
        .logs
        .iter()
        .map(|log| {
            let origin = match proto::ActionOrigin::try_from(log.origin)
                .map_err(|error| AdapterError::new(error.to_string()))?
            {
                proto::ActionOrigin::Player => ActionOrigin::Player,
                proto::ActionOrigin::RefereeAi => ActionOrigin::RefereeAi,
                proto::ActionOrigin::Unspecified => {
                    return Err(AdapterError::new("turn checkpoint log has no origin"));
                }
            };
            Ok(AttributedLog {
                seat: SeatId(log.seat),
                origin,
                entries: log
                    .actions
                    .iter()
                    .map(|action| {
                        Ok(LogEntry {
                            action: Action::Custom(action_from_wire(action)?),
                        })
                    })
                    .collect::<Result<_, AdapterError>>()?,
            })
        })
        .collect::<Result<_, AdapterError>>()?;
    let pending_certificate = checkpoint
        .pending_certificate
        .map(turn_certificate_from_wire)
        .transpose()?
        .map(|certificate| certificate.body);
    Ok(netclient::TurnCoordinatorCheckpoint {
        context: context_from_wire(
            checkpoint
                .context
                .ok_or_else(|| AdapterError::new("turn checkpoint has no context"))?,
        )?,
        previous_turn: checkpoint.previous_turn.map(TurnId),
        participants: checkpoint.participants.into_iter().map(SeatId).collect(),
        readiness: checkpoint
            .readiness
            .into_iter()
            .map(|entry| (SeatId(entry.seat), entry.revision, entry.ready))
            .collect(),
        logs,
        missing_ai_logs: checkpoint.missing_ai_logs.into_iter().map(SeatId).collect(),
        phase,
        pending_certificate,
    })
}

fn proposal_to_wire(proposal: &RosterChangeProposal) -> proto::RosterChange {
    proto::RosterChange {
        game_id: proposal.game_id.clone(),
        proposer: proposal.proposer.as_bytes().to_vec(),
        added_peer: proposal.added_peer.as_bytes().to_vec(),
        old_epoch: proposal.old_roster.epoch(),
        old_roster: proposal
            .old_roster
            .members()
            .map(|peer| peer.as_bytes().to_vec())
            .collect(),
        new_epoch: proposal.new_roster.epoch(),
        new_roster: proposal
            .new_roster
            .members()
            .map(|peer| peer.as_bytes().to_vec())
            .collect(),
        seat_assignments: proposal
            .seat_assignments
            .iter()
            .map(|(peer, seat)| proto::SeatAssignment {
                peer: peer.as_bytes().to_vec(),
                seat: seat.0,
            })
            .collect(),
        leadership_term: proposal.leadership_term,
        proposer_signature: proposal.proposer_signature.clone(),
        approvals: Vec::new(),
    }
}

fn certificate_to_wire(committed: &CommittedRosterChange) -> proto::RosterChange {
    let certificate = &committed.certificate;
    let mut wire = proposal_to_wire(&committed.proposal);
    wire.game_id = certificate.game_id().as_bytes().to_vec();
    wire.proposer = certificate.proposer().as_bytes().to_vec();
    wire.added_peer = certificate.added_peer().as_bytes().to_vec();
    wire.old_epoch = certificate.old_roster().epoch();
    wire.old_roster = certificate
        .old_roster()
        .members()
        .map(|peer| peer.as_bytes().to_vec())
        .collect();
    wire.new_epoch = certificate.new_roster().epoch();
    wire.new_roster = certificate
        .new_roster()
        .members()
        .map(|peer| peer.as_bytes().to_vec())
        .collect();
    wire.approvals = certificate
        .approvals()
        .iter()
        .map(|approval| proto::RosterApproval {
            voter: approval.voter().as_bytes().to_vec(),
            signature: approval.signature().to_vec(),
        })
        .collect();
    wire
}

fn proposal_from_wire(wire: proto::RosterChange) -> Result<RosterChangeProposal, AdapterError> {
    if !wire.approvals.is_empty() {
        return Err(AdapterError::new(
            "roster proposal must not include quorum approvals",
        ));
    }
    Ok(RosterChangeProposal {
        game_id: wire.game_id,
        proposer: parse_peer(&wire.proposer)?,
        added_peer: parse_peer(&wire.added_peer)?,
        old_roster: roster_from_wire(wire.old_epoch, &wire.old_roster)?,
        new_roster: roster_from_wire(wire.new_epoch, &wire.new_roster)?,
        seat_assignments: wire
            .seat_assignments
            .iter()
            .map(|assignment| Ok((parse_peer(&assignment.peer)?, SeatId(assignment.seat))))
            .collect::<Result<_, AdapterError>>()?,
        leadership_term: wire.leadership_term,
        proposer_signature: wire.proposer_signature,
    })
}

fn roster_certificate_from_wire(
    wire: proto::RosterChange,
) -> Result<CommittedRosterChange, AdapterError> {
    let proposal = proposal_from_wire(proto::RosterChange {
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

fn roster_from_wire(epoch: u64, peers: &[Vec<u8>]) -> Result<Roster, AdapterError> {
    Roster::new(
        epoch,
        peers
            .iter()
            .map(|peer| parse_peer(peer))
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|error| AdapterError::new(error.to_string()))
}

fn parse_peer(peer: &[u8]) -> Result<PeerId, AdapterError> {
    PeerId::from_slice(peer).map_err(|error| AdapterError::new(error.to_string()))
}

fn context_to_wire(context: &TurnContext) -> proto::TurnContext {
    proto::TurnContext {
        game_id: context.game_id.as_bytes().to_vec(),
        turn: context.turn_id.0,
        term: context.leadership_term.0,
    }
}

fn context_from_wire(context: proto::TurnContext) -> Result<TurnContext, AdapterError> {
    if context.game_id.is_empty() || context.game_id.len() > 256 {
        return Err(AdapterError::new("invalid game id in client message"));
    }
    Ok(TurnContext {
        game_id: turnstate::GameId::new(context.game_id),
        turn_id: TurnId(context.turn),
        leadership_term: LeadershipTerm(context.term),
    })
}

fn action_to_wire(action: &DemoAction) -> proto::DemoAction {
    use proto::demo_action::Action;

    proto::DemoAction {
        action: Some(match action {
            DemoAction::CreateUnit { unit_type, at } => Action::CreateUnit(proto::CreateUnit {
                unit_type: *unit_type,
                at: *at,
            }),
            DemoAction::MoveUnit { unit, to } => Action::MoveUnit(proto::MoveUnit {
                unit: *unit,
                to: *to,
            }),
            DemoAction::Construct { structure, at } => Action::Construct(proto::Construct {
                structure: *structure,
                at: *at,
            }),
        }),
    }
}

fn action_from_wire(action: &proto::DemoAction) -> Result<DemoAction, AdapterError> {
    use proto::demo_action::Action;

    Ok(
        match action
            .action
            .ok_or_else(|| AdapterError::new("demo action is empty"))?
        {
            Action::CreateUnit(action) => DemoAction::CreateUnit {
                unit_type: action.unit_type,
                at: action.at,
            },
            Action::MoveUnit(action) => DemoAction::MoveUnit {
                unit: action.unit,
                to: action.to,
            },
            Action::Construct(action) => DemoAction::Construct {
                structure: action.structure,
                at: action.at,
            },
        },
    )
}

fn signed_batch_to_wire(signed: &SignedActionBatch<DemoAction>) -> proto::SignedActionBatch {
    proto::SignedActionBatch {
        batch: Some(proto::ActionBatch {
            context: Some(context_to_wire(&signed.batch.context)),
            seat: signed.batch.seat.0,
            actions: signed.batch.actions.iter().map(action_to_wire).collect(),
        }),
        signature: signed.signature.clone(),
    }
}

fn signed_batch_from_wire(
    signed: proto::SignedActionBatch,
) -> Result<SignedActionBatch<DemoAction>, AdapterError> {
    let batch = signed
        .batch
        .ok_or_else(|| AdapterError::new("signed action batch has no batch"))?;
    Ok(SignedActionBatch {
        batch: ActionBatch {
            context: context_from_wire(
                batch
                    .context
                    .ok_or_else(|| AdapterError::new("action batch has no context"))?,
            )?,
            seat: SeatId(batch.seat),
            actions: batch
                .actions
                .iter()
                .map(action_from_wire)
                .collect::<Result<_, _>>()?,
        },
        signature: signed.signature,
    })
}

fn certificate_body_to_wire(
    body: &CertificateBody<String, DemoAction>,
) -> Result<proto::Certificate, AdapterError> {
    Ok(proto::Certificate {
        context: Some(context_to_wire(&body.context)),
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
                let origin = match resolved.origin {
                    ActionOrigin::Player => proto::ActionOrigin::Player as i32,
                    ActionOrigin::RefereeAi => proto::ActionOrigin::RefereeAi as i32,
                };
                Ok(proto::ResolvedAction {
                    seat: resolved.seat.0,
                    origin,
                    action: Some(action_to_wire(action)),
                })
            })
            .collect::<Result<_, AdapterError>>()?,
        result: body.result.clone(),
        signature: Vec::new(),
    })
}

fn signed_certificate_to_wire(
    certificate: &SignedCertificate<String, DemoAction>,
) -> Result<proto::Certificate, AdapterError> {
    let mut wire = certificate_body_to_wire(&certificate.body)?;
    wire.signature.clone_from(&certificate.signature);
    Ok(wire)
}

fn turn_certificate_from_wire(
    certificate: proto::Certificate,
) -> Result<SignedCertificate<String, DemoAction>, AdapterError> {
    Ok(SignedCertificate {
        body: CertificateBody {
            context: context_from_wire(
                certificate
                    .context
                    .ok_or_else(|| AdapterError::new("certificate has no context"))?,
            )?,
            previous_turn: certificate.previous_turn.map(TurnId),
            accepted_actions: certificate
                .accepted_actions
                .iter()
                .map(|action| {
                    let origin = match proto::ActionOrigin::try_from(action.origin)
                        .map_err(|error| AdapterError::new(error.to_string()))?
                    {
                        proto::ActionOrigin::Player => ActionOrigin::Player,
                        proto::ActionOrigin::RefereeAi => ActionOrigin::RefereeAi,
                        proto::ActionOrigin::Unspecified => {
                            return Err(AdapterError::new("resolved action has no origin"));
                        }
                    };
                    Ok(ResolvedAction {
                        seat: SeatId(action.seat),
                        origin,
                        action: Action::Custom(action_from_wire(
                            action
                                .action
                                .as_ref()
                                .ok_or_else(|| AdapterError::new("resolved action is empty"))?,
                        )?),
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
    use turnstate::{Input, TurnCoordinator, TurnLog, TurnResolution};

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

    fn turn_checkpoint() -> netclient::TurnCoordinatorCheckpoint<String, DemoAction> {
        let context = context();
        let action = DemoAction::CreateUnit {
            unit_type: 4,
            at: 8,
        };
        let mut coordinator = TurnCoordinator::new(context.clone(), Some(TurnId(2)), [SeatId(1)])
            .expect("turn coordinator");
        coordinator
            .handle(Input::TurnTimerExpired(context.clone()))
            .expect("close turn");
        coordinator
            .handle(Input::FinalLog(TurnLog::new(
                context.clone(),
                SeatId(1),
                [Action::Custom(action.clone())],
            )))
            .expect("submit final log");
        coordinator
            .handle(Input::Resolved(TurnResolution {
                context,
                accepted_actions: vec![ResolvedAction {
                    seat: SeatId(1),
                    origin: ActionOrigin::Player,
                    action: Action::Custom(action),
                }],
                result: "accepted".to_owned(),
            }))
            .expect("resolve turn");
        coordinator.checkpoint()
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
        let signed_batch = SignedActionBatch {
            batch: ActionBatch {
                context: context(),
                seat: SeatId(1),
                actions: vec![action.clone()],
            },
            signature: vec![3, 2, 1],
        };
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
            ClientMessage::ActionBatchBroadcast(signed_batch.clone()),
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
                signed_batches: vec![signed_batch],
                roster_change: Some(committed),
                roster_change_signature: Some(vec![7, 8, 9]),
            },
            ClientMessage::NonLogged(ClientAppEvent::PlayerAlias("AmberFox".to_owned())),
        ];

        for message in messages {
            let encoded = DemoCodec.encode(&message).expect("encode client message");
            let decoded = DemoCodec.decode(&encoded).expect("decode client message");
            assert_eq!(decoded, message);
        }
    }

    #[test]
    fn signing_encodings_bind_action_order_and_certificate_result() {
        use ed25519_dalek::{Signer, SigningKey, Verifier};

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
        let statement = DemoCodec
            .action_batch_signing_bytes(&first)
            .expect("signing bytes");
        let signature = SigningKey::from_bytes(&[19; 32]).sign(&statement);
        assert_eq!(
            statement,
            DemoCodec
                .action_batch_signing_bytes(&first)
                .expect("repeat signing bytes")
        );
        let verifying_key = SigningKey::from_bytes(&[19; 32]).verifying_key();
        verifying_key
            .verify(&statement, &signature)
            .expect("verify batch signature");
        assert!(
            verifying_key
                .verify(
                    &DemoCodec
                        .action_batch_signing_bytes(&reordered)
                        .expect("reordered signing bytes"),
                    &signature
                )
                .is_err()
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
    fn application_snapshot_round_trips_with_protobuf() {
        let snapshot = ClientGameStateSnapshot {
            game_id: b"client-demo".to_vec(),
            sequence: 7,
            last_completed_turn: Some(2),
            history: vec![ClientActionTurn {
                turn: 2,
                bundles: vec![ClientActionBundle {
                    seat: 1,
                    actions: vec![DemoAction::CreateUnit {
                        unit_type: 4,
                        at: 8,
                    }],
                }],
            }],
            network_state: RestoredGameState {
                game_id: b"client-demo".to_vec(),
                initial_roster: Roster::new(1, [peer(1), peer(2)]).expect("roster"),
                initial_leadership_proof: vec![4, 5, 6],
                history: Vec::new(),
                roster: Roster::new(1, [peer(1), peer(2)]).expect("roster"),
                seat_assignments: vec![(peer(1), SeatId(0)), (peer(2), SeatId(1))],
                referee: peer(1),
                term: 2,
                turn_id: TurnId(3),
                previous_turn: Some(TurnId(2)),
                pending_signed_batches: vec![SignedActionBatch {
                    batch: ActionBatch {
                        context: context(),
                        seat: SeatId(1),
                        actions: vec![DemoAction::CreateUnit {
                            unit_type: 4,
                            at: 8,
                        }],
                    },
                    signature: vec![5, 6, 7],
                }],
                current_leadership_proof: Some(vec![9, 8, 7]),
                turn_checkpoint: Some(turn_checkpoint()),
            },
            signature: vec![1, 2, 3],
        };
        assert!(snapshot.turn_state_is_consistent());
        let mut stale_turn = snapshot.clone();
        stale_turn.last_completed_turn = Some(1);
        assert!(!stale_turn.turn_state_is_consistent());
        let mut inconsistent_previous = snapshot.clone();
        inconsistent_previous.network_state.previous_turn = Some(turnstate::TurnId(1));
        assert!(!inconsistent_previous.turn_state_is_consistent());

        let mut changed_signature = snapshot.clone();
        changed_signature.signature.push(4);
        assert_eq!(
            snapshot_signing_bytes(&snapshot).expect("snapshot signing bytes"),
            snapshot_signing_bytes(&changed_signature).expect("unsigned snapshot signing bytes")
        );
        let mut changed_content = snapshot.clone();
        changed_content.network_state.term += 1;
        assert_ne!(
            snapshot_signing_bytes(&snapshot).expect("snapshot signing bytes"),
            snapshot_signing_bytes(&changed_content).expect("changed snapshot signing bytes")
        );
        let message =
            ClientMessage::NonLogged(ClientAppEvent::ClientStateSnapshot(Box::new(snapshot)));
        let encoded = DemoCodec.encode(&message).expect("encode snapshot");
        assert_eq!(
            DemoCodec.decode(&encoded).expect("decode snapshot"),
            message
        );
    }

    #[test]
    fn decoder_rejects_empty_or_malformed_protobuf() {
        assert!(DemoCodec.decode(&[]).is_err());
        assert!(DemoCodec.decode(&[0x0a, 0x80]).is_err());
    }
}
