use std::rc::Rc;

use ed25519_dalek::{Signature, Signer as EdSigner, SigningKey, VerifyingKey};
use leadership::{SignatureError as LeadershipSignatureError, Signer as LeadershipSigner};
use mesh::{PeerId, SignatureError as MeshSignatureError};
use wasm_bindgen::JsValue;

use crate::player_alias::normalize_alias;

const IDENTITY_STORAGE_PREFIX: &str = "strategy-game.networking-demo.identity.v1";
const PLAYER_ALIAS_STORAGE_PREFIX: &str = "strategy-game.networking-demo.alias.v1";
const VOTE_STORAGE_PREFIX: &str = "strategy-game.networking-demo.vote.v1";
const ROSTER_CHANGE_VOTE_STORAGE_PREFIX: &str =
    "strategy-game.networking-demo.roster-change-vote.v1";
const CLIENT_ROSTER_APPROVAL_STORAGE_PREFIX: &str =
    "strategy-game.networking-demo.client-roster-approval.v1";

#[derive(Clone)]
pub(crate) struct Identity {
    key: Rc<SigningKey>,
    slot: String,
    alias: String,
}

impl Identity {
    pub(crate) fn load(slot: String) -> Result<Self, JsValue> {
        if slot.is_empty()
            || slot.len() > 48
            || !slot
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(JsValue::from_str(
                "identity slot must use 1-48 letters, digits, dots, underscores or hyphens",
            ));
        }
        let storage = local_storage()?;
        let storage_key = format!("{IDENTITY_STORAGE_PREFIX}.{slot}");
        let key = if let Some(secret) = storage.get_item(&storage_key)? {
            let bytes = decode_hex(&secret)?;
            SigningKey::from_bytes(&bytes)
        } else {
            let mut secret = [0_u8; 32];
            web_sys::window()
                .ok_or_else(|| JsValue::from_str("browser window is unavailable"))?
                .crypto()?
                .get_random_values_with_u8_array(&mut secret)?;
            let key = SigningKey::from_bytes(&secret);
            storage.set_item(&storage_key, &encode_hex(&secret))?;
            key
        };
        let alias_storage_key = player_alias_storage_key(&slot);
        let alias = if let Some(alias) = storage.get_item(&alias_storage_key)? {
            normalize_alias(&alias).map_err(|error| JsValue::from_str(&error))?
        } else {
            let alias = random_player_alias()?;
            storage.set_item(&alias_storage_key, &alias)?;
            alias
        };
        Ok(Self {
            key: Rc::new(key),
            slot,
            alias,
        })
    }

    pub(crate) fn peer_id(&self) -> PeerId {
        PeerId::from(self.key.verifying_key().to_bytes())
    }

    pub(crate) fn slot(&self) -> &str {
        &self.slot
    }

    pub(crate) fn alias(&self) -> &str {
        &self.alias
    }

    pub(crate) fn set_alias(&mut self, value: &str) -> Result<(), JsValue> {
        let alias = normalize_alias(value).map_err(|error| JsValue::from_str(&error))?;
        local_storage()?.set_item(&player_alias_storage_key(&self.slot), &alias)?;
        self.alias = alias;
        Ok(())
    }

    pub(crate) fn load_vote(
        &self,
        game_id: &leadership::GameId,
        roster_epoch: u64,
    ) -> Result<leadership::PersistedState, JsValue> {
        let game_id = game_id.clone();
        let storage_key = vote_storage_key(&self.slot, game_id.as_bytes(), roster_epoch);
        let persisted = match local_storage()?.get_item(&storage_key)? {
            Some(value) => {
                let (term, vote) = value.split_once('|').ok_or_else(|| {
                    JsValue::from_str("stored leadership state has an invalid format")
                })?;
                let highest_term = term.parse::<u64>().map_err(|_| {
                    JsValue::from_str("stored leadership term is not a valid number")
                })?;
                let voted_for = if vote.is_empty() {
                    None
                } else {
                    Some(PeerId::from_slice(&decode_hex_vec(vote)?).map_err(|error| {
                        JsValue::from_str(&format!("stored leadership peer id: {error}"))
                    })?)
                };
                leadership::PersistedState::new(
                    game_id.clone(),
                    roster_epoch,
                    highest_term,
                    voted_for,
                )
            }
            None => leadership::PersistedState::new(game_id, roster_epoch, 0, None),
        };
        Ok(persisted)
    }

    pub(crate) fn save_vote(&self, state: &leadership::PersistedState) -> Result<(), JsValue> {
        let vote = state
            .voted_for()
            .map_or_else(String::new, |peer| encode_hex(peer.as_bytes()));
        let value = format!("{}|{vote}", state.highest_term());
        local_storage()?.set_item(
            &vote_storage_key(&self.slot, state.game_id().as_bytes(), state.roster_epoch()),
            &value,
        )
    }

    pub(crate) fn load_client_roster_approval(
        &self,
        game_id: &leadership::GameId,
        old_epoch: u64,
    ) -> Result<Option<(PeerId, Vec<u8>)>, JsValue> {
        let key = client_roster_approval_storage_key(&self.slot, game_id.as_bytes(), old_epoch);
        let Some(value) = local_storage()?.get_item(&key)? else {
            return Ok(None);
        };
        let (peer, signature) = value.split_once('|').ok_or_else(|| {
            JsValue::from_str("stored client roster approval has an invalid format")
        })?;
        let peer = PeerId::from_slice(&decode_hex_vec(peer)?)
            .map_err(|error| JsValue::from_str(&format!("stored approval peer id: {error}")))?;
        Ok(Some((peer, decode_hex_vec(signature)?)))
    }

    pub(crate) fn save_client_roster_approval(
        &self,
        game_id: &leadership::GameId,
        old_epoch: u64,
        added_peer: PeerId,
        signature: &[u8],
    ) -> Result<(), JsValue> {
        let key = client_roster_approval_storage_key(&self.slot, game_id.as_bytes(), old_epoch);
        let storage = local_storage()?;
        let value = format!(
            "{}|{}",
            encode_hex(added_peer.as_bytes()),
            encode_hex(signature)
        );
        if let Some(existing) = storage.get_item(&key)? {
            if existing != value {
                return Err(JsValue::from_str(
                    "this identity already approved a different roster change in this epoch",
                ));
            }
            return Ok(());
        }
        storage.set_item(&key, &value)
    }

    pub(crate) fn sign_roster_change(
        &self,
        game_id: &leadership::GameId,
        old_epoch: u64,
        statement: &[u8],
    ) -> Result<Vec<u8>, JsValue> {
        let storage_key = roster_change_vote_storage_key(&self.slot, game_id.as_bytes(), old_epoch);
        let storage = local_storage()?;
        let statement_hex = encode_hex(statement);
        if let Some(value) = storage.get_item(&storage_key)? {
            let (stored_statement, signature) = value.split_once('|').ok_or_else(|| {
                JsValue::from_str("stored roster-change approval has an invalid format")
            })?;
            if stored_statement != statement_hex {
                return Err(JsValue::from_str(
                    "this identity already approved a different roster change in this epoch",
                ));
            }
            return decode_hex_vec(signature);
        }

        let signature = self.sign_bytes(statement);
        storage.set_item(
            &storage_key,
            &format!("{statement_hex}|{}", encode_hex(&signature)),
        )?;
        Ok(signature)
    }

    pub(crate) fn sign_bytes(&self, message: &[u8]) -> Vec<u8> {
        self.key.sign(message).to_bytes().to_vec()
    }

    pub(crate) fn verify_bytes(peer: PeerId, message: &[u8], signature: &[u8]) -> bool {
        let Ok(key) = VerifyingKey::from_bytes(peer.as_bytes()) else {
            return false;
        };
        let Ok(signature) = Signature::from_slice(signature) else {
            return false;
        };
        key.verify_strict(message, &signature).is_ok()
    }
}

