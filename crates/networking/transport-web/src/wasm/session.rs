//! Browser peer sessions and the [`WebTransport`] entry point.

use std::cell::{Cell, RefCell};
use std::future::pending;
use std::rc::Rc;

use futures::future::FutureExt;
use futures_channel::mpsc;
use futures_util::StreamExt;
use js_sys::Array;
use transport::{
    DATA_CHANNEL_LABEL, DtlsFingerprint, Error, HandshakeMessage, HandshakePort, IceCandidate,
    IceConnectionState, PeerSession, Result, RtcConfig, SdpType, SessionDescription, Transport,
    fingerprint_from_sdp,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{
    RtcConfiguration, RtcDataChannelEvent, RtcDataChannelInit, RtcIceCandidateInit,
    RtcIceConnectionState, RtcIceGatheringState, RtcIceServer, RtcPeerConnection,
    RtcPeerConnectionIceEvent, RtcSdpType, RtcSessionDescriptionInit,
};

use crate::wasm::channel::WebChannel;
use crate::wasm::error::{js_error, promise};
use crate::wasm::signaling::WebSignaling;

/// Browser [`Transport`] backed by `RtcPeerConnection` and `WebSocket`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WebTransport;

impl Transport for WebTransport {
    /// Browser signaling WebSocket.
    type Signaling = WebSignaling;
    /// Browser WebRTC peer session.
    type Session = WebSession;

    /// Open a browser signaling WebSocket at `url`.
    async fn connect_signaling(&self, url: &str) -> Result<Self::Signaling> {
        WebSignaling::connect(url).await
    }

    /// Open a STUN-only browser peer session.
    async fn open_session(&self, config: &RtcConfig) -> Result<Self::Session> {
        WebSession::open(config)
    }
}

/// Event forwarded from browser peer-connection callbacks.
enum LocalEvent {
    /// Local trickle candidate.
    Candidate(IceCandidate),
    /// ICE gathering finished.
    GatheringComplete,
    /// ICE connection state changed.
    IceState(IceConnectionState),
    /// Remote peer opened a data channel.
    RemoteChannel(web_sys::RtcDataChannel),
}

/// One browser WebRTC session toward a single remote peer.
pub struct WebSession {
    /// Browser peer connection.
    pc: RtcPeerConnection,
    /// Last observed ICE connection state.
    ice_state: Rc<Cell<IceConnectionState>>,
    /// Handshake event receiver, taken when the handshake starts.
    events: RefCell<Option<mpsc::UnboundedReceiver<LocalEvent>>>,
    /// Whether offer or answer has already started.
    started: Cell<bool>,
    /// Remote candidates received before the remote description is applied.
    pending_remote: RefCell<Vec<IceCandidate>>,
    /// Whether the remote description has been applied.
    remote_ready: Cell<bool>,
    /// ICE candidate callback kept alive for the lifetime of the session.
    _on_ice: Closure<dyn FnMut(RtcPeerConnectionIceEvent)>,
    /// ICE state callback kept alive for the lifetime of the session.
    _on_ice_state: Closure<dyn FnMut(web_sys::Event)>,
    /// Gathering callback kept alive for the lifetime of the session.
    _on_gather: Closure<dyn FnMut(web_sys::Event)>,
    /// Data-channel callback kept alive for the lifetime of the session.
    _on_data: Closure<dyn FnMut(RtcDataChannelEvent)>,
}

impl std::fmt::Debug for WebSession {
    /// Format handshake start state without printing the peer connection.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebSession")
            .field("started", &self.started.get())
            .finish_non_exhaustive()
    }
}

