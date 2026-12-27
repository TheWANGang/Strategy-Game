//! Native peer connections.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use webrtc::peer_connection::{
    PeerConnection as RtcPeer, PeerConnectionBuilder, PeerConnectionEventHandler,
    RTCConfigurationBuilder, RTCIceCandidateInit, RTCIceGatheringState, RTCIceServer,
    RTCPeerConnectionIceEvent, RTCPeerConnectionState, RTCSessionDescription,
};

use super::channel::{Channel, rtc_config};
use super::{backend, lock};
use crate::negotiation::Negotiation;
use crate::{
    ChannelConfig, ChannelHandler, Error, Fingerprints, IceCandidate, PeerConfig, PeerConnection,
    PeerHandler, PeerState, Result, SdpKind, SessionDescription,
};

/// How much the `webrtc` crate buffers per channel before our own queue fills up.
const RTC_BUFFER_BYTES: usize = 256 * 1024;

/// What happened, on its way to the [`PeerHandler`].
enum Event {
    Candidate(IceCandidate),
    State(PeerState),
    /// Every channel handler has had its last call.
    Finished,
}

/// Queues events, so that a slow [`PeerHandler`] does not hold up the task that keeps
/// the connection alive.
struct Forward(mpsc::UnboundedSender<Event>);

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Forward {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        // The end is reported as a gathering state.
        if let Ok(init) = event.candidate.to_json()
            && !init.candidate.is_empty()
        {
            let _ = self.0.send(Event::Candidate(IceCandidate {
                candidate: init.candidate,
                sdp_mid: init.sdp_mid,
                sdp_mline_index: init.sdp_mline_index,
            }));
        }
    }

    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self
                .0
                .send(Event::Candidate(IceCandidate::end_of_candidates()));
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        let state = match state {
            RTCPeerConnectionState::Connecting => PeerState::Connecting,
            RTCPeerConnectionState::Connected => PeerState::Connected,
            RTCPeerConnectionState::Disconnected => PeerState::Disconnected,
            RTCPeerConnectionState::Failed => PeerState::Failed,
            RTCPeerConnectionState::Closed => PeerState::Closed,
            _ => return,
        };
        let _ = self.0.send(Event::State(state));
    }
}

struct Inner {
    rtc: Box<dyn RtcPeer>,
    negotiation: Mutex<Negotiation>,
    state: Mutex<PeerState>,
    /// Each channel, and the task that ends after its handler's last call.
    channels: Mutex<Vec<(Channel, JoinHandle<()>)>>,
    closing: AtomicBool,
    events: mpsc::UnboundedSender<Event>,
    /// Changes, or loses its sender, after the peer handler's last call.
    finished: watch::Receiver<bool>,
    runtime: Handle,
}

impl Inner {
    /// Start closing, once. The rest happens on a task, so this works from anywhere,
    /// and is not cut short if a caller stops waiting.
    fn shut_down(self: &Arc<Self>) {
        let channels = {
            let mut channels = lock(&self.channels);
            if self.closing.swap(true, Ordering::SeqCst) {
                return;
            }
            std::mem::take(&mut *channels)
        };
        lock(&self.negotiation).close();
        for (channel, _) in &channels {
            channel.mark_closed();
        }
        let inner = Arc::clone(self);
        self.runtime.spawn(async move {
            // Closing twice is the only way this fails.
            let _ = inner.rtc.close().await;
            for (_, reader) in channels {
                let _ = reader.await;
            }
            let _ = inner.events.send(Event::Finished);
        });
    }

    /// Wrap a failure, unless it is only that the peer was closed meanwhile.
    fn failed(&self, error: webrtc::error::Error) -> Error {
        if self.closing.load(Ordering::SeqCst) {
            return Error::Closed;
        }
        backend(error)
    }

