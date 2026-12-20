use serde::{Deserialize, Serialize};
#[cfg(target_arch = "wasm32")]
use turnstate::{Action, LocationId, StructureTypeId, UnitId, UnitTypeId};

const DEMO_PROTOCOL_VERSION: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    GameStarted {
        game_id: String,
        roster: Vec<String>,
        candidate: String,
        roster_epoch: u64,
    },
    GameStateRequest {
        requester: String,
    },
    GameStateSnapshot {
        snapshot: GameStateSnapshot,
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
    ActionAdded {
        game_id: String,
        turn: u64,
        term: u64,
        seat: u32,
        action: DemoAction,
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
    FinalLog {
        game_id: String,
        turn: u64,
        term: u64,
        seat: u32,
        actions: Vec<DemoAction>,
    },
    TurnCertificate {
        body: UnsignedCertificate,
        signature: Vec<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GameStateSnapshot {
    pub(crate) game_id: String,
    pub(crate) roster: Vec<String>,
    pub(crate) roster_epoch: u64,
    pub(crate) candidate: String,
    pub(crate) leader: String,
    pub(crate) term: u64,
    pub(crate) turn: u64,
    pub(crate) previous_turn: Option<u64>,
    pub(crate) turn_phase: String,
    pub(crate) last_result: Option<String>,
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

#[cfg(target_arch = "wasm32")]
pub(crate) fn unsigned_certificate_bytes(
    certificate: &UnsignedCertificate,
) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(certificate)
}
