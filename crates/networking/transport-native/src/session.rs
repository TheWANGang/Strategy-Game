//! Native peer sessions and the [`NativeTransport`] entry point.

use std::future::pending;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use tokio::sync::{Mutex, mpsc};
use transport::{
    DATA_CHANNEL_LABEL, DtlsFingerprint, Error, HandshakeMessage, HandshakePort, IceCandidate,
    IceConnectionState, PeerSession, Result, RtcConfig, SessionDescription, Transport,
    fingerprint_from_sdp,
};
use webrtc::data_channel::{DataChannel, RTCDataChannelInit};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
    RTCIceCandidateInit, RTCIceConnectionState, RTCIceGatheringState, RTCIceServer,
    RTCPeerConnectionIceEvent, RTCSessionDescription,
};

use crate::channel::NativeChannel;
use crate::signaling::NativeSignaling;

/// Native [`Transport`] backed by `webrtc` and `tokio-tungstenite`.
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeTransport;

impl Transport for NativeTransport {
    type Signaling = NativeSignaling;
    type Session = NativeSession;

    async fn connect_signaling(&self, url: &str) -> Result<Self::Signaling> {
        NativeSignaling::connect(url).await
    }

    async fn open_session(&self, config: &RtcConfig) -> Result<Self::Session> {
        Box::pin(NativeSession::open(config)).await
    }
}

enum LocalEvent {
    Candidate(IceCandidate),
    GatheringComplete,
    IceState(IceConnectionState),
    RemoteChannel(Arc<dyn DataChannel>),
}

impl std::fmt::Debug for LocalEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Candidate(candidate) => f.debug_tuple("Candidate").field(candidate).finish(),
            Self::GatheringComplete => write!(f, "GatheringComplete"),
            Self::IceState(state) => f.debug_tuple("IceState").field(state).finish(),
            Self::RemoteChannel(_) => write!(f, "RemoteChannel"),
        }
    }
}

#[derive(Debug)]
struct SessionHandler {
    events: mpsc::UnboundedSender<LocalEvent>,
}

#[async_trait]
impl PeerConnectionEventHandler for SessionHandler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        if let Ok(init) = event.candidate.to_json() {
            if init.candidate.is_empty() {
                let _ = self.events.send(LocalEvent::GatheringComplete);
            } else {
                let _ = self.events.send(LocalEvent::Candidate(IceCandidate::new(
                    init.candidate,
                    init.sdp_mid,
                    init.sdp_mline_index,
                )));
            }
        }
    }

    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self.events.send(LocalEvent::GatheringComplete);
        }
    }

    async fn on_ice_connection_state_change(&self, state: RTCIceConnectionState) {
        let _ = self.events.send(LocalEvent::IceState(map_ice_state(state)));
    }

    async fn on_data_channel(&self, data_channel: Arc<dyn DataChannel>) {
        let _ = self.events.send(LocalEvent::RemoteChannel(data_channel));
    }
}

/// One native WebRTC session toward a single remote peer.
pub struct NativeSession {
    pc: Arc<dyn PeerConnection>,
    ice_state: Arc<Mutex<IceConnectionState>>,
    events: Mutex<Option<mpsc::UnboundedReceiver<LocalEvent>>>,
    started: AtomicBool,
    pending_remote: Mutex<Vec<IceCandidate>>,
    remote_ready: AtomicBool,
}