    async fn set_remote(&self, description: SessionDescription) -> Result<()> {
        let description = match description.kind {
            SdpKind::Offer => RTCSessionDescription::offer(description.sdp),
            SdpKind::Answer => RTCSessionDescription::answer(description.sdp),
        }
        .map_err(|error| self.failed(error))?;
        self.rtc
            .set_remote_description(description)
            .await
            .map_err(|error| self.failed(error))?;
        let early = lock(&self.negotiation).remote_set();
        for candidate in early {
            // One bad candidate does not stop the others from working.
            let _ = self.add_candidate(candidate).await;
        }
        Ok(())
    }

    async fn add_candidate(&self, candidate: IceCandidate) -> Result<()> {
        self.rtc
            .add_ice_candidate(RTCIceCandidateInit {
                candidate: candidate.candidate,
                sdp_mid: candidate.sdp_mid,
                sdp_mline_index: candidate.sdp_mline_index,
                ..Default::default()
            })
            .await
            .map_err(|error| self.failed(error))
    }

    async fn offer(&self) -> Result<SessionDescription> {
        let offer = self
            .rtc
            .create_offer(None)
            .await
            .map_err(|error| self.failed(error))?;
        let sdp = offer.sdp.clone();
        self.rtc
            .set_local_description(offer)
            .await
            .map_err(|error| self.failed(error))?;
        Ok(SessionDescription::offer(sdp))
    }

    async fn answer(&self, offer: SessionDescription) -> Result<SessionDescription> {
        self.set_remote(offer).await?;
        let answer = self
            .rtc
            .create_answer(None)
            .await
            .map_err(|error| self.failed(error))?;
        let sdp = answer.sdp.clone();
        self.rtc
            .set_local_description(answer)
            .await
            .map_err(|error| self.failed(error))?;
        Ok(SessionDescription::answer(sdp))
    }
}

/// Make every call to the peer handler.
async fn dispatch(
    peer: Weak<Inner>,
    handler: impl PeerHandler,
    mut events: mpsc::UnboundedReceiver<Event>,
    finished: watch::Sender<bool>,
) {
    let mut gathering = true;
    while let Some(event) = events.recv().await {
        match event {
            Event::Candidate(candidate) => {
                if gathering {
                    gathering = !candidate.is_end_of_candidates();
                    handler.on_ice_candidate(candidate);
                }
            }
            Event::State(PeerState::Closed) => {
                // `Closed` is only passed on when the channels are finished too.
                if let Some(peer) = peer.upgrade() {
                    peer.shut_down();
                }
            }
            Event::State(state) => {
                let changed = peer
                    .upgrade()
                    .is_some_and(|peer| std::mem::replace(&mut *lock(&peer.state), state) != state);
                if changed {
                    handler.on_state(state);
                }
            }
            Event::Finished => {
                if let Some(peer) = peer.upgrade() {
                    *lock(&peer.state) = PeerState::Closed;
                }
                handler.on_state(PeerState::Closed);
                break;
            }
        }
    }
    drop(handler);
    let _ = finished.send(true);
}

/// A connection to one remote peer. See [`PeerConnection`].
pub struct Peer {
    inner: Arc<Inner>,
}

impl fmt::Debug for Peer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Peer")
            .field("state", &self.state())
            .finish_non_exhaustive()
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.inner.shut_down();
    }
}

impl PeerConnection for Peer {
    type Channel = Channel;

