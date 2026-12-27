//! The exchange itself.

use crypto::peer_key::{Audience, Challenge, PeerId, PeerKey};
use transport_rtc::{DataChannel, Fingerprints, PeerConnection};

use crate::inbox::{Inbox, inbox};
use crate::wire::Message;
use crate::{CHANNEL, Error, Result};

/// The [`CHANNEL`] of one connection, on which the peers have yet to prove who they are.
#[derive(Debug)]
#[must_use = "the other peer is not known until `exchange` returns"]
pub struct Identity<C> {
    channel: C,
    inbox: Inbox,
}

impl<C: DataChannel> Identity<C> {
    /// Open the channel. As with any channel, both peers do this before the offer or
    /// answer.
    ///
    /// # Errors
    ///
    /// [`Error::Transport`] if the channel cannot be opened.
    pub async fn open(peer: &impl PeerConnection<Channel = C>) -> Result<Self> {
        let (handler, inbox) = inbox();
        let channel = peer.open_channel(&CHANNEL, handler).await?;
        Ok(Self { channel, inbox })
    }

    /// Prove to the other peer that this one holds `key`, and return who the other one is
    /// once it has proven that too.
    ///
    /// `peer` is the connection that this was opened on. Call this when it has both the
    /// offer and the answer. It then waits for the channel to open.
    ///
    /// A peer that dialed somebody passes their id as `expected`. With `None`, any peer is
    /// accepted that proves its id, and it is up to the caller whether it is welcome.
    ///
    /// There is no time limit. Drop the future to give up.
    ///
    /// # Errors
    ///
    /// If the other peer is not proven to be who it says, or is not the expected one.
    /// Close the connection then, which also tells the other peer.
    pub async fn exchange(
        mut self,
        peer: &impl PeerConnection<Channel = C>,
        key: &PeerKey,
        expected: Option<PeerId>,
    ) -> Result<PeerId> {
        let Fingerprints { local, remote } = peer.fingerprints()?;
        let challenge = Challenge::new(Audience::Peer {
            verifier: key.id(),
            prover_fingerprint: remote,
            verifier_fingerprint: local,
        })?;

        self.inbox.opened().await?;
        self.send(Message::Hello {
            id: key.id(),
            nonce: challenge.nonce(),
        })?;

        let Message::Hello { id, nonce } = self.receive().await? else {
            return Err(Error::Protocol("the proof came before the hello"));
        };
        if let Some(expected) = expected
            && expected != id
        {
            return Err(Error::WrongPeer {
                expected,
                actual: id,
            });
        }
        // The id is only claimed so far. Signing for it is safe, as the fingerprints are
        // this connection's own: the proof is of no use on any other.
        let audience = Audience::Peer {
            verifier: id,
            prover_fingerprint: local,
            verifier_fingerprint: remote,
        };
        self.send(Message::Proof(key.prove(&nonce, &audience)))?;

        let Message::Proof(proof) = self.receive().await? else {
            return Err(Error::Protocol("a second hello came"));
        };
        challenge.verify(&id, &proof)?;
        Ok(id)
    }

    #[allow(clippy::needless_pass_by_value)] // made for the call
    fn send(&self, message: Message) -> Result<()> {
        Ok(self.channel.send(message.encode())?)
    }

    async fn receive(&mut self) -> Result<Message> {
        Message::decode(self.inbox.message().await?)
    }
}
