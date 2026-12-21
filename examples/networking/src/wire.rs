use serde::{Deserialize, Serialize};
#[cfg(target_arch = "wasm32")]
use turnstate::{Action, LocationId, StructureTypeId, UnitId, UnitTypeId};

const DEMO_PROTOCOL_VERSION: u8 = 7;
const LEADERSHIP_CONTINUITY_PROOF_PREFIX: &[u8] =
    b"strategy-game.networking-demo.leadership-continuity.v1\0";
const ACTION_BUNDLE_SIGNATURE_PREFIX: &[u8] = b"strategy-game.networking-demo.action-bundle.v1\0";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub(crate) enum DemoAction {
    CreateUnit { unit_type: u32, at: u64 },
    MoveUnit { unit: u64, to: u64 },
    Construct { structure: u32, at: u64 },
}

impl DemoAction {
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn to_turn_action(&self) -> Action {
        match *self {
            Self::CreateUnit { unit_type, at } => Action::CreateUnit {
                unit_type: UnitTypeId(unit_type),
                at: LocationId(at),
            },
            Self::MoveUnit { unit, to } => Action::MoveUnit {
                unit: UnitId(unit),
                to: LocationId(to),
            },
            Self::Construct { structure, at } => Action::Construct {
                structure: StructureTypeId(structure),
                at: LocationId(at),
            },
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::CreateUnit { unit_type, at } => {
                format!("Create unit type {unit_type} at location {at}")
            }
            Self::MoveUnit { unit, to } => format!("Move unit {unit} to location {to}"),
            Self::Construct { structure, at } => {
                format!("Construct structure {structure} at location {at}")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DemoEnvelope {
    version: u8,
    pub(crate) message: DemoMessage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum DemoMessage {
    PlayerAlias {
        alias: String,
    },
    GameStarted {
        game_id: String,
        roster: Vec<String>,
        candidate: String,
        roster_epoch: u64,
    },
    GameStateRequest {
        requester: String,
    },
    NoActiveGame {
        requester: String,
    },
    GameStateSnapshot {
        snapshot: GameStateSnapshot,
    },
    ClientStateRequest {
        requester: String,
    },
    ClientStateSnapshot {
        snapshot: ClientGameStateSnapshot,
    },
    GameCheckpoint {
        checkpoint: Box<SignedGameCheckpoint>,
    },
    RosterChangeProposal {
        proposal: RosterChangeProposal,
    },
    RosterChangeApproval {
        approval: SignedRosterChangeApproval,
    },
    RosterChangeCertificate {
        certificate: RosterChangeProof,
    },
    RosterActivated {
        certificate: RosterChangeProof,
        turn: UnsignedCertificate,
        turn_signature: Vec<u8>,
    },
    ActionBundleRequest {
        bundle: ActionBundle,
    },
    ActionBundleSigned {
        bundle: SignedActionBundle,
    },
    ActionBundleBroadcast {
        bundle: SignedActionBundle,
    },
    Ready {
        game_id: String,
        turn: u64,
        term: u64,
        seat: u32,
        revision: u64,
        ready: bool,
    },
    TurnClosing {
        game_id: String,
        turn: u64,
        term: u64,
        reason: String,
    },
    TurnCertificate {
        body: UnsignedCertificate,
        signature: Vec<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ClientGameStateSnapshot {
    pub(crate) game_id: Vec<u8>,
    pub(crate) last_completed_turn: Option<u64>,
    pub(crate) history: Vec<ClientActionTurn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ClientActionTurn {
    pub(crate) turn: u64,
    pub(crate) bundles: Vec<ClientActionBundle>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ClientActionBundle {
    pub(crate) seat: u32,
    pub(crate) actions: Vec<DemoAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GameStateSnapshot {
    pub(crate) game_id: String,
    pub(crate) initial_roster: Vec<String>,
    pub(crate) initial_roster_epoch: u64,
    pub(crate) roster: Vec<String>,
    pub(crate) roster_epoch: u64,
    pub(crate) candidate: String,
    pub(crate) leader: String,
    pub(crate) term: u64,
    pub(crate) turn: u64,
    pub(crate) previous_turn: Option<u64>,
    pub(crate) turn_phase: String,
    pub(crate) last_result: Option<String>,
    pub(crate) leadership_proof: Vec<u8>,
    pub(crate) history: Vec<GameHistoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SignedGameCheckpoint {
    pub(crate) checkpoint: GameCheckpoint,
    pub(crate) signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GameCheckpoint {
    pub(crate) sequence: u64,
    pub(crate) game_id: String,
    pub(crate) initial_roster: Vec<String>,
    pub(crate) initial_roster_epoch: u64,
    pub(crate) roster: Vec<String>,
    pub(crate) roster_epoch: u64,
    pub(crate) candidate: String,
    pub(crate) leader: String,
    pub(crate) term: u64,
    pub(crate) turn: u64,
    pub(crate) previous_turn: Option<u64>,
    pub(crate) last_result: Option<String>,
    pub(crate) turn_window: CheckpointTurnWindow,
    pub(crate) leadership_proof: Vec<u8>,
    pub(crate) history: Vec<GameHistoryEntry>,
    pub(crate) signed_bundles: Vec<SignedActionBundle>,
    pub(crate) collected_bundles: Vec<u32>,
    pub(crate) readiness: Vec<CheckpointReadiness>,
    pub(crate) coordinator: Option<CoordinatorCheckpoint>,
    pub(crate) pending_roster_change: Option<PendingRosterChangeCheckpoint>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CheckpointTurnWindow {
    Waiting,
    Open,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum GameHistoryEntry {
    Turn {
        roster: Vec<String>,
        roster_epoch: u64,
        leadership_proof: Vec<u8>,
        body: UnsignedCertificate,
        signature: Vec<u8>,
    },
    RosterActivated {
        certificate: RosterChangeProof,
        turn: UnsignedCertificate,
        turn_signature: Vec<u8>,
    },
}

// Election proofs are roster-epoch scoped; this binds the old proof to the
// certified expansion and its signed turn boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LeadershipContinuityProof {
    pub(crate) previous_proof: Vec<u8>,
    pub(crate) certificate: RosterChangeProof,
    pub(crate) turn: UnsignedCertificate,
    pub(crate) turn_signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ActionBundle {
    pub(crate) game_id: String,
    pub(crate) roster_epoch: u64,
    pub(crate) turn: u64,
    pub(crate) term: u64,
    pub(crate) seat: u32,
    pub(crate) actions: Vec<DemoAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SignedActionBundle {
    pub(crate) bundle: ActionBundle,
    pub(crate) signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CheckpointReadiness {
    pub(crate) seat: u32,
    pub(crate) revision: u64,
    pub(crate) ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CoordinatorCheckpoint {
    pub(crate) phase: CheckpointCoordinatorPhase,
    pub(crate) logs: Vec<CheckpointLog>,
    pub(crate) missing_ai_logs: Vec<u32>,
    pub(crate) pending_certificate: Option<UnsignedCertificate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CheckpointCoordinatorPhase {
    Open,
    CollectingLogs,
    WaitingForAiLogs,
    AwaitingResolution,
    AwaitingSignature,
    Certified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CheckpointLog {
    pub(crate) seat: u32,
    pub(crate) origin: CheckpointActionOrigin,
    pub(crate) actions: Vec<DemoAction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CheckpointActionOrigin {
    Player,
    RefereeAi,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PendingRosterChangeCheckpoint {
    pub(crate) proposal: RosterChangeProposal,
    pub(crate) approvals: Vec<SignedRosterChangeApproval>,
    pub(crate) certificate: Option<RosterChangeProof>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RosterChangeProposal {
    pub(crate) game_id: String,
    pub(crate) old_epoch: u64,
    pub(crate) new_epoch: u64,
    pub(crate) proposer: String,
    pub(crate) added_peer: String,
    pub(crate) new_roster: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SignedRosterChangeApproval {
    pub(crate) proposal: RosterChangeProposal,
    pub(crate) voter: String,
    pub(crate) signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RosterChangeProof {
    pub(crate) proposal: RosterChangeProposal,
    pub(crate) approvals: Vec<SignedRosterChangeApproval>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AcceptedAction {
    pub(crate) seat: u32,
    pub(crate) action: DemoAction,
    pub(crate) origin: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct UnsignedCertificate {
    pub(crate) game_id: String,
    pub(crate) turn: u64,
    pub(crate) term: u64,
    pub(crate) previous_turn: Option<u64>,
    pub(crate) bundles: Vec<SignedActionBundle>,
    pub(crate) accepted: Vec<AcceptedAction>,
    pub(crate) result: String,
}

pub(crate) fn encode_message(message: &DemoMessage) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&DemoEnvelope {
        version: DEMO_PROTOCOL_VERSION,
        message: message.clone(),
    })
}

pub(crate) fn decode_message(bytes: &[u8]) -> Result<DemoMessage, serde_json::Error> {
    let envelope: DemoEnvelope = serde_json::from_slice(bytes)?;
    if envelope.version != DEMO_PROTOCOL_VERSION {
        return Err(<serde_json::Error as serde::de::Error>::custom(
            "unsupported demo protocol version",
        ));
    }
    Ok(envelope.message)
}

pub(crate) fn unsigned_certificate_bytes(
    certificate: &UnsignedCertificate,
) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(certificate)
}

pub(crate) fn action_bundle_bytes(bundle: &ActionBundle) -> Result<Vec<u8>, serde_json::Error> {
    let mut bytes = ACTION_BUNDLE_SIGNATURE_PREFIX.to_vec();
    bytes.extend(serde_json::to_vec(bundle)?);
    Ok(bytes)
}

pub(crate) fn encode_leadership_continuity_proof(
    proof: &LeadershipContinuityProof,
) -> Result<Vec<u8>, serde_json::Error> {
    let mut bytes = LEADERSHIP_CONTINUITY_PROOF_PREFIX.to_vec();
    bytes.extend(serde_json::to_vec(proof)?);
    Ok(bytes)
}

pub(crate) fn decode_leadership_continuity_proof(
    bytes: &[u8],
) -> Result<Option<LeadershipContinuityProof>, serde_json::Error> {
    let Some(encoded) = bytes.strip_prefix(LEADERSHIP_CONTINUITY_PROOF_PREFIX) else {
        return Ok(None);
    };
    serde_json::from_slice(encoded).map(Some)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn game_checkpoint_bytes(
    checkpoint: &GameCheckpoint,
) -> Result<Vec<u8>, serde_json::Error> {
    let mut bytes = b"strategy-game.networking-demo.checkpoint.v1\0".to_vec();
    bytes.extend(serde_json::to_vec(checkpoint)?);
    Ok(bytes)
}