impl std::fmt::Debug for NativeSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeSession")
            .field("started", &self.started.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

impl NativeSession {
    async fn open(config: &RtcConfig) -> Result<Self> {
        let (tx, rx) = mpsc::unbounded_channel();
        let ice_servers = config
            .ice_servers()
            .iter()
            .map(|server| RTCIceServer {
                urls: server.urls().to_vec(),
                ..Default::default()
            })
            .collect();

        let pc = Box::pin(
            PeerConnectionBuilder::new()
                .with_configuration(
                    RTCConfigurationBuilder::default()
                        .with_ice_servers(ice_servers)
                        .build(),
                )
                .with_handler(Arc::new(SessionHandler { events: tx }))
                .with_udp_addrs(vec!["0.0.0.0:0".to_owned()])
                .build(),
        )
        .await
        .map_err(|err| Error::Backend(err.to_string()))?;

        Ok(Self {
            pc: Arc::new(pc),
            ice_state: Arc::new(Mutex::new(IceConnectionState::New)),
            events: Mutex::new(Some(rx)),
            started: AtomicBool::new(false),
            pending_remote: Mutex::new(Vec::new()),
            remote_ready: AtomicBool::new(false),
        })
    }

    fn begin_handshake(&self) -> Result<()> {
        if self.started.swap(true, Ordering::SeqCst) {
            Err(Error::InvalidState("handshake already started"))
        } else {
            Ok(())
        }
    }

    async fn take_events(&self) -> Result<mpsc::UnboundedReceiver<LocalEvent>> {
        self.events
            .lock()
            .await
            .take()
            .ok_or(Error::InvalidState("handshake already started"))
    }

    async fn apply_remote_candidate(&self, candidate: IceCandidate) -> Result<()> {
        if !self.remote_ready.load(Ordering::SeqCst) {
            self.pending_remote.lock().await.push(candidate);
            return Ok(());
        }
        add_ice_candidate(self.pc.as_ref(), &candidate).await
    }

    async fn flush_pending_candidates(&self) -> Result<()> {
        self.remote_ready.store(true, Ordering::SeqCst);
        let pending = std::mem::take(&mut *self.pending_remote.lock().await);
        for candidate in pending {
            add_ice_candidate(self.pc.as_ref(), &candidate).await?;
        }
        Ok(())
    }

    async fn set_remote(&self, description: &SessionDescription) -> Result<()> {
        let rtc = match description.kind() {
            transport::SdpType::Offer => RTCSessionDescription::offer(description.sdp().to_owned()),
            transport::SdpType::Answer => {
                RTCSessionDescription::answer(description.sdp().to_owned())
            }
        }
        .map_err(|err| Error::Backend(err.to_string()))?;
        self.pc
            .set_remote_description(rtc)
            .await
            .map_err(|err| Error::Backend(err.to_string()))?;
        self.flush_pending_candidates().await
    }

    async fn handle_local_event<H: HandshakePort>(
        &self,
        handshake: &mut H,
        event: LocalEvent,
        gathering_done: &mut bool,
        channel: &mut Option<NativeChannel>,
    ) -> Result<()> {
        match event {
            LocalEvent::Candidate(candidate) => {
                handshake
                    .send(HandshakeMessage::Candidate(candidate))
                    .await?;
            }
            LocalEvent::GatheringComplete => {
                if !*gathering_done {
                    handshake
                        .send(HandshakeMessage::Candidate(
                            IceCandidate::end_of_candidates(),
                        ))
                        .await?;
                    *gathering_done = true;
                }
            }
            LocalEvent::IceState(state) => {
                *self.ice_state.lock().await = state;
                if state.is_failed() {
                    return Err(Error::IceFailed);
                }
            }
            LocalEvent::RemoteChannel(remote) => {
                if channel.is_some() {
                    let _ = remote.close().await;
                } else {
                    *channel = Some(NativeChannel::attach(remote).await?);
                }
            }
        }
        Ok(())
    }

    async fn handle_remote_message(
        &self,
        message: HandshakeMessage,
        expect_answer: bool,
    ) -> Result<()> {
        match message {
            HandshakeMessage::Answer(answer) if expect_answer => {
                if answer.kind() != transport::SdpType::Answer {
                    return Err(Error::InvalidState("expected an SDP answer"));
                }
                self.set_remote(&answer).await
            }
            HandshakeMessage::Offer(_) if expect_answer => {
                Err(Error::InvalidState("received an offer while offering"))
            }
            HandshakeMessage::Candidate(candidate) => self.apply_remote_candidate(candidate).await,
            HandshakeMessage::Offer(_) | HandshakeMessage::Answer(_) => {
                Err(Error::InvalidState("unexpected handshake description"))
            }
        }
    }

    fn handshake_complete(&self, channel: Option<&NativeChannel>) -> bool {
        self.remote_ready.load(Ordering::SeqCst) && channel.is_some_and(NativeChannel::is_open)
    }

    async fn finish_handshake<H: HandshakePort>(
        &self,
        handshake: &mut H,
        channel: Option<NativeChannel>,
        expect_answer: bool,
    ) -> Result<NativeChannel> {
        let mut events = self.take_events().await?;
        let result = self
            .run_handshake_from(handshake, &mut events, channel, expect_answer, false)
            .await;
        self.spawn_ice_pump(events);
        result
    }

    fn spawn_ice_pump(&self, mut events: mpsc::UnboundedReceiver<LocalEvent>) {
        let ice_state = Arc::clone(&self.ice_state);
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                if let LocalEvent::IceState(state) = event {
                    *ice_state.lock().await = state;
                }
            }
        });
    }

    async fn run_handshake_from<H: HandshakePort>(
        &self,
        handshake: &mut H,
        events: &mut mpsc::UnboundedReceiver<LocalEvent>,
        mut channel: Option<NativeChannel>,
        expect_answer: bool,
        mut gathering_done: bool,
    ) -> Result<NativeChannel> {
        loop {
            if self.handshake_complete(channel.as_ref()) {
                self.flush_queued_handshake(handshake, events, &mut gathering_done, &mut channel)
                    .await?;
                return channel.ok_or(Error::InvalidState("data channel missing"));
            }

            tokio::select! {
                message = handshake.recv() => {
                    self.handle_remote_message(message?, expect_answer).await?;
                }
                local = events.recv() => {
                    let Some(event) = local else {
                        return Err(Error::Closed);
                    };
                    self.handle_local_event(
                        handshake,
                        event,
                        &mut gathering_done,
                        &mut channel,
                    )
                    .await?;
                }
                opened = async {
                    match channel.as_ref() {
                        Some(open) if !open.is_open() => open.wait_open().await,
                        _ => pending().await,
                    }
                } => {
                    opened?;
                }
            }
        }
    }

    async fn flush_queued_handshake<H: HandshakePort>(
        &self,
        handshake: &mut H,
        events: &mut mpsc::UnboundedReceiver<LocalEvent>,
        gathering_done: &mut bool,
        channel: &mut Option<NativeChannel>,
    ) -> Result<()> {
        while let Ok(event) = events.try_recv() {
            self.handle_local_event(handshake, event, gathering_done, channel)
                .await?;
        }
        Ok(())
    }
}

