//! Which calls are allowed when, kept apart from the backends so they agree.

use crate::{
    ChannelConfig, Error, FINGERPRINT_BYTES, Fingerprints, IceCandidate, MAX_CHANNEL_ID, Result,
    fingerprint,
};

/// How far a connection has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Channels can be opened.
    New,
    /// An offer or answer is being worked on.
    Busy,
    /// An offer was created; the answer is awaited.
    Offered,
    /// Both descriptions are set.
    Settled,
    /// The peer is closed.
    Closed,
}

/// Progress of one connection.
#[derive(Debug)]
pub(crate) struct Negotiation {
    phase: Phase,
    channels: Vec<u16>,
    /// Whether candidates can be handed to the backend.
    remote_set: bool,
    early: Vec<IceCandidate>,
    /// Fingerprint of our certificate, from our own offer or answer.
    local: Option<[u8; FINGERPRINT_BYTES]>,
    /// Fingerprint of the remote peer's certificate, from its offer or answer.
    remote: Option<[u8; FINGERPRINT_BYTES]>,
}

impl Negotiation {
    pub(crate) fn new() -> Self {
        Self {
            phase: Phase::New,
            channels: Vec::new(),
            remote_set: false,
            early: Vec::new(),
            local: None,
            remote: None,
        }
    }

    /// Reserve a channel's id.
    pub(crate) fn add_channel(&mut self, config: &ChannelConfig) -> Result<()> {
        match self.phase {
            Phase::New => {}
            Phase::Closed => return Err(Error::Closed),
            _ => {
                return Err(Error::InvalidState(
                    "channels must be opened before the offer or answer",
                ));
            }
        }
        if config.id > MAX_CHANNEL_ID {
            return Err(Error::InvalidConfig(format!(
                "channel id {} is over {MAX_CHANNEL_ID}",
                config.id
            )));
        }
        if self.channels.contains(&config.id) {
            return Err(Error::InvalidConfig(format!(
                "channel id {} is already open",
                config.id
            )));
        }
        self.channels.push(config.id);
        Ok(())
    }

    /// Give up an id whose channel could not be opened.
    #[cfg(not(target_arch = "wasm32"))] // browsers cannot fail to open one
    pub(crate) fn forget_channel(&mut self, id: u16) {
        self.channels.retain(|open| *open != id);
    }

    /// Start creating an offer.
    pub(crate) fn begin_offer(&mut self) -> Result<()> {
        self.check_new()?;
        self.phase = Phase::Busy;
        Ok(())
    }

    /// Start accepting this offer.
    pub(crate) fn begin_accept(&mut self, offer: &str) -> Result<()> {
        self.check_new()?;
        self.remote = Some(fingerprint::read(offer)?);
        self.phase = Phase::Busy;
        Ok(())
    }

    fn check_new(&self) -> Result<()> {
        match self.phase {
            Phase::New if self.channels.is_empty() => {
                Err(Error::InvalidState("open a channel first"))
            }
            Phase::New => Ok(()),
            Phase::Closed => Err(Error::Closed),
            _ => Err(Error::InvalidState("an offer or answer already exists")),
        }
    }

    /// Start accepting this answer.
    pub(crate) fn begin_answer(&mut self, answer: &str) -> Result<()> {
        match self.phase {
            Phase::Offered => {
                self.remote = Some(fingerprint::read(answer)?);
                self.phase = Phase::Busy;
                Ok(())
            }
            Phase::Closed => Err(Error::Closed),
            _ => Err(Error::InvalidState("no offer is waiting for an answer")),
        }
    }

    fn end(&mut self, phase: Phase) {
        if self.phase == Phase::Busy {
            self.phase = phase;
        }
    }

    /// Creating or accepting an offer failed; it can be tried again.
    pub(crate) fn offer_failed(&mut self) {
        self.end(Phase::New);
    }

    /// This offer was created, and is in use.
    pub(crate) fn offer_created(&mut self, offer: &str) {
        self.local = fingerprint::read(offer).ok();
        self.end(Phase::Offered);
    }

    /// Accepting an answer failed; another can be tried.
    pub(crate) fn answer_failed(&mut self) {
        self.end(Phase::Offered);
    }

    /// This answer to the remote peer's offer was created, and is in use.
    pub(crate) fn answer_created(&mut self, answer: &str) {
        self.local = fingerprint::read(answer).ok();
        self.end(Phase::Settled);
    }

    /// The remote peer's answer is in use.
    pub(crate) fn answer_accepted(&mut self) {
        self.end(Phase::Settled);
    }

    /// The fingerprints in the two descriptions.
    pub(crate) fn fingerprints(&self) -> Result<Fingerprints> {
        match (self.phase, self.local, self.remote) {
            (Phase::Settled, Some(local), Some(remote)) => Ok(Fingerprints { local, remote }),
            (Phase::Settled, ..) => Err(Error::Backend(
                "our own description has no usable fingerprint".into(),
            )),
            (Phase::Closed, ..) => Err(Error::Closed),
            _ => Err(Error::InvalidState("the offer or answer is not set yet")),
        }
    }

    /// The remote description is set. Returns the candidates that came before it.
    pub(crate) fn remote_set(&mut self) -> Vec<IceCandidate> {
        self.remote_set = true;
        std::mem::take(&mut self.early)
    }

    /// Returns the candidate if the backend can take it now, and otherwise keeps it.
    pub(crate) fn candidate(&mut self, candidate: IceCandidate) -> Result<Option<IceCandidate>> {
        if self.phase == Phase::Closed {
            return Err(Error::Closed);
        }
        if self.remote_set {
            return Ok(Some(candidate));
        }
        self.early.push(candidate);
        Ok(None)
    }

    pub(crate) fn close(&mut self) {
        self.phase = Phase::Closed;
        self.early.clear();
    }
}