    async fn connect(config: &PeerConfig, handler: impl PeerHandler) -> Result<Self> {
        let runtime = Handle::try_current()
            .map_err(|_| Error::InvalidState("connect must be called inside a Tokio runtime"))?;
        let ice_servers = config
            .ice_servers
            .iter()
            .map(|server| RTCIceServer {
                urls: server.urls.clone(),
                username: server.username.clone(),
                credential: server.credential.clone(),
            })
            .collect();
        let (events, event_queue) = mpsc::unbounded_channel();
        let rtc = Box::pin(
            PeerConnectionBuilder::new()
                .with_configuration(
                    RTCConfigurationBuilder::default()
                        .with_ice_servers(ice_servers)
                        .build(),
                )
                .with_handler(Arc::new(Forward(events.clone())))
                .with_data_channel_send_buffer_limit(RTC_BUFFER_BYTES)
                // One socket per network interface.
                .with_udp_addrs(vec!["0.0.0.0:0".to_owned()])
                .build(),
        )
        .await
        .map_err(backend)?;
        let (finished_sender, finished) = watch::channel(false);
        let inner = Arc::new(Inner {
            rtc: Box::new(rtc),
            negotiation: Mutex::new(Negotiation::new()),
            state: Mutex::new(PeerState::New),
            channels: Mutex::new(Vec::new()),
            closing: AtomicBool::new(false),
            events,
            finished,
            runtime: runtime.clone(),
        });
        runtime.spawn(dispatch(
            Arc::downgrade(&inner),
            handler,
            event_queue,
            finished_sender,
        ));
        Ok(Self { inner })
    }

    async fn open_channel(
        &self,
        config: &ChannelConfig,
        handler: impl ChannelHandler,
    ) -> Result<Channel> {
        let inner = &self.inner;
        lock(&inner.negotiation).add_channel(config)?;
        let rtc = inner
            .rtc
            .create_data_channel(config.label, Some(rtc_config(config)))
            .await
            .map_err(|error| {
                lock(&inner.negotiation).forget_channel(config.id);
                backend(error)
            })?;
        // Closing takes the list under the same lock, so it sees every channel in it.
        let mut channels = lock(&inner.channels);
        if inner.closing.load(Ordering::SeqCst) {
            return Err(Error::Closed);
        }
        let (channel, reader) = Channel::start(&inner.runtime, *config, rtc, handler);
        channels.push((channel.clone(), reader));
        Ok(channel)
    }

    async fn create_offer(&self) -> Result<SessionDescription> {
        lock(&self.inner.negotiation).begin_offer()?;
        let offer = Box::pin(self.inner.offer()).await;
        let mut negotiation = lock(&self.inner.negotiation);
        match &offer {
            Ok(offer) => negotiation.offer_created(&offer.sdp),
            Err(_) => negotiation.offer_failed(),
        }
        offer
    }

    async fn accept_offer(&self, offer: SessionDescription) -> Result<SessionDescription> {
        if offer.kind != SdpKind::Offer {
            return Err(Error::InvalidState("expected an offer, not an answer"));
        }
        lock(&self.inner.negotiation).begin_accept(&offer.sdp)?;
        let answer = Box::pin(self.inner.answer(offer)).await;
        let mut negotiation = lock(&self.inner.negotiation);
        match &answer {
            Ok(answer) => negotiation.answer_created(&answer.sdp),
            Err(_) => negotiation.offer_failed(),
        }
        answer
    }

    async fn accept_answer(&self, answer: SessionDescription) -> Result<()> {
        if answer.kind != SdpKind::Answer {
            return Err(Error::InvalidState("expected an answer, not an offer"));
        }
        lock(&self.inner.negotiation).begin_answer(&answer.sdp)?;
        let accepted = Box::pin(self.inner.set_remote(answer)).await;
        let mut negotiation = lock(&self.inner.negotiation);
        match accepted {
            Ok(()) => negotiation.answer_accepted(),
            Err(_) => negotiation.answer_failed(),
        }
        accepted
    }

    async fn add_ice_candidate(&self, candidate: IceCandidate) -> Result<()> {
        let ready = lock(&self.inner.negotiation).candidate(candidate)?;
        match ready {
            Some(candidate) => self.inner.add_candidate(candidate).await,
            None => Ok(()),
        }
    }

    fn fingerprints(&self) -> Result<Fingerprints> {
        lock(&self.inner.negotiation).fingerprints()
    }

    fn state(&self) -> PeerState {
        *lock(&self.inner.state)
    }

    async fn close(&self) {
        self.inner.shut_down();
        let mut finished = self.inner.finished.clone();
        // An error means the task making the calls is gone, so there are none left.
        let _ = finished.wait_for(|finished| *finished).await;
    }
}
