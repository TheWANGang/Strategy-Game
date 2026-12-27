//! Scenarios every backend must pass, between two peers in one process.
//!
//! `native.rs` and `web.rs` run each of them.

#![allow(dead_code)] // each test file uses its own part
#![allow(clippy::unwrap_used)]

use std::fmt::Debug;
use std::sync::{Arc, Mutex, OnceLock};

use bytes::Bytes;
use transport_rtc::{
    Channel, ChannelConfig, ChannelHandler, DataChannel, Error, IceCandidate, MAX_CHANNEL_ID,
    MAX_MESSAGE_BYTES, Peer, PeerConfig, PeerConnection, PeerHandler, PeerState, Reliability,
    SessionDescription,
};

pub const TURNS: ChannelConfig = ChannelConfig::reliable(1, "turns");
pub const CHAT: ChannelConfig =
    ChannelConfig::unordered(5, "chat", Reliability::MaxLifetimeMs(500));
pub const CURSORS: ChannelConfig =
    ChannelConfig::unordered(2, "cursors", Reliability::MaxRetransmits(0));

#[cfg(not(target_arch = "wasm32"))]
pub async fn sleep_ms(ms: u32) {
    tokio::time::sleep(std::time::Duration::from_millis(u64::from(ms))).await;
}

#[cfg(target_arch = "wasm32")]
pub async fn sleep_ms(ms: u32) {
    use wasm_bindgen::JsCast;
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let set_timeout: js_sys::Function =
            js_sys::Reflect::get(&js_sys::global(), &"setTimeout".into())
                .unwrap()
                .unchecked_into();
        set_timeout
            .call2(&js_sys::global(), &resolve, &ms.into())
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

/// Wait until `done`, or fail after 15 seconds.
pub async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..1500 {
        if done() {
            return;
        }
        sleep_ms(10).await;
    }
    panic!("timed out waiting for: {what}");
}

/// Fail a scenario that hangs, which would otherwise show nothing at all.
#[cfg(not(target_arch = "wasm32"))]
pub async fn limited(scenario: impl Future<Output = ()>) {
    tokio::time::timeout(std::time::Duration::from_mins(1), scenario)
        .await
        .expect("the scenario hung");
}

/// The browser test runner has a time limit of its own.
#[cfg(target_arch = "wasm32")]
pub async fn limited(scenario: impl Future<Output = ()>) {
    scenario.await;
}

/// A list handlers add to and tests read.
#[derive(Debug)]
pub struct Log<T>(Arc<Mutex<Vec<T>>>);

impl<T> Clone for Log<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: Clone + PartialEq + Debug> Log<T> {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Vec::new())))
    }

    pub fn push(&self, item: T) {
        self.0.lock().unwrap().push(item);
    }

    pub fn all(&self) -> Vec<T> {
        self.0.lock().unwrap().clone()
    }

    pub fn count(&self, item: &T) -> usize {
        self.0.lock().unwrap().iter().filter(|i| *i == item).count()
    }

    pub fn has(&self, item: &T) -> bool {
        self.count(item) > 0
    }

    pub fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PeerEvent {
    Candidate(IceCandidate),
    State(PeerState),
}

impl PeerHandler for Log<PeerEvent> {
    fn on_ice_candidate(&self, candidate: IceCandidate) {
        self.push(PeerEvent::Candidate(candidate));
    }

