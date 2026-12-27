//! Runs a `mesh::Mesh` in the background and talks to the app through channels.
//!
//! The same loop runs natively (on a Tokio thread, `transport-native`) and in the browser
//! (on the page's event loop, `transport-web`). The app never blocks: it sends commands and
//! drains events once a frame.

use std::collections::{BTreeSet, VecDeque};
use std::future::Future;

use ed25519_dalek::{Signer as _, SigningKey, VerifyingKey};
use futures_channel::mpsc::{TryRecvError, UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::future::{Either, select};
use mesh::transport::{IceServer, PeerSession, RtcConfig, Transport};
use mesh::{Clock, Event, Mesh, MeshConfig, PeerId, SignatureError, Signer, Verifier};

/// From the app to the mesh.
pub enum Cmd {
    Send(PeerId, Vec<u8>),
    Leave,
}

/// From the mesh to the app.
#[derive(Debug)]
pub enum NetEvent {
    Joined(Vec<PeerId>),
    Up(PeerId),
    Down(PeerId),
    Payload(PeerId, Vec<u8>),
    Failed(String),
    Closed,
}

/// The app's end of a running mesh.
pub struct NetHandle {
    pub me: PeerId,
    cmd: UnboundedSender<Cmd>,
    events: UnboundedReceiver<NetEvent>,
}

impl NetHandle {
    pub fn send(&self, to: PeerId, bytes: Vec<u8>) {
        let _ = self.cmd.unbounded_send(Cmd::Send(to, bytes));
    }

    pub fn leave(&self) {
        let _ = self.cmd.unbounded_send(Cmd::Leave);
    }

    /// Events since the last call.
    pub fn drain(&mut self) -> Vec<NetEvent> {
        let mut out = Vec::new();
        while let Ok(e) = self.events.try_recv() {
            out.push(e);
        }
        out
    }
}

/// Public STUN servers for finding each player's address. No TURN: players behind strict
/// NATs may not connect directly (the mesh can still relay through a third player).
pub fn rtc_config() -> RtcConfig {
    let stun = IceServer::stun([
        "stun:stun.l.google.com:19302",
        "stun:stun.cloudflare.com:3478",
    ])
    .expect("valid STUN URLs");
    RtcConfig::new([stun]).expect("one STUN server")
}

/// Who this player is in a room: a key made for each visit. Its public half is the peer id.
#[derive(Clone)]
pub struct Identity(SigningKey);

impl Identity {
    pub fn new() -> Self {
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).expect("the system has random numbers");
        Self(SigningKey::from_bytes(&seed))
    }

    pub fn id(&self) -> PeerId {
        PeerId::from(self.0.verifying_key().to_bytes())
    }
}