impl mesh::Signer for Identity {
    fn peer_id(&self) -> PeerId {
        Identity::peer_id(self)
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, MeshSignatureError> {
        Ok(self.sign_bytes(message))
    }
}

impl mesh::Verifier for Identity {
    fn verify(
        &self,
        signer: PeerId,
        message: &[u8],
        signature: &[u8],
    ) -> Result<bool, MeshSignatureError> {
        Ok(Self::verify_bytes(signer, message, signature))
    }
}

impl LeadershipSigner for Identity {
    fn sign(&self, statement: &[u8]) -> Result<Vec<u8>, LeadershipSignatureError> {
        Ok(self.sign_bytes(statement))
    }
}

impl leadership::Verifier for Identity {
    fn verify(
        &self,
        signer: PeerId,
        statement: &[u8],
        signature: &[u8],
    ) -> Result<(), LeadershipSignatureError> {
        if Self::verify_bytes(signer, statement, signature) {
            Ok(())
        } else {
            Err(LeadershipSignatureError::new("invalid Ed25519 signature"))
        }
    }
}

fn local_storage() -> Result<web_sys::Storage, JsValue> {
    web_sys::window()
        .ok_or_else(|| JsValue::from_str("browser window is unavailable"))?
        .local_storage()?
        .ok_or_else(|| JsValue::from_str("browser local storage is unavailable"))
}

fn vote_storage_key(slot: &str, game_id: &[u8], roster_epoch: u64) -> String {
    format!(
        "{VOTE_STORAGE_PREFIX}.{slot}.{}.{}",
        encode_hex(game_id),
        roster_epoch
    )
}

fn roster_change_vote_storage_key(slot: &str, game_id: &[u8], old_epoch: u64) -> String {
    format!(
        "{ROSTER_CHANGE_VOTE_STORAGE_PREFIX}.{slot}.{}.{}",
        encode_hex(game_id),
        old_epoch
    )
}

fn client_roster_approval_storage_key(slot: &str, game_id: &[u8], old_epoch: u64) -> String {
    format!(
        "{CLIENT_ROSTER_APPROVAL_STORAGE_PREFIX}.{slot}.{}.{}",
        encode_hex(game_id),
        old_epoch
    )
}

fn player_alias_storage_key(slot: &str) -> String {
    format!("{PLAYER_ALIAS_STORAGE_PREFIX}.{slot}")
}

fn random_player_alias() -> Result<String, JsValue> {
    const ADJECTIVES: &[&str] = &["Amber", "Brisk", "Clever", "Merry", "Quiet", "Swift"];
    const ANIMALS: &[&str] = &["Badger", "Falcon", "Fox", "Lynx", "Otter", "Raven"];

    let random = random_bytes::<4>()?;
    let adjective = ADJECTIVES[usize::from(random[0]) % ADJECTIVES.len()];
    let animal = ANIMALS[usize::from(random[1]) % ANIMALS.len()];
    Ok(format!("{adjective}{animal}-{}", encode_hex(&random[2..])))
}

pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], JsValue> {
    let mut bytes = [0_u8; N];
    web_sys::window()
        .ok_or_else(|| JsValue::from_str("browser window is unavailable"))?
        .crypto()?
        .get_random_values_with_u8_array(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        result.push(char::from(HEX[usize::from(byte >> 4)]));
        result.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    result
}

pub(crate) fn parse_peer_id(value: &str) -> Result<PeerId, JsValue> {
    PeerId::from_slice(&decode_hex_vec(value)?)
        .map_err(|error| JsValue::from_str(&format!("invalid peer id: {error}")))
}

fn decode_hex(value: &str) -> Result<[u8; 32], JsValue> {
    let bytes = decode_hex_vec(value)?;
    bytes
        .try_into()
        .map_err(|_| JsValue::from_str("stored identity must be 32 bytes"))
}

fn decode_hex_vec(value: &str) -> Result<Vec<u8>, JsValue> {
    if !value.len().is_multiple_of(2) {
        return Err(JsValue::from_str("stored hex value has odd length"));
    }
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let high = decode_nibble(pair[0])?;
            let low = decode_nibble(pair[1])?;
            Ok((high << 4) | low)
        })
        .collect()
}

fn decode_nibble(byte: u8) -> Result<u8, JsValue> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(JsValue::from_str(
            "stored hex value contains an invalid byte",
        )),
    }
}