impl PeerSession for NativeSession {
    type Channel = NativeChannel;

    async fn offer<H: HandshakePort>(&self, handshake: &mut H) -> Result<Self::Channel> {
        self.begin_handshake()?;

        let dc = self
            .pc
            .create_data_channel(
                DATA_CHANNEL_LABEL,
                Some(RTCDataChannelInit {
                    ordered: true,
                    max_packet_life_time: None,
                    max_retransmits: None,
                    ..Default::default()
                }),
            )
            .await
            .map_err(|err| Error::Backend(err.to_string()))?;
        let channel = NativeChannel::attach(dc).await?;

        let offer = self
            .pc
            .create_offer(None)
            .await
            .map_err(|err| Error::Backend(err.to_string()))?;
        let local = SessionDescription::offer(offer.sdp.clone());
        self.pc
            .set_local_description(offer)
            .await
            .map_err(|err| Error::Backend(err.to_string()))?;
        handshake.send(HandshakeMessage::Offer(local)).await?;

        self.finish_handshake(handshake, Some(channel), true).await
    }

    async fn answer<H: HandshakePort>(&self, handshake: &mut H) -> Result<Self::Channel> {
        self.begin_handshake()?;
        let mut events = self.take_events().await?;
        let mut early = Vec::new();

        let wait_for_offer = async {
            loop {
                tokio::select! {
                    remote = handshake.recv() => {
                        match remote? {
                            HandshakeMessage::Offer(offer) => {
                                if offer.kind() != transport::SdpType::Offer {
                                    return Err(Error::InvalidState("expected an SDP offer"));
                                }
                                self.set_remote(&offer).await?;
                                return Ok(());
                            }
                            HandshakeMessage::Candidate(candidate) => {
                                self.apply_remote_candidate(candidate).await?;
                            }
                            HandshakeMessage::Answer(_) => {
                                return Err(Error::InvalidState(
                                    "received an answer while answering",
                                ));
                            }
                        }
                    }
                    local = events.recv() => {
                        match local {
                            Some(LocalEvent::IceState(state)) => {
                                *self.ice_state.lock().await = state;
                                if state.is_failed() {
                                    return Err(Error::IceFailed);
                                }
                            }
                            Some(event) => early.push(event),
                            None => return Err(Error::Closed),
                        }
                    }
                }
            }
        };

        if let Err(err) = wait_for_offer.await {
            self.spawn_ice_pump(events);
            return Err(err);
        }

        let answer = match self.pc.create_answer(None).await {
            Ok(answer) => answer,
            Err(err) => {
                self.spawn_ice_pump(events);
                return Err(Error::Backend(err.to_string()));
            }
        };
        let local = SessionDescription::answer(answer.sdp.clone());
        if let Err(err) = self.pc.set_local_description(answer).await {
            self.spawn_ice_pump(events);
            return Err(Error::Backend(err.to_string()));
        }
        if let Err(err) = handshake.send(HandshakeMessage::Answer(local)).await {
            self.spawn_ice_pump(events);
            return Err(err);
        }

        let mut channel = None;
        let mut gathering_done = false;
        for event in early {
            if let Err(err) = self
                .handle_local_event(handshake, event, &mut gathering_done, &mut channel)
                .await
            {
                self.spawn_ice_pump(events);
                return Err(err);
            }
        }

        let result = self
            .run_handshake_from(handshake, &mut events, channel, false, gathering_done)
            .await;
        self.spawn_ice_pump(events);
        result
    }

