//! Browser peer connections.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};

use js_sys::{Array, Function, Promise};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::spawn_local;
use web_sys::{Event, RtcPeerConnection, RtcPeerConnectionIceEvent, RtcSessionDescriptionInit};

use super::channel::{Attached, Channel, listen};
use super::convert::{self, js_error, wait};
use crate::negotiation::Negotiation;
use crate::{
    ChannelConfig, ChannelHandler, Error, Fingerprints, IceCandidate, PeerConfig, PeerConnection,
    PeerHandler, PeerState, Result, SdpKind, SessionDescription,
};

/// What the browser calls.
struct Callbacks {
    _on_candidate: Closure<dyn FnMut(RtcPeerConnectionIceEvent)>,
    _on_state: Closure<dyn FnMut(Event)>,
}

/// A promise, and the function that settles it.
struct Signal {
    promise: Promise,
    settle: Function,
}

impl Signal {
    fn new() -> Self {
        let mut settle = Function::default();
        let promise = Promise::new(&mut |resolve, _| settle = resolve);
        Self { promise, settle }
    }

    fn settle(&self) {
        let _ = self.settle.call0(&JsValue::UNDEFINED);
    }
}

struct Inner {
    rtc: RtcPeerConnection,
    handler: Rc<dyn PeerHandler>,
    negotiation: RefCell<Negotiation>,
    state: Cell<PeerState>,
    channels: RefCell<Vec<Attached>>,
    callbacks: RefCell<Option<Callbacks>>,
    closing: Cell<bool>,
    /// Settles after the peer handler's last call.
    finished: Signal,
}

impl Inner {
    /// Start closing, once. The handlers' last calls come later, as this can run
    /// inside one of them.
    fn shut_down(self: &Rc<Self>) {
        if self.closing.replace(true) {
            return;
        }
        self.negotiation.borrow_mut().close();
        let channels = self.channels.take();
        for channel in &channels {
            channel.detach();
        }
        self.rtc.set_onicecandidate(None);
        self.rtc.set_onconnectionstatechange(None);
        self.rtc.close();
        let inner = Rc::clone(self);
        spawn_local(async move {
            for channel in channels {
                channel.finish();
            }
            inner.state.set(PeerState::Closed);
            inner.handler.on_state(PeerState::Closed);
            inner.callbacks.take();
            inner.finished.settle();
        });
    }

    /// Have the browser report candidates and state changes.
    fn listen(self: &Rc<Self>) {
        let on_candidate = {
            let handler = Rc::clone(&self.handler);
            let mut gathering = true;
            listen(move |event: RtcPeerConnectionIceEvent| {
                let candidate = event
                    .candidate()
                    .map(|candidate| IceCandidate {
                        candidate: candidate.candidate(),
                        sdp_mid: candidate.sdp_mid(),
                        sdp_mline_index: candidate.sdp_m_line_index(),
                    })
                    // Firefox names a media section on its end marker.
                    .filter(|candidate| !candidate.is_end_of_candidates())
                    .unwrap_or_else(IceCandidate::end_of_candidates);
                // Browsers may report the end twice, as an empty candidate and as none.
                if gathering {
                    gathering = !candidate.is_end_of_candidates();
                    handler.on_ice_candidate(candidate);
                }
            })
        };
        let on_state = {
            let inner: Weak<Self> = Rc::downgrade(self);
            listen(move |_: Event| {
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                let state = convert::peer_state(inner.rtc.connection_state());
                if state == PeerState::Closed {
                    // Only passed on when the channels are finished too.
                    inner.shut_down();
                } else if inner.state.replace(state) != state {
                    inner.handler.on_state(state);
                }
            })
        };
        self.rtc
            .set_onicecandidate(Some(on_candidate.as_ref().unchecked_ref()));
        self.rtc
            .set_onconnectionstatechange(Some(on_state.as_ref().unchecked_ref()));
        *self.callbacks.borrow_mut() = Some(Callbacks {
            _on_candidate: on_candidate,
            _on_state: on_state,
        });
    }

    async fn set_remote(&self, description: &SessionDescription) -> Result<()> {
        let description = convert::description(description);
        self.step(self.rtc.set_remote_description(&description))
            .await?;
        let early = self.negotiation.borrow_mut().remote_set();
        for candidate in early {
            // One bad candidate does not stop the others from working.
            let _ = self.add_candidate(&candidate).await;
        }
        Ok(())
    }

