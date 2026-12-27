//! One connection to one remote peer.

use std::future::Future;

use super::{
    ChannelConfig, ChannelHandler, DataChannel, Fingerprints, IceCandidate, MaybeSend, MaybeSync,
    PeerConfig, Result, SessionDescription,
};

/// State of a peer connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerState {
    /// Nothing has started.
    New,
    /// Looking for a route, or setting up encryption.
    Connecting,
    /// Connected.
    Connected,
    /// Contact was lost. It may come back by itself.
    Disconnected,
    /// No route was found, or contact did not come back.
    Failed,
    /// Closed. Final.
    Closed,
}

/// Receives what happens on a peer connection.
///
/// Calls come one at a time and in order. They must not block. No call is made from
/// inside a method of [`PeerConnection`] or [`DataChannel`], so a handler may use
/// those, or drop the peer.
pub trait PeerHandler: MaybeSend + MaybeSync + 'static {
    /// A local candidate to pass to the remote peer's
    /// [`add_ice_candidate`](PeerConnection::add_ice_candidate). The last one is
    /// [`IceCandidate::end_of_candidates`].
    ///
    /// The first can arrive before the offer or answer has been returned.
    fn on_ice_candidate(&self, candidate: IceCandidate);

    /// The connection changed state. Nothing follows [`PeerState::Closed`].
    fn on_state(&self, state: PeerState);
}

/// A connection to one remote peer.
///
/// To connect: both sides [`connect`](Self::connect) and open the same channels. One
/// side calls [`create_offer`](Self::create_offer), the other answers it with
/// [`accept_offer`](Self::accept_offer), and the first takes the answer with
/// [`accept_answer`](Self::accept_answer). Meanwhile each passes its candidates to the
/// other's [`add_ice_candidate`](Self::add_ice_candidate). Which side offers is up to
/// the caller.
///
/// Dropping the peer closes it. Finish the async calls that are started: one dropped
/// halfway can leave the peer unable to connect.
pub trait PeerConnection: Sized {
    /// Data channel on this connection.
    type Channel: DataChannel;

    /// Create a connection. It does not contact anybody yet.
    ///
    /// Natively this must be called inside a Tokio runtime, which then drives the
    /// connection.
    ///
    /// # Errors
    ///
    /// If the settings are refused, or the connection cannot be created.
    fn connect(
        config: &PeerConfig,
        handler: impl PeerHandler,
    ) -> impl Future<Output = Result<Self>> + MaybeSend;

    /// Open a data channel. The remote peer must open one with the same settings.
    ///
    /// # Errors
    ///
    /// After an offer has been created or accepted, or if the id is taken or invalid.
    fn open_channel(
        &self,
        config: &ChannelConfig,
        handler: impl ChannelHandler,
    ) -> impl Future<Output = Result<Self::Channel>> + MaybeSend;

    /// Start connecting. Pass the offer to the remote peer.
    ///
    /// # Errors
    ///
    /// If no channel is open, or an offer has already been created or accepted.
    fn create_offer(&self) -> impl Future<Output = Result<SessionDescription>> + MaybeSend;

    /// Take the remote peer's offer. Pass the answer back.
    ///
    /// # Errors
    ///
    /// If no channel is open, an offer has already been created or accepted, or the
    /// offer is not valid.
    fn accept_offer(
        &self,
        offer: SessionDescription,
    ) -> impl Future<Output = Result<SessionDescription>> + MaybeSend;

    /// Take the remote peer's answer.
    ///
    /// # Errors
    ///
    /// If this side did not offer or already has an answer, or the answer is not valid.
    fn accept_answer(
        &self,
        answer: SessionDescription,
    ) -> impl Future<Output = Result<()>> + MaybeSend;

    /// Take one of the remote peer's candidates. Any that come before its offer or
    /// answer are kept until then.
    ///
    /// # Errors
    ///
    /// If the candidate is refused. The connection can still succeed through another.
    /// A kept candidate that turns out to be invalid is skipped without an error.
    fn add_ice_candidate(
        &self,
        candidate: IceCandidate,
    ) -> impl Future<Output = Result<()>> + MaybeSend;

    /// Fingerprints of both certificates, to check that nobody sits in the middle. The
    /// connection cannot open with any others.
    ///
    /// # Errors
    ///
    /// Until [`accept_offer`](Self::accept_offer) or
    /// [`accept_answer`](Self::accept_answer) has returned, and after closing.
    fn fingerprints(&self) -> Result<Fingerprints>;

    /// Current state.
    fn state(&self) -> PeerState;

    /// Close the connection and its channels, and wait until the handlers have had
    /// their last call. Messages still being sent may be lost.
    ///
    /// Do not wait for this inside a handler, as it waits for the handler to return.
    fn close(&self) -> impl Future<Output = ()> + MaybeSend;
}
