//! Which calls are allowed when, kept apart from the backends so they agree.

use crate::{ChannelConfig, Error, IceCandidate, MAX_CHANNEL_ID, Result};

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
}

impl Negotiation {
    pub(crate) fn new() -> Self {
        Self {
            phase: Phase::New,
            channels: Vec::new(),
            remote_set: false,
            early: Vec::new(),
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

    /// Start creating or accepting an offer.
    pub(crate) fn begin(&mut self) -> Result<()> {
        match self.phase {
            Phase::New if self.channels.is_empty() => {
                Err(Error::InvalidState("open a channel first"))
            }
            Phase::New => {
                self.phase = Phase::Busy;
                Ok(())
            }
            Phase::Closed => Err(Error::Closed),
            _ => Err(Error::InvalidState("an offer or answer already exists")),
        }
    }

    /// Start accepting an answer.
    pub(crate) fn begin_answer(&mut self) -> Result<()> {
        match self.phase {
            Phase::Offered => {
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

    pub(crate) fn offer_created(&mut self) {
        self.end(Phase::Offered);
    }

    /// Accepting an answer failed; another can be tried.
    pub(crate) fn answer_failed(&mut self) {
        self.end(Phase::Offered);
    }

    pub(crate) fn settled(&mut self) {
        self.end(Phase::Settled);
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