impl WebSession {
    /// Create a STUN-only peer connection and install event callbacks.
    fn open(config: &RtcConfig) -> Result<Self> {
        let servers = Array::new();
        for server in config.ice_servers() {
            let ice = RtcIceServer::new();
            let urls = Array::new();
            for url in server.urls() {
                urls.push(&wasm_bindgen::JsValue::from_str(url));
            }
            ice.set_urls(&urls);
            servers.push(&ice);
        }
        let rtc = RtcConfiguration::new();
        rtc.set_ice_servers(&servers);

        let pc = RtcPeerConnection::new_with_configuration(&rtc).map_err(js_error)?;
        let (tx, rx) = mpsc::unbounded();
        let ice_state = Rc::new(Cell::new(IceConnectionState::New));

        let ice_tx = tx.clone();
        let on_ice = Closure::wrap(Box::new(move |event: RtcPeerConnectionIceEvent| {
            match event.candidate() {
                Some(candidate) if !candidate.candidate().is_empty() => {
                    let _ = ice_tx.unbounded_send(LocalEvent::Candidate(IceCandidate::new(
                        candidate.candidate(),
                        candidate.sdp_mid(),
                        candidate.sdp_m_line_index(),
                    )));
                }
                _ => {
                    let _ = ice_tx.unbounded_send(LocalEvent::GatheringComplete);
                }
            }
        }) as Box<dyn FnMut(_)>);

        let state_pc = pc.clone();
        let state_cell = Rc::clone(&ice_state);
        let state_tx = tx.clone();
        let on_ice_state = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            let mapped = map_ice_state(state_pc.ice_connection_state());
            state_cell.set(mapped);
            let _ = state_tx.unbounded_send(LocalEvent::IceState(mapped));
        }) as Box<dyn FnMut(_)>);

        let gather_pc = pc.clone();
        let gather_tx = tx.clone();
        let on_gather = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            if gather_pc.ice_gathering_state() == RtcIceGatheringState::Complete {
                let _ = gather_tx.unbounded_send(LocalEvent::GatheringComplete);
            }
        }) as Box<dyn FnMut(_)>);

        let data_tx = tx;
        let on_data = Closure::wrap(Box::new(move |event: RtcDataChannelEvent| {
            let _ = data_tx.unbounded_send(LocalEvent::RemoteChannel(event.channel()));
        }) as Box<dyn FnMut(_)>);

        pc.set_onicecandidate(Some(on_ice.as_ref().unchecked_ref()));
        pc.set_oniceconnectionstatechange(Some(on_ice_state.as_ref().unchecked_ref()));
        pc.set_onicegatheringstatechange(Some(on_gather.as_ref().unchecked_ref()));
        pc.set_ondatachannel(Some(on_data.as_ref().unchecked_ref()));

        Ok(Self {
            pc,
            ice_state,
            events: RefCell::new(Some(rx)),
            started: Cell::new(false),
            pending_remote: RefCell::new(Vec::new()),
            remote_ready: Cell::new(false),
            _on_ice: on_ice,
            _on_ice_state: on_ice_state,
            _on_gather: on_gather,
            _on_data: on_data,
        })
    }

    /// Mark the handshake started. A second start is an invalid state.
    fn begin_handshake(&self) -> Result<()> {
        if self.started.replace(true) {
            Err(Error::InvalidState("handshake already started"))
        } else {
            Ok(())
        }
    }

    /// Take the handshake event receiver. It can be taken only once.
    fn take_events(&self) -> Result<mpsc::UnboundedReceiver<LocalEvent>> {
        self.events
            .borrow_mut()
            .take()
            .ok_or(Error::InvalidState("handshake already started"))
    }

    /// Apply a remote candidate, or buffer it until the remote description exists.
    async fn apply_remote_candidate(&self, candidate: IceCandidate) -> Result<()> {
        if !self.remote_ready.get() {
            self.pending_remote.borrow_mut().push(candidate);
            return Ok(());
        }
        add_ice_candidate(&self.pc, &candidate).await
    }

    /// Mark the remote description ready and apply buffered candidates.
    async fn flush_pending_candidates(&self) -> Result<()> {
        self.remote_ready.set(true);
        let pending = std::mem::take(&mut *self.pending_remote.borrow_mut());
        for candidate in pending {
            add_ice_candidate(&self.pc, &candidate).await?;
        }
        Ok(())
    }

    /// Apply a remote offer or answer and flush buffered candidates.
    async fn set_remote(&self, description: &SessionDescription) -> Result<()> {
        let init = match description.kind() {
            SdpType::Offer => RtcSessionDescriptionInit::new(RtcSdpType::Offer),
            SdpType::Answer => RtcSessionDescriptionInit::new(RtcSdpType::Answer),
        };
        init.set_sdp(description.sdp());
        promise(self.pc.set_remote_description(&init)).await?;
        self.flush_pending_candidates().await
    }

    /// Forward a local ICE event onto the handshake port or session state.
    async fn handle_local_event<H: HandshakePort>(
        &self,
        handshake: &mut H,
        event: LocalEvent,
        gathering_done: &mut bool,
        channel: &mut Option<WebChannel>,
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
                self.ice_state.set(state);
                if state.is_failed() {
                    return Err(Error::IceFailed);
                }
            }
            LocalEvent::RemoteChannel(remote) => {
                if channel.is_some() {
                    remote.close();
                } else {
                    *channel = Some(WebChannel::attach(remote)?);
                }
            }
        }
        Ok(())
    }

    /// Apply a remote handshake message from the offerer or answerer path.
    async fn handle_remote_message(
        &self,
        message: HandshakeMessage,
        expect_answer: bool,
    ) -> Result<()> {
        match message {
            HandshakeMessage::Answer(answer) if expect_answer => {
                if answer.kind() != SdpType::Answer {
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

    /// Whether the remote description is applied and `sg` is open.
    fn handshake_complete(&self, channel: Option<&WebChannel>) -> bool {
        self.remote_ready.get() && channel.is_some_and(WebChannel::is_open)
    }

    /// Drive the handshake to an open `sg` channel.
    async fn finish_handshake<H: HandshakePort>(
        &self,
        handshake: &mut H,
        channel: Option<WebChannel>,
        expect_answer: bool,
    ) -> Result<WebChannel> {
        let mut events = self.take_events()?;
        self.run_handshake(handshake, &mut events, channel, expect_answer, false)
            .await
    }

    /// Multiplex remote handshake messages, local events, and channel open.
    async fn run_handshake<H: HandshakePort>(
        &self,
        handshake: &mut H,
        events: &mut mpsc::UnboundedReceiver<LocalEvent>,
        mut channel: Option<WebChannel>,
        expect_answer: bool,
        mut gathering_done: bool,
    ) -> Result<WebChannel> {
        loop {
            if self.handshake_complete(channel.as_ref()) {
                while let Ok(event) = events.try_recv() {
                    self.handle_local_event(handshake, event, &mut gathering_done, &mut channel)
                        .await?;
                }
                return channel.ok_or(Error::InvalidState("data channel missing"));
            }

            let opened = async {
                match channel.as_ref() {
                    Some(open) if !open.is_open() => open.wait_open().await,
                    _ => pending().await,
                }
            };

            futures::select! {
                message = handshake.recv().fuse() => {
                    self.handle_remote_message(message?, expect_answer).await?;
                }
                event = events.next().fuse() => {
                    let Some(event) = event else {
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
                result = opened.fuse() => {
                    result?;
                }
            }
        }
    }

    /// Read local or remote SDP text after the description is set.
    fn description_sdp(&self, local: bool) -> Result<String> {
        let description = if local {
            self.pc.local_description()
        } else {
            self.pc.remote_description()
        }
        .ok_or(Error::InvalidState(if local {
            "local description is not set"
        } else {
            "remote description is not set"
        }))?;
        Ok(description.sdp())
    }
}

impl PeerSession for WebSession {
    /// Browser `sg` data channel.
    type Channel = WebChannel;

    /// Create the `sg` channel, send an offer, and run the handshake.
    async fn offer<H: HandshakePort>(&self, handshake: &mut H) -> Result<Self::Channel> {
        self.begin_handshake()?;

        let init = RtcDataChannelInit::new();
        init.set_ordered(true);
        let dc = self
            .pc
            .create_data_channel_with_data_channel_dict(DATA_CHANNEL_LABEL, &init);
        let channel = WebChannel::attach(dc)?;

        let offer = promise(self.pc.create_offer())
            .await?
            .unchecked_into::<RtcSessionDescriptionInit>();
        let sdp = offer
            .get_sdp()
            .ok_or(Error::InvalidState("offer SDP is missing"))?;
        promise(self.pc.set_local_description(&offer)).await?;
        handshake
            .send(HandshakeMessage::Offer(SessionDescription::offer(sdp)))
            .await?;

        self.finish_handshake(handshake, Some(channel), true).await
    }

    /// Wait for a remote offer, send an answer, and run the handshake.
    async fn answer<H: HandshakePort>(&self, handshake: &mut H) -> Result<Self::Channel> {
        self.begin_handshake()?;
        let mut events = self.take_events()?;
        let mut early = Vec::new();

        loop {
            futures::select! {
                message = handshake.recv().fuse() => match message? {
                    HandshakeMessage::Offer(offer) => {
                        if offer.kind() != SdpType::Offer {
                            return Err(Error::InvalidState("expected an SDP offer"));
                        }
                        self.set_remote(&offer).await?;
                        break;
                    }
                    HandshakeMessage::Candidate(candidate) => {
                        self.apply_remote_candidate(candidate).await?;
                    }
                    HandshakeMessage::Answer(_) => {
                        return Err(Error::InvalidState("received an answer while answering"));
                    }
                },
                event = events.next().fuse() => match event {
                    Some(LocalEvent::IceState(state)) => {
                        self.ice_state.set(state);
                        if state.is_failed() {
                            return Err(Error::IceFailed);
                        }
                    }
                    Some(event) => early.push(event),
                    None => return Err(Error::Closed),
                },
            }
        }

        let answer = promise(self.pc.create_answer())
            .await?
            .unchecked_into::<RtcSessionDescriptionInit>();
        let sdp = answer
            .get_sdp()
            .ok_or(Error::InvalidState("answer SDP is missing"))?;
        promise(self.pc.set_local_description(&answer)).await?;
        handshake
            .send(HandshakeMessage::Answer(SessionDescription::answer(sdp)))
            .await?;

        let mut channel = None;
        let mut gathering_done = false;
        for event in early {
            self.handle_local_event(handshake, event, &mut gathering_done, &mut channel)
                .await?;
        }

        self.run_handshake(handshake, &mut events, channel, false, gathering_done)
            .await
    }

    /// Read the SHA-256 fingerprint from the local SDP.
    async fn local_fingerprint(&self) -> Result<DtlsFingerprint> {
        fingerprint_from_sdp(&self.description_sdp(true)?)
    }

    /// Read the SHA-256 fingerprint from the remote SDP.
    async fn remote_fingerprint(&self) -> Result<DtlsFingerprint> {
        fingerprint_from_sdp(&self.description_sdp(false)?)
    }

    /// Current ICE connection state from the browser peer connection.
    async fn ice_connection_state(&self) -> IceConnectionState {
        map_ice_state(self.pc.ice_connection_state())
    }

    /// Close the browser peer connection and mark ICE as closed.
    async fn close(&self) -> Result<()> {
        self.ice_state.set(IceConnectionState::Closed);
        self.pc.close();
        Ok(())
    }
}

/// Add one remote ICE candidate, or the end-of-candidates marker.
async fn add_ice_candidate(pc: &RtcPeerConnection, candidate: &IceCandidate) -> Result<()> {
    if candidate.is_end_of_candidates() {
        promise(pc.add_ice_candidate_with_opt_rtc_ice_candidate_init(None)).await?;
        return Ok(());
    }
    let init = RtcIceCandidateInit::new(candidate.candidate());
    init.set_sdp_mid(candidate.sdp_mid());
    init.set_sdp_m_line_index(candidate.sdp_mline_index());
    promise(pc.add_ice_candidate_with_opt_rtc_ice_candidate_init(Some(&init))).await?;
    Ok(())
}

/// Map a browser ICE connection state onto the transport enum.
fn map_ice_state(state: RtcIceConnectionState) -> IceConnectionState {
    match state {
        RtcIceConnectionState::Checking => IceConnectionState::Checking,
        RtcIceConnectionState::Connected => IceConnectionState::Connected,
        RtcIceConnectionState::Completed => IceConnectionState::Completed,
        RtcIceConnectionState::Failed => IceConnectionState::Failed,
        RtcIceConnectionState::Disconnected => IceConnectionState::Disconnected,
        RtcIceConnectionState::Closed => IceConnectionState::Closed,
        RtcIceConnectionState::New | _ => IceConnectionState::New,
    }
}