    async fn local_fingerprint(&self) -> Result<DtlsFingerprint> {
        let description = self
            .pc
            .local_description()
            .await
            .ok_or(Error::InvalidState("local description is not set"))?;
        fingerprint_from_sdp(&description.sdp)
    }

    async fn remote_fingerprint(&self) -> Result<DtlsFingerprint> {
        let description = self
            .pc
            .remote_description()
            .await
            .ok_or(Error::InvalidState("remote description is not set"))?;
        fingerprint_from_sdp(&description.sdp)
    }

    async fn ice_connection_state(&self) -> IceConnectionState {
        *self.ice_state.lock().await
    }

    async fn close(&self) -> Result<()> {
        *self.ice_state.lock().await = IceConnectionState::Closed;
        self.pc
            .close()
            .await
            .map_err(|err| Error::Backend(err.to_string()))
    }
}

async fn add_ice_candidate(pc: &dyn PeerConnection, candidate: &IceCandidate) -> Result<()> {
    let init = RTCIceCandidateInit {
        candidate: candidate.candidate().to_owned(),
        sdp_mid: candidate.sdp_mid().map(ToOwned::to_owned),
        sdp_mline_index: candidate.sdp_mline_index(),
        username_fragment: None,
        url: None,
    };
    pc.add_ice_candidate(init)
        .await
        .map_err(|err| Error::Backend(err.to_string()))
}

fn map_ice_state(state: RTCIceConnectionState) -> IceConnectionState {
    match state {
        RTCIceConnectionState::Checking => IceConnectionState::Checking,
        RTCIceConnectionState::Connected => IceConnectionState::Connected,
        RTCIceConnectionState::Completed => IceConnectionState::Completed,
        RTCIceConnectionState::Failed => IceConnectionState::Failed,
        RTCIceConnectionState::Disconnected => IceConnectionState::Disconnected,
        RTCIceConnectionState::Closed => IceConnectionState::Closed,
        _ => IceConnectionState::New,
    }
}