impl Signer for Identity {
    fn peer_id(&self) -> PeerId {
        self.id()
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, SignatureError> {
        Ok(self.0.sign(message).to_bytes().to_vec())
    }
}

/// Checks that a message comes from the peer whose id is on it.
pub struct ByPeerId;

impl Verifier for ByPeerId {
    fn verify(&self, signer: PeerId, message: &[u8], signature: &[u8]) -> Result<bool, SignatureError> {
        let key = <[u8; 32]>::try_from(signer.to_vec()).ok().and_then(|k| VerifyingKey::from_bytes(&k).ok());
        let signature = ed25519_dalek::Signature::from_slice(signature).ok();
        Ok(key.zip(signature).is_some_and(|(k, s)| k.verify_strict(message, &s).is_ok()))
    }
}

/// Make the channels for a mesh run; returns the app's handle and the loop to run.
pub fn prepare<T, C>(
    transport: T,
    clock: C,
    signaling_url: String,
    room: String,
) -> (NetHandle, impl Future<Output = ()>)
where
    T: Transport + 'static,
    C: Clock + Clone + 'static,
    T::Signaling: 'static,
    T::Session: 'static,
    <T::Session as PeerSession>::Channel: 'static,
{
    let identity = Identity::new();
    let me = identity.id();
    let (cmd_tx, cmd_rx) = unbounded();
    let (ev_tx, ev_rx) = unbounded();
    let config = MeshConfig {
        signaling_url,
        room_id: room,
        peer_id: me,
        public_key: me,
        rtc: rtc_config(),
    };
    let handle = NetHandle {
        me,
        cmd: cmd_tx,
        events: ev_rx,
    };
    (handle, run(transport, clock, config, identity, cmd_rx, ev_tx))
}

async fn run<T, C>(
    transport: T,
    clock: C,
    config: MeshConfig,
    identity: Identity,
    mut cmds: UnboundedReceiver<Cmd>,
    events: UnboundedSender<NetEvent>,
) where
    T: Transport,
    C: Clock + Clone + 'static,
    T::Signaling: 'static,
    T::Session: 'static,
    <T::Session as PeerSession>::Channel: 'static,
{
    let emit = |e: NetEvent| {
        let _ = events.unbounded_send(e);
    };
    let mut mesh: Mesh<T, C> = match Mesh::join(transport, clock.clone(), config, identity, ByPeerId).await {
        Ok(mesh) => mesh,
        Err(e) => {
            emit(NetEvent::Failed(format!("could not join: {e}")));
            emit(NetEvent::Closed);
            return;
        }
    };
    // Messages for peers that are not reachable yet.
    let mut waiting: VecDeque<(PeerId, Vec<u8>)> = VecDeque::new();
    let mut stalled_since: Option<u64> = None;
    loop {
        loop {
            match cmds.try_recv() {
                Ok(Cmd::Send(to, bytes)) => waiting.push_back((to, bytes)),
                Ok(Cmd::Leave) | Err(TryRecvError::Closed) => {
                    // The last words, and a moment for them to go.
                    for (to, bytes) in waiting.drain(..) {
                        if mesh.status(to).is_some_and(|s| s.can_send()) {
                            let _ = mesh.send(to, &bytes).await;
                        }
                    }
                    clock.sleep_until(clock.now_ms() + 150).await;
                    let _ = mesh.leave().await;
                    emit(NetEvent::Closed);
                    return;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        // Send in order to each. Who is not reachable yet does not keep the others waiting.
        let mut held: VecDeque<(PeerId, Vec<u8>)> = VecDeque::new();
        let mut away: BTreeSet<PeerId> = BTreeSet::new();
        while let Some((to, bytes)) = waiting.pop_front() {
            if away.contains(&to) || !mesh.status(to).is_some_and(|s| s.can_send()) {
                let since = *stalled_since.get_or_insert(clock.now_ms());
                if clock.now_ms().saturating_sub(since) > 5_000 {
                    log::warn!("net: message(s) waiting for {to:?}, status {:?}", mesh.status(to));
                    stalled_since = Some(clock.now_ms());
                }
                away.insert(to);
                held.push_back((to, bytes));
                continue;
            }
            log::debug!("net: sending {} bytes to {to:?}", bytes.len());
            if let Err(e) = mesh.send(to, &bytes).await {
                emit(NetEvent::Failed(format!("send failed: {e}")));
            }
        }
        if away.is_empty() {
            stalled_since = None;
        }
        waiting = held;
        // Drive the mesh for a short while, then look at commands again.
        let deadline = clock.now_ms() + 25;
        let next = std::pin::pin!(mesh.next_event());
        let nap = std::pin::pin!(clock.sleep_until(deadline));
        match select(next, nap).await {
            Either::Left((Ok(event), _)) => {
                if !matches!(event, Event::Payload { .. }) {
                    log::debug!("net: mesh {event:?}");
                }
                match event {
                    Event::Joined { peers } => emit(NetEvent::Joined(peers)),
                    Event::PeerDirect(p) | Event::PeerRelayed(p) => emit(NetEvent::Up(p)),
                    Event::PeerUnreachable(p) => {
                        // They are told all of it anew if they come back.
                        waiting.retain(|(to, _)| *to != p);
                        emit(NetEvent::Down(p));
                    }
                    Event::Payload { from, bytes } => emit(NetEvent::Payload(from, bytes)),
                    Event::JoinRejected(r) => emit(NetEvent::Failed(format!("rejected: {r:?}"))),
                    Event::SignalingClosed => {}
                    _ => {} // net-v2 topology events: not used by the viewer yet
                }
            }
            Either::Left((Err(e), _)) => {
                emit(NetEvent::Failed(format!("mesh stopped: {e}")));
                emit(NetEvent::Closed);
                return;
            }
            Either::Right(_) => {}
        }
    }
}

/// Without the `net` feature the viewer builds no transport (most of the dependency tree):
/// joining reports that and closes.
#[cfg(not(feature = "net"))]
pub fn start(_signaling_url: String, _room: String) -> NetHandle {
    let (cmd, _cmds) = unbounded();
    let (tx, events) = unbounded();
    let _ = tx.unbounded_send(NetEvent::Failed("built without networking (feature \"net\")".into()));
    let _ = tx.unbounded_send(NetEvent::Closed);
    NetHandle { me: Identity::new().id(), cmd, events }
}

/// Start a mesh natively on its own thread.
#[cfg(all(feature = "net", not(target_arch = "wasm32")))]
pub fn start(signaling_url: String, room: String) -> NetHandle {
    let (tx, rx) = std::sync::mpsc::channel();
    // The mesh's futures are not `Send`, so build and run them on the thread itself.
    std::thread::spawn(move || {
        let (handle, fut) = prepare(
            transport_native::NativeTransport,
            mesh::StdClock::new(),
            signaling_url,
            room,
        );
        let _ = tx.send(handle);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(fut);
    });
    rx.recv().expect("mesh thread started")
}

/// Start a mesh in the browser on the page's event loop.
#[cfg(all(feature = "net", target_arch = "wasm32"))]
pub fn start(signaling_url: String, room: String) -> NetHandle {
    let (handle, fut) = prepare(transport_web::WebTransport, WebClock, signaling_url, room);
    wasm_bindgen_futures::spawn_local(fut);
    handle
}

/// A clock on the browser's timers.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy)]
pub struct WebClock;

#[cfg(target_arch = "wasm32")]
impl Clock for WebClock {
    fn now_ms(&self) -> u64 {
        js_sys::Date::now() as u64
    }

    fn sleep_until(&self, deadline_ms: u64) -> impl Future<Output = ()> {
        let wait = deadline_ms
            .saturating_sub(self.now_ms())
            .min(i32::MAX as u64) as i32;
        let promise = js_sys::Promise::new(&mut |resolve, _| {
            if let Some(w) = web_sys::window() {
                let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, wait);
            }
        });
        async move {
            let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
        }
    }
}