    fn on_state(&self, state: PeerState) {
        self.push(PeerEvent::State(state));
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChannelEvent {
    Open,
    Message(Bytes),
    Writable,
    Error(Error),
    Close,
}

impl ChannelHandler for Log<ChannelEvent> {
    fn on_open(&self) {
        self.push(ChannelEvent::Open);
    }

    fn on_message(&self, message: Bytes) {
        self.push(ChannelEvent::Message(message));
    }

    fn on_writable(&self) {
        self.push(ChannelEvent::Writable);
    }

    fn on_error(&self, error: Error) {
        self.push(ChannelEvent::Error(error));
    }

    fn on_close(&self) {
        self.push(ChannelEvent::Close);
    }
}

/// A peer and what its handler saw.
pub struct Side {
    pub peer: Peer,
    pub events: Log<PeerEvent>,
    passed_on: usize,
}

impl Side {
    pub async fn new() -> Self {
        let events = Log::new();
        let peer = Peer::connect(&PeerConfig::default(), events.clone())
            .await
            .unwrap();
        Self {
            peer,
            events,
            passed_on: 0,
        }
    }

    pub async fn open(&self, config: ChannelConfig) -> (Channel, Log<ChannelEvent>) {
        let log = Log::new();
        let channel = self.peer.open_channel(&config, log.clone()).await.unwrap();
        (channel, log)
    }

    /// Candidates not yet returned by this.
    fn new_candidates(&mut self) -> Vec<IceCandidate> {
        let events = self.events.all();
        let new = events[self.passed_on..]
            .iter()
            .filter_map(|event| match event {
                PeerEvent::Candidate(candidate) => Some(candidate.clone()),
                PeerEvent::State(_) => None,
            })
            .collect();
        self.passed_on = events.len();
        new
    }

    fn connected(&self) -> bool {
        self.peer.state() == PeerState::Connected
    }
}

/// Pass candidates both ways until both are connected.
pub async fn trickle(a: &mut Side, b: &mut Side) {
    for _ in 0..1500 {
        for candidate in a.new_candidates() {
            b.peer.add_ice_candidate(candidate).await.unwrap();
        }
        for candidate in b.new_candidates() {
            a.peer.add_ice_candidate(candidate).await.unwrap();
        }
        if a.connected() && b.connected() {
            return;
        }
        sleep_ms(10).await;
    }
    panic!(
        "not connected: {:?} and {:?}",
        a.events.all(),
        b.events.all()
    );
}

pub async fn connect(a: &mut Side, b: &mut Side) {
    let offer = a.peer.create_offer().await.unwrap();
    let answer = b.peer.accept_offer(offer).await.unwrap();
    a.peer.accept_answer(answer).await.unwrap();
    trickle(a, b).await;
}

/// Two connected peers with one channel open.
pub struct Pair {
    pub a: Side,
    pub b: Side,
    pub a_channel: Channel,
    pub b_channel: Channel,
    pub a_log: Log<ChannelEvent>,
    pub b_log: Log<ChannelEvent>,
}

impl Pair {
    pub async fn new() -> Self {
        let (mut a, mut b) = (Side::new().await, Side::new().await);
        let (a_channel, a_log) = a.open(TURNS).await;
        let (b_channel, b_log) = b.open(TURNS).await;
        connect(&mut a, &mut b).await;
        until("the channel to open", || {
            a_channel.is_open() && b_channel.is_open()
        })
        .await;
        Self {
            a,
            b,
            a_channel,
            b_channel,
            a_log,
            b_log,
        }
    }
}

fn message(text: &'static str) -> ChannelEvent {
    ChannelEvent::Message(Bytes::from_static(text.as_bytes()))
}

/// Let calls that should not happen happen.
async fn settle() {
    sleep_ms(300).await;
}

pub async fn each_channel_reaches_its_own_handler() {
    let (mut a, mut b) = (Side::new().await, Side::new().await);
    let mut channels = Vec::new();
    // The order they are opened in does not matter, only the ids.
    for config in [TURNS, CHAT, CURSORS] {
        channels.push((a.open(config).await, None));
    }
    for config in [CURSORS, TURNS, CHAT] {
        let opened = b.open(config).await;
        let slot = channels
            .iter_mut()
            .find(|((channel, _), _)| channel.config().id == config.id)
            .unwrap();
        slot.1 = Some(opened);
    }
    connect(&mut a, &mut b).await;
    for ((a_channel, a_log), b_side) in &channels {
        let (b_channel, b_log) = b_side.as_ref().unwrap();
        until("both ends to open", || {
            a_channel.is_open() && b_channel.is_open()
        })
        .await;
        let label = a_channel.config().label;
        a_channel
            .send(Bytes::from_static(label.as_bytes()))
            .unwrap();
        b_channel.send(Bytes::from_static(b"reply")).unwrap();
        until("both messages", || a_log.len() == 2 && b_log.len() == 2).await;
    }
    settle().await;
    for ((a_channel, a_log), b_side) in &channels {
        let label = a_channel.config().label;
        assert_eq!(a_log.all(), [ChannelEvent::Open, message("reply")]);
        assert_eq!(
            b_side.as_ref().unwrap().1.all(),
            [ChannelEvent::Open, message(label)]
        );
    }
    let states: Vec<_> = a
        .events
        .all()
        .into_iter()
        .filter(|event| matches!(event, PeerEvent::State(_)))
        .collect();
    assert_eq!(
        states,
        [
            PeerEvent::State(PeerState::Connecting),
            PeerEvent::State(PeerState::Connected)
        ]
    );
}

pub async fn a_reliable_channel_keeps_order() {
    let pair = Pair::new().await;
    for n in 0..2000_u32 {
        pair.a_channel
            .send(Bytes::copy_from_slice(&n.to_be_bytes()))
            .unwrap();
    }
    until("all messages", || pair.b_log.len() >= 2001).await;
    let expected: Vec<_> = std::iter::once(ChannelEvent::Open)
        .chain(
            (0..2000_u32).map(|n| ChannelEvent::Message(Bytes::copy_from_slice(&n.to_be_bytes()))),
        )
        .collect();
    assert_eq!(pair.b_log.all(), expected);
}

pub async fn message_size_is_limited() {
    let pair = Pair::new().await;
    let largest = Bytes::from(vec![7; MAX_MESSAGE_BYTES]);
    let too_large = Bytes::from(vec![7; MAX_MESSAGE_BYTES + 1]);
    assert_eq!(
        pair.a_channel.send(too_large),
        Err(Error::MessageTooLarge {
            size: MAX_MESSAGE_BYTES + 1
        })
    );
    pair.a_channel.send(largest.clone()).unwrap();
    pair.b_channel.send(Bytes::new()).unwrap();
    until("the largest message", || {
        pair.b_log.has(&ChannelEvent::Message(largest.clone()))
    })
    .await;
    until("the empty message", || {
        pair.a_log.has(&ChannelEvent::Message(Bytes::new()))
    })
    .await;
}

pub async fn a_full_buffer_drains() {
    let pair = Pair::new().await;
    let chunk = Bytes::from(vec![1; MAX_MESSAGE_BYTES]);
    for _ in 0..2 {
        let writable = pair.a_log.count(&ChannelEvent::Writable);
        let received = pair.b_log.len();
        let mut sent = 0;
        let refused = loop {
            match pair.a_channel.send(chunk.clone()) {
                Ok(()) => sent += 1,
                Err(error) => break error,
            }
            assert!(sent < 1000, "the buffer never filled");
        };
        assert_eq!(refused, Error::BufferFull);
        assert!(pair.a_channel.buffered_amount() > 0);
        until("on_writable", || {
            pair.a_log.count(&ChannelEvent::Writable) == writable + 1
        })
        .await;
        pair.a_channel.send(chunk.clone()).unwrap();
        until("everything that was accepted", || {
            pair.b_log.len() == received + sent + 1
        })
        .await;
    }
}

pub async fn candidates_can_come_first() {
    let (mut a, mut b) = (Side::new().await, Side::new().await);
    a.open(TURNS).await;
    b.open(TURNS).await;
    let offer = a.peer.create_offer().await.unwrap();
    let end = PeerEvent::Candidate(IceCandidate::end_of_candidates());
    until("the last candidate", || a.events.has(&end)).await;
    assert_eq!(a.events.count(&end), 1);
    for candidate in a.new_candidates() {
        b.peer.add_ice_candidate(candidate).await.unwrap();
    }
    let answer = b.peer.accept_offer(offer).await.unwrap();
    until("the answerer's last candidate", || b.events.has(&end)).await;
    for candidate in b.new_candidates() {
        a.peer.add_ice_candidate(candidate).await.unwrap();
    }
    a.peer.accept_answer(answer).await.unwrap();
    trickle(&mut a, &mut b).await;
}

fn invalid_state<T: Debug>(result: &Result<T, Error>) {
    assert!(matches!(result, Err(Error::InvalidState(_))), "{result:?}");
}

fn invalid_config<T: Debug>(result: &Result<T, Error>) {
    assert!(matches!(result, Err(Error::InvalidConfig(_))), "{result:?}");
}

pub async fn calls_out_of_turn_are_refused() {
    let (a, b) = (Side::new().await, Side::new().await);
    let log = Log::<ChannelEvent>::new();

    invalid_state(&a.peer.create_offer().await);
    invalid_state(&a.peer.accept_offer(SessionDescription::offer("")).await);
    invalid_state(&a.peer.accept_answer(SessionDescription::answer("")).await);

    let (channel, _) = a.open(TURNS).await;
    b.open(TURNS).await;
    invalid_config(&a.peer.open_channel(&TURNS, log.clone()).await);
    let over = ChannelConfig::reliable(MAX_CHANNEL_ID + 1, "over");
    invalid_config(&a.peer.open_channel(&over, log.clone()).await);
    a.open(ChannelConfig::reliable(MAX_CHANNEL_ID, "last"))
        .await;
    b.open(ChannelConfig::reliable(MAX_CHANNEL_ID, "last"))
        .await;
    invalid_state(&channel.send(Bytes::from_static(b"early")));

    invalid_state(&a.peer.fingerprints());

    // A bad offer leaves the peer able to take a good one.
    let bad = b.peer.accept_offer(SessionDescription::offer("nonsense"));
    assert!(bad.await.is_err());

    let offer = a.peer.create_offer().await.unwrap();
    invalid_state(&a.peer.fingerprints());
    invalid_state(&a.peer.create_offer().await);
    invalid_state(&a.peer.accept_offer(offer.clone()).await);
    invalid_state(&a.peer.open_channel(&CHAT, log.clone()).await);
    invalid_state(&a.peer.accept_answer(offer.clone()).await);

    let answer = b.peer.accept_offer(offer.clone()).await.unwrap();
    invalid_state(&b.peer.accept_offer(offer).await);
    invalid_state(&b.peer.accept_answer(answer.clone()).await);
    a.peer.accept_answer(answer.clone()).await.unwrap();
    invalid_state(&a.peer.accept_answer(answer).await);

    a.peer.close().await;
    assert_eq!(a.peer.fingerprints(), Err(Error::Closed));
    assert_eq!(
        a.peer.open_channel(&CHAT, log.clone()).await.unwrap_err(),
        Error::Closed
    );
    assert_eq!(a.peer.create_offer().await, Err(Error::Closed));
    assert_eq!(
        a.peer
            .add_ice_candidate(IceCandidate::end_of_candidates())
            .await,
        Err(Error::Closed)
    );
    assert_eq!(log.all(), []);
}

pub async fn both_peers_report_the_same_fingerprints() {
    let pair = Pair::new().await;
    let a = pair.a.peer.fingerprints().unwrap();
    let b = pair.b.peer.fingerprints().unwrap();
    assert_eq!((a.local, a.remote), (b.remote, b.local));
    assert_ne!(a.local, a.remote);
    // Another connection has certificates of its own.
    let other = Pair::new().await.a.peer.fingerprints().unwrap();
    assert_ne!(a.local, other.local);
}

/// A connection must not open with a certificate other than the one reported.
pub async fn a_description_with_an_unclear_fingerprint_is_refused() {
    let (mut a, mut b) = (Side::new().await, Side::new().await);
    a.open(TURNS).await;
    b.open(TURNS).await;
    let extra = format!("a=fingerprint:sha-256 {}\r\n", ["00"; 32].join(":"));
    let unclear = |sdp: &str| [format!("{sdp}{extra}"), sdp.replace("sha-256", "sha-1")];

    let offer = a.peer.create_offer().await.unwrap();
    for sdp in unclear(&offer.sdp) {
        let refused = b.peer.accept_offer(SessionDescription::offer(sdp)).await;
        assert!(
            matches!(refused, Err(Error::InvalidDescription(_))),
            "{refused:?}"
        );
    }
    let answer = b.peer.accept_offer(offer).await.unwrap();
    for sdp in unclear(&answer.sdp) {
        let refused = a.peer.accept_answer(SessionDescription::answer(sdp)).await;
        assert!(
            matches!(refused, Err(Error::InvalidDescription(_))),
            "{refused:?}"
        );
    }
    // The right ones still work.
    a.peer.accept_answer(answer).await.unwrap();
    trickle(&mut a, &mut b).await;
}

/// The last two calls of a peer that was closed.
fn assert_closed(channel: &Log<ChannelEvent>, peer: &Log<PeerEvent>) {
    assert_eq!(channel.count(&ChannelEvent::Close), 1);
    assert_eq!(channel.all().last(), Some(&ChannelEvent::Close));
    let closed = PeerEvent::State(PeerState::Closed);
    assert_eq!(peer.count(&closed), 1);
    assert_eq!(peer.all().last(), Some(&closed));
}

pub async fn closing_a_peer_is_final() {
    let pair = Pair::new().await;
    pair.a.peer.close().await;
    // Nothing is left to wait for once `close` returns.
    assert_closed(&pair.a_log, &pair.a.events);
    assert_eq!(pair.a.peer.state(), PeerState::Closed);
    assert!(!pair.a_channel.is_open());
    assert_eq!(
        pair.a_channel.send(Bytes::from_static(b"late")),
        Err(Error::Closed)
    );
    pair.a.peer.close().await;
    until("the other side to notice", || {
        pair.b_log.has(&ChannelEvent::Close)
    })
    .await;
    assert!(!pair.b_channel.is_open());
    settle().await;
    assert_closed(&pair.a_log, &pair.a.events);
    assert_eq!(pair.b_log.count(&ChannelEvent::Close), 1);
}

pub async fn dropping_a_peer_closes_it() {
    let Pair {
        a,
        a_channel,
        a_log,
        b_log,
        b: _b,
        ..
    } = Pair::new().await;
    let Side { peer, events, .. } = a;
    drop(peer);
    until("the last call", || {
        events.has(&PeerEvent::State(PeerState::Closed))
    })
    .await;
    until("the other side to notice", || {
        b_log.has(&ChannelEvent::Close)
    })
    .await;
    settle().await;
    assert_closed(&a_log, &events);
    assert!(!a_channel.is_open());
}

pub async fn closing_ends_a_call_in_progress() {
    let side = Side::new().await;
    side.open(TURNS).await;
    {
        // Get the call going without letting it finish.
        let mut offer = std::pin::pin!(side.peer.create_offer());
        let started =
            std::future::poll_fn(|context| std::task::Poll::Ready(offer.as_mut().poll(context)));
        let started = started.await;
        side.peer.close().await;
        if started.is_pending() {
            // It may have got far enough to succeed. What matters is that it returns.
            let _ = offer.await;
        }
    }
    assert_eq!(side.peer.create_offer().await, Err(Error::Closed));
}

pub async fn an_unused_peer_closes() {
    let side = Side::new().await;
    let (_, log) = side.open(TURNS).await;
    side.peer.close().await;
    assert_closed(&log, &side.events);
    assert_eq!(log.all(), [ChannelEvent::Close]);
}

pub async fn closing_one_channel_leaves_the_others() {
    let (mut a, mut b) = (Side::new().await, Side::new().await);
    let (turns, turns_log) = a.open(TURNS).await;
    let (chat, _) = a.open(CHAT).await;
    let (early, early_log) = a.open(CURSORS).await;
    let (_, b_turns_log) = b.open(TURNS).await;
    let (_, b_chat_log) = b.open(CHAT).await;
    early.close();
    until("a channel closed before it opened", || {
        early_log.has(&ChannelEvent::Close)
    })
    .await;
    connect(&mut a, &mut b).await;
    until("the channels to open", || turns.is_open() && chat.is_open()).await;

    // What was sent before closing still arrives.
    for _ in 0..100 {
        turns.send(Bytes::from(vec![3; 10_000])).unwrap();
    }
    turns.close();
    turns.close();
    assert_eq!(turns.send(Bytes::new()), Err(Error::Closed));
    until("both ends to close", || {
        turns_log.has(&ChannelEvent::Close) && b_turns_log.has(&ChannelEvent::Close)
    })
    .await;
    assert_eq!(b_turns_log.len(), 102);

    chat.send(Bytes::from_static(b"still here")).unwrap();
    until("a message on the other channel", || {
        b_chat_log.has(&message("still here"))
    })
    .await;
    settle().await;
    assert_eq!(turns_log.all(), [ChannelEvent::Open, ChannelEvent::Close]);
    assert_eq!(b_turns_log.count(&ChannelEvent::Close), 1);
    assert_eq!(early_log.all(), [ChannelEvent::Close]);
    assert_eq!(a.peer.state(), PeerState::Connected);
}

/// Echoes messages, and drops its own peer when told to.
struct Quitter {
    log: Log<ChannelEvent>,
    channel: Arc<OnceLock<Channel>>,
    peer: Arc<Mutex<Option<Peer>>>,
}

impl ChannelHandler for Quitter {
    fn on_message(&self, message: Bytes) {
        self.log.push(ChannelEvent::Message(message.clone()));
        if message == "quit" {
            drop(self.peer.lock().unwrap().take());
        } else {
            self.channel.get().unwrap().send(message).unwrap();
        }
        // A handler is never called from inside another call.
        assert!(!self.log.has(&ChannelEvent::Close));
    }

    fn on_close(&self) {
        self.log.push(ChannelEvent::Close);
    }
}

#[allow(clippy::arc_with_non_send_sync)] // on wasm32
pub async fn a_handler_can_use_its_own_peer() {
    let (mut a, mut b) = (Side::new().await, Side::new().await);
    let (a_channel, a_log) = a.open(TURNS).await;
    let log = Log::new();
    let (own_channel, own_peer) = (Arc::new(OnceLock::new()), Arc::new(Mutex::new(None)));
    let quitter = Quitter {
        log: log.clone(),
        channel: Arc::clone(&own_channel),
        peer: Arc::clone(&own_peer),
    };
    let channel = b.peer.open_channel(&TURNS, quitter).await.unwrap();
    own_channel.set(channel).unwrap();
    connect(&mut a, &mut b).await;
    let Side { peer, events, .. } = b;
    *own_peer.lock().unwrap() = Some(peer);
    until("the channel to open", || a_channel.is_open()).await;

    a_channel.send(Bytes::from_static(b"hello")).unwrap();
    until("the echo", || a_log.has(&message("hello"))).await;
    a_channel.send(Bytes::from_static(b"quit")).unwrap();
    until("the peer to close", || {
        events.has(&PeerEvent::State(PeerState::Closed))
    })
    .await;
    settle().await;
    assert_eq!(
        log.all(),
        [message("hello"), message("quit"), ChannelEvent::Close]
    );
    assert_closed(&log, &events);
}

/// Make a test for each scenario, with the backend's own test attribute.
#[allow(unused_macros)]
macro_rules! scenarios {
    (#[$attribute:meta] : $($name:ident)*) => {
        $(#[$attribute] async fn $name() { common::limited(common::$name()).await; })*
    };
}
#[allow(unused_imports)]
pub(crate) use scenarios;

/// Every scenario, so that no backend leaves one out.
#[allow(unused_macros)]
macro_rules! all_scenarios {
    (#[$attribute:meta]) => {
        common::scenarios! {
            #[$attribute] :
            each_channel_reaches_its_own_handler
            a_reliable_channel_keeps_order
            message_size_is_limited
            a_full_buffer_drains
            candidates_can_come_first
            calls_out_of_turn_are_refused
            both_peers_report_the_same_fingerprints
            a_description_with_an_unclear_fingerprint_is_refused
            closing_a_peer_is_final
            dropping_a_peer_closes_it
            closing_ends_a_call_in_progress
            an_unused_peer_closes
            closing_one_channel_leaves_the_others
            a_handler_can_use_its_own_peer
        }
    };
}
#[allow(unused_imports)]
pub(crate) use all_scenarios;