    async fn add_candidate(&self, candidate: &IceCandidate) -> Result<()> {
        // Not every browser takes the empty candidate, but every one takes none.
        let init = (!candidate.is_end_of_candidates()).then(|| convert::candidate(candidate));
        self.step(
            self.rtc
                .add_ice_candidate_with_opt_rtc_ice_candidate_init(init.as_ref()),
        )
        .await?;
        Ok(())
    }

    /// Use a new offer or answer as our own, and return its SDP.
    async fn set_local(&self, created: Promise) -> Result<String> {
        let description: RtcSessionDescriptionInit = self.step(created).await?.unchecked_into();
        self.step(self.rtc.set_local_description(&description))
            .await?;
        description
            .get_sdp()
            .ok_or_else(|| Error::Backend("the browser made a description without SDP".into()))
    }

    async fn answer(&self, offer: &SessionDescription) -> Result<SessionDescription> {
        self.set_remote(offer).await?;
        let sdp = self.set_local(self.rtc.create_answer()).await?;
        Ok(SessionDescription::answer(sdp))
    }

    /// Wait for a promise of the connection. A browser never settles those once the
    /// connection is closed.
    async fn step(&self, promise: Promise) -> Result<JsValue> {
        let either = Array::of2(&promise, &self.finished.promise);
        let result = wait(Promise::race(&either)).await;
        if self.closing.get() {
            return Err(Error::Closed);
        }
        result
    }
}

/// A connection to one remote peer. See [`PeerConnection`].
pub struct Peer {
    inner: Rc<Inner>,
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
        let rtc = RtcPeerConnection::new_with_configuration(&convert::peer_config(config))
            .map_err(js_error)?;
        let inner = Rc::new(Inner {
            rtc,
            handler: Rc::new(handler),
            negotiation: RefCell::new(Negotiation::new()),
            state: Cell::new(PeerState::New),
            channels: RefCell::new(Vec::new()),
            callbacks: RefCell::new(None),
            closing: Cell::new(false),
            finished: Signal::new(),
        });
        inner.listen();
        Ok(Self { inner })
    }

    async fn open_channel(
        &self,
        config: &ChannelConfig,
        handler: impl ChannelHandler,
    ) -> Result<Channel> {
        self.inner.negotiation.borrow_mut().add_channel(config)?;
        let rtc = self.inner.rtc.create_data_channel_with_data_channel_dict(
            config.label,
            &convert::channel_config(config),
        );
        let attached = Attached::new(*config, &rtc, handler);
        let channel = attached.channel();
        self.inner.channels.borrow_mut().push(attached);
        Ok(channel)
    }

    async fn create_offer(&self) -> Result<SessionDescription> {
        let inner = &self.inner;
        inner.negotiation.borrow_mut().begin_offer()?;
        let sdp = inner.set_local(inner.rtc.create_offer()).await;
        let mut negotiation = inner.negotiation.borrow_mut();
        match &sdp {
            Ok(sdp) => negotiation.offer_created(sdp),
            Err(_) => negotiation.offer_failed(),
        }
        sdp.map(SessionDescription::offer)
    }

    async fn accept_offer(&self, offer: SessionDescription) -> Result<SessionDescription> {
        if offer.kind != SdpKind::Offer {
            return Err(Error::InvalidState("expected an offer, not an answer"));
        }
        let inner = &self.inner;
        inner.negotiation.borrow_mut().begin_accept(&offer.sdp)?;
        let answer = inner.answer(&offer).await;
        let mut negotiation = inner.negotiation.borrow_mut();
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
        let inner = &self.inner;
        inner.negotiation.borrow_mut().begin_answer(&answer.sdp)?;
        let accepted = inner.set_remote(&answer).await;
        let mut negotiation = inner.negotiation.borrow_mut();
        match accepted {
            Ok(()) => negotiation.answer_accepted(),
            Err(_) => negotiation.answer_failed(),
        }
        accepted
    }

    async fn add_ice_candidate(&self, candidate: IceCandidate) -> Result<()> {
        let ready = self.inner.negotiation.borrow_mut().candidate(candidate)?;
        match ready {
            Some(candidate) => self.inner.add_candidate(&candidate).await,
            None => Ok(()),
        }
    }

    fn fingerprints(&self) -> Result<Fingerprints> {
        self.inner.negotiation.borrow().fingerprints()
    }

    fn state(&self) -> PeerState {
        self.inner.state.get()
    }

    async fn close(&self) {
        self.inner.shut_down();
        let _ = wait(self.inner.finished.promise.clone()).await;
    }
}
