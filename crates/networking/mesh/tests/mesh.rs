//! Mesh behavior against an in-memory transport.
#![allow(clippy::needless_pass_by_value)] // test fakes take owned values the way the real channels do

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use std::time::Duration;
use tokio::sync::Mutex as AsyncMutex;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures_util::StreamExt;
use mesh::{Clock, Event, Mesh, MeshConfig, PeerId, PeerStatus};
use prost::Message;
use protocol::PROTOCOL_VERSION;
use protocol::v1::{
    AdvertiseOk, AdvertiseReject, AdvertiseRejectReason, Envelope, PeerInfo, PeerList, envelope,
};
use transport::{
    DtlsFingerprint, HandshakeMessage, HandshakePort, IceConnectionState, IceServer,
    MessageChannel, PeerSession, Result as TransportResult, RtcConfig, SessionDescription,
    SignalingMessage, SignalingSocket, Transport,
};

#[derive(Clone)]
struct Fabric {
    inner: Arc<Mutex<FabricInner>>,
}

struct FabricInner {
    next_session: u64,
    rooms: HashMap<String, Room>,
    sessions: HashMap<u64, SessionState>,
    blocked: BTreeSet<(PeerId, PeerId)>,
    reject: Option<AdvertiseRejectReason>,
    signaling_up: bool,
}

struct Room {
    members: BTreeMap<PeerId, UnboundedSender<Vec<u8>>>,
}

struct SessionState {
    fingerprint: String,
    inbox: UnboundedSender<Option<Vec<u8>>>,
    pair: Option<u64>,
}

#[derive(Clone)]
struct FakeTransport {
    fabric: Fabric,
}

struct FakeSignaling {
    fabric: Fabric,
    tx: UnboundedSender<Vec<u8>>,
    rx: AsyncMutex<UnboundedReceiver<Vec<u8>>>,
    peer: Mutex<Option<PeerId>>,
    room: Mutex<Option<String>>,
}

struct FakeSession {
    fabric: Fabric,
    id: u64,
    fingerprint: String,
    inbox: Mutex<Option<UnboundedReceiver<Option<Vec<u8>>>>>,
    remote_fingerprint: Mutex<Option<String>>,
}

struct FakeChannel {
    fabric: Fabric,
    remote: u64,
    inbox: AsyncMutex<UnboundedReceiver<Option<Vec<u8>>>>,
}

impl Fabric {
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(FabricInner {
                next_session: 1,
                rooms: HashMap::new(),
                sessions: HashMap::new(),
                blocked: BTreeSet::new(),
                reject: None,
                signaling_up: true,
            })),
        }
    }

    fn transport(&self) -> FakeTransport {
        FakeTransport {
            fabric: self.clone(),
        }
    }

    fn block_pair(&self, a: PeerId, b: PeerId) {
        self.inner
            .lock()
            .expect("fabric")
            .blocked
            .insert(ordered(a, b));
    }

    fn reject_joins(&self, reason: AdvertiseRejectReason) {
        self.inner.lock().expect("fabric").reject = Some(reason);
    }

    fn drop_signaling(&self) {
        self.inner.lock().expect("fabric").signaling_up = false;
    }

    fn unblock_pair(&self, a: PeerId, b: PeerId) {
        self.inner
            .lock()
            .expect("fabric")
            .blocked
            .remove(&ordered(a, b));
    }

    fn advertise(&self, peer: PeerId, room_id: &str, tx: UnboundedSender<Vec<u8>>) {
        let mut inner = self.inner.lock().expect("fabric");
        if let Some(reason) = inner.reject {
            let reject = server_envelope(envelope::Body::AdvertiseReject(AdvertiseReject {
                reason: reason as i32,
            }));
            let _ = tx.unbounded_send(reject);
            return;
        }
        let room = inner
            .rooms
            .entry(room_id.to_owned())
            .or_insert_with(|| Room {
                members: BTreeMap::new(),
            });
        let first = !room.members.contains_key(&peer);
        room.members.insert(peer, tx.clone());
        if first {
            let ok = server_envelope(envelope::Body::AdvertiseOk(AdvertiseOk {
                room_id: room_id.to_owned(),
            }));
            let _ = tx.unbounded_send(ok);
        }
    }

    fn list_peers(&self, peer: PeerId, room_id: &str, tx: UnboundedSender<Vec<u8>>) {
        let inner = self.inner.lock().expect("fabric");
        let peers: Vec<PeerInfo> = inner
            .rooms
            .get(room_id)
            .map(|room| {
                room.members
                    .keys()
                    .copied()
                    .filter(|id| *id != peer)
                    .map(|id| PeerInfo {
                        peer_id: id.to_vec(),
                        public_key: id.to_vec(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let list = server_envelope(envelope::Body::PeerList(PeerList { peers }));
        let _ = tx.unbounded_send(list);
    }

    fn leave(&self, peer: PeerId, room_id: &str) {
        let mut inner = self.inner.lock().expect("fabric");
        if let Some(room) = inner.rooms.get_mut(room_id) {
            room.members.remove(&peer);
        }
    }

    fn forward_signal(&self, from: PeerId, to: PeerId, envelope: Envelope) {
        let inner = self.inner.lock().expect("fabric");
        if inner.blocked.contains(&ordered(from, to)) {
            return;
        }
        for room in inner.rooms.values() {
            if let Some(tx) = room.members.get(&to) {
                let _ = tx.unbounded_send(envelope.encode_to_vec());
            }
        }
    }

    fn pair(&self, local: u64, remote: u64) -> TransportResult<()> {
        let mut inner = self.fabric_pair_guard()?;
        let remote_fp = inner
            .sessions
            .get(&remote)
            .map(|session| session.fingerprint.clone())
            .ok_or_else(|| transport::Error::Backend("missing remote session".into()))?;
        if let Some(session) = inner.sessions.get_mut(&local) {
            session.pair = Some(remote);
        }
        if let Some(session) = inner.sessions.get_mut(&remote) {
            session.pair = Some(local);
        }
        let _ = remote_fp;
        Ok(())
    }

    fn fabric_pair_guard(&self) -> TransportResult<std::sync::MutexGuard<'_, FabricInner>> {
        self.inner
            .lock()
            .map_err(|_| transport::Error::Backend("fabric poisoned".into()))
    }
}

fn ordered(a: PeerId, b: PeerId) -> (PeerId, PeerId) {
    if a < b { (a, b) } else { (b, a) }
}

fn peer(byte: u8) -> PeerId {
    PeerId::from([byte; 32])
}

fn config(id: PeerId) -> MeshConfig {
    MeshConfig {
        signaling_url: "ws://mesh.test".into(),
        room_id: "table".into(),
        peer_id: id,
        public_key: id,
        rtc: RtcConfig::new([IceServer::stun(["stun:127.0.0.1:9"]).expect("stun")]).expect("rtc"),
    }
}

fn server_envelope(body: envelope::Body) -> Vec<u8> {
    Envelope {
        version: PROTOCOL_VERSION,
        from: Vec::new(),
        to: Vec::new(),
        msg_id: 1,
        body: Some(body),
    }
    .encode_to_vec()
}

impl Transport for FakeTransport {
    type Signaling = FakeSignaling;
    type Session = FakeSession;

    async fn connect_signaling(&self, _url: &str) -> TransportResult<Self::Signaling> {
        let (tx, rx) = futures_channel::mpsc::unbounded();
        Ok(FakeSignaling {
            fabric: self.fabric.clone(),
            tx,
            rx: AsyncMutex::new(rx),
            peer: Mutex::new(None),
            room: Mutex::new(None),
        })
    }

    async fn open_session(&self, _config: &RtcConfig) -> TransportResult<Self::Session> {
        let (tx, rx) = futures_channel::mpsc::unbounded();
        let mut inner = self
            .fabric
            .inner
            .lock()
            .map_err(|_| transport::Error::Backend("fabric poisoned".into()))?;
        let id = inner.next_session;
        inner.next_session += 1;
        let fingerprint = format!("sha-256 {id:02x}");
        inner.sessions.insert(
            id,
            SessionState {
                fingerprint: fingerprint.clone(),
                inbox: tx,
                pair: None,
            },
        );
        Ok(FakeSession {
            fabric: self.fabric.clone(),
            id,
            fingerprint,
            inbox: Mutex::new(Some(rx)),
            remote_fingerprint: Mutex::new(None),
        })
    }
}

impl SignalingSocket for FakeSignaling {
    async fn send(&self, bytes: &[u8]) -> TransportResult<()> {
        let envelope =
            Envelope::decode(bytes).map_err(|err| transport::Error::Backend(err.to_string()))?;
        match envelope.body.clone() {
            Some(envelope::Body::Advertise(advertise)) => {
                let peer = PeerId::from_slice(&advertise.peer_id)
                    .map_err(|_| transport::Error::Backend("bad peer id".into()))?;
                *self.peer.lock().expect("peer") = Some(peer);
                *self.room.lock().expect("room") = Some(advertise.room_id.clone());
                self.fabric
                    .advertise(peer, &advertise.room_id, self.tx.clone());
                Ok(())
            }
            Some(envelope::Body::ListPeers(list)) => {
                let peer = self
                    .peer
                    .lock()
                    .expect("peer")
                    .ok_or_else(|| transport::Error::Backend("not advertised".into()))?;
                self.fabric.list_peers(peer, &list.room_id, self.tx.clone());
                Ok(())
            }
            Some(
                envelope::Body::Dial(_)
                | envelope::Body::AcceptDial(_)
                | envelope::Body::RejectDial(_)
                | envelope::Body::Candidate(_)
                | envelope::Body::Finish(_)
                | envelope::Body::HandshakeError(_),
            ) => {
                if !self.fabric.inner.lock().expect("fabric").signaling_up {
                    return Ok(());
                }
                let from = PeerId::from_slice(&envelope.from)
                    .map_err(|_| transport::Error::Backend("from".into()))?;
                let to = PeerId::from_slice(&envelope.to)
                    .map_err(|_| transport::Error::Backend("to".into()))?;
                self.fabric.forward_signal(from, to, envelope);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    async fn recv(&self) -> TransportResult<SignalingMessage> {
        let mut inbox = self.rx.lock().await;
        loop {
            if !self.fabric.inner.lock().expect("fabric").signaling_up {
                return Ok(SignalingMessage::Closed);
            }
            tokio::select! {
                message = inbox.next() => {
                    return match message {
                        Some(bytes) => Ok(SignalingMessage::Binary(bytes)),
                        None => Ok(SignalingMessage::Closed),
                    };
                }
                () = tokio::time::sleep(Duration::from_millis(10)) => {}
            }
        }
    }

    async fn close(&self) -> TransportResult<()> {
        self.leave();
        Ok(())
    }
}

impl FakeSignaling {
    fn leave(&self) {
        let peer = *self.peer.lock().expect("peer");
        let room = self.room.lock().expect("room").clone();
        if let (Some(peer), Some(room)) = (peer, room) {
            self.fabric.leave(peer, &room);
        }
    }
}

impl FakeSession {
    fn channel(&self) -> TransportResult<FakeChannel> {
        let inbox = self
            .inbox
            .lock()
            .expect("inbox")
            .take()
            .ok_or(transport::Error::Closed)?;
        let pair = self
            .fabric
            .inner
            .lock()
            .expect("fabric")
            .sessions
            .get(&self.id)
            .and_then(|session| session.pair)
            .ok_or_else(|| transport::Error::Backend("session is not paired".into()))?;
        Ok(FakeChannel {
            fabric: self.fabric.clone(),
            remote: pair,
            inbox: AsyncMutex::new(inbox),
        })
    }

    fn pair_with_offer(&self, offer: &SessionDescription) -> TransportResult<()> {
        let remote = parse_session_id(offer.sdp())?;
        self.fabric.pair(self.id, remote)?;
        let remote_fp = self
            .fabric
            .inner
            .lock()
            .expect("fabric")
            .sessions
            .get(&remote)
            .map(|session| session.fingerprint.clone())
            .ok_or_else(|| transport::Error::Backend("missing offerer".into()))?;
        *self.remote_fingerprint.lock().expect("fp") = Some(remote_fp);
        Ok(())
    }
}

fn parse_session_id(sdp: &str) -> TransportResult<u64> {
    sdp.strip_prefix("fake:")
        .and_then(|rest| rest.split(':').next())
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| transport::Error::Backend("bad fake sdp".into()))
}

impl PeerSession for FakeSession {
    type Channel = FakeChannel;

    async fn offer<H: HandshakePort>(&self, handshake: &mut H) -> TransportResult<Self::Channel> {
        handshake
            .send(HandshakeMessage::Offer(SessionDescription::offer(format!(
                "fake:{}:{}",
                self.id, self.fingerprint
            ))))
            .await?;
        loop {
            match handshake.recv().await? {
                HandshakeMessage::Answer(answer) => {
                    let remote = parse_session_id(answer.sdp())?;
                    self.fabric.pair(self.id, remote)?;
                    let remote_fp = self
                        .fabric
                        .inner
                        .lock()
                        .expect("fabric")
                        .sessions
                        .get(&remote)
                        .map(|session| session.fingerprint.clone())
                        .ok_or_else(|| transport::Error::Backend("missing answerer".into()))?;
                    *self.remote_fingerprint.lock().expect("fp") = Some(remote_fp);
                    return self.channel();
                }
                HandshakeMessage::Candidate(_) => {}
                HandshakeMessage::Offer(_) => {
                    return Err(transport::Error::InvalidState("offer while offering"));
                }
            }
        }
    }

    async fn answer<H: HandshakePort>(&self, handshake: &mut H) -> TransportResult<Self::Channel> {
        loop {
            match handshake.recv().await? {
                HandshakeMessage::Offer(offer) => {
                    self.pair_with_offer(&offer)?;
                    handshake
                        .send(HandshakeMessage::Answer(SessionDescription::answer(
                            format!("fake:{}:{}", self.id, self.fingerprint),
                        )))
                        .await?;
                    return self.channel();
                }
                HandshakeMessage::Candidate(_) => {}
                HandshakeMessage::Answer(_) => {
                    return Err(transport::Error::InvalidState("answer while answering"));
                }
            }
        }
    }

    async fn local_fingerprint(&self) -> TransportResult<DtlsFingerprint> {
        Ok(DtlsFingerprint::new(self.fingerprint.clone()))
    }

    async fn remote_fingerprint(&self) -> TransportResult<DtlsFingerprint> {
        self.remote_fingerprint
            .lock()
            .expect("fp")
            .clone()
            .map(DtlsFingerprint::new)
            .ok_or(transport::Error::InvalidState("remote fingerprint missing"))
    }

    async fn ice_connection_state(&self) -> IceConnectionState {
        IceConnectionState::Connected
    }

    async fn close(&self) -> TransportResult<()> {
        Ok(())
    }
}

impl MessageChannel for FakeChannel {
    fn label(&self) -> &str {
        transport::DATA_CHANNEL_LABEL
    }

    async fn send(&self, bytes: &[u8]) -> TransportResult<()> {
        let inner = self
            .fabric
            .inner
            .lock()
            .map_err(|_| transport::Error::Backend("fabric poisoned".into()))?;
        let inbox = inner
            .sessions
            .get(&self.remote)
            .map(|session| session.inbox.clone())
            .ok_or(transport::Error::Closed)?;
        inbox
            .unbounded_send(Some(bytes.to_vec()))
            .map_err(|_| transport::Error::Closed)
    }

    async fn recv(&self) -> TransportResult<Option<Vec<u8>>> {
        let mut inbox = self.inbox.lock().await;
        match inbox.next().await {
            Some(Some(bytes)) => Ok(Some(bytes)),
            Some(None) | None => Ok(None),
        }
    }

    async fn close(&self) -> TransportResult<()> {
        Ok(())
    }
}

#[derive(Clone)]
struct FakeClock {
    now: Arc<Mutex<u64>>,
    wakers: Arc<Mutex<Vec<std::task::Waker>>>,
}

impl FakeClock {
    fn new() -> Self {
        Self {
            now: Arc::new(Mutex::new(0)),
            wakers: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn advance(&self, ms: u64) {
        *self.now.lock().expect("clock") += ms;
        for waker in self.wakers.lock().expect("wakers").drain(..) {
            waker.wake();
        }
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> u64 {
        *self.now.lock().expect("clock")
    }

    async fn sleep_until(&self, deadline_ms: u64) {
        std::future::poll_fn(|cx| {
            if self.now_ms() >= deadline_ms {
                std::task::Poll::Ready(())
            } else {
                self.wakers.lock().expect("wakers").push(cx.waker().clone());
                std::task::Poll::Pending
            }
        })
        .await;
    }
}

async fn drive_until<F>(meshes: &mut [&mut Mesh<FakeTransport, FakeClock>], mut done: F)
where
    F: FnMut(&[&mut Mesh<FakeTransport, FakeClock>]) -> bool,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline {
        if done(meshes) {
            return;
        }
        for mesh in meshes.iter_mut() {
            let _ = tokio::time::timeout(Duration::from_millis(20), mesh.next_event()).await;
        }
    }
    panic!("mesh condition not reached");
}

#[tokio::test]
async fn two_peers_join_and_exchange_payload() {
    let fabric = Fabric::new();
    let clock = FakeClock::new();
    let mut a = Mesh::join(fabric.transport(), clock.clone(), config(peer(1)))
        .await
        .expect("join a");
    let mut b = Mesh::join(fabric.transport(), clock.clone(), config(peer(2)))
        .await
        .expect("join b");
    clock.advance(protocol::SIGNALING_LIST_MS);

    drive_until(&mut [&mut a, &mut b], |meshes| {
        meshes[0].status(peer(2)) == Some(PeerStatus::Direct)
            && meshes[1].status(peer(1)) == Some(PeerStatus::Direct)
    })
    .await;

    a.send(peer(2), b"hello-b").await.expect("send");
    let payload = loop {
        if let Event::Payload { from, bytes } =
            tokio::time::timeout(Duration::from_secs(1), b.next_event())
                .await
                .expect("event")
                .expect("mesh")
        {
            break (from, bytes);
        }
    };
    assert_eq!(payload.0, peer(1));
    assert_eq!(payload.1, b"hello-b");
}

#[tokio::test]
async fn join_reject_is_reported() {
    let fabric = Fabric::new();
    fabric.reject_joins(AdvertiseRejectReason::AdvertiseRejectRoomFull);
    let err = Mesh::join(fabric.transport(), FakeClock::new(), config(peer(1)))
        .await
        .expect_err("reject");
    assert!(matches!(
        err,
        mesh::Error::JoinRejected(AdvertiseRejectReason::AdvertiseRejectRoomFull)
    ));
}

#[tokio::test]
async fn third_peer_joins_existing_mesh() {
    let fabric = Fabric::new();
    let clock = FakeClock::new();
    let mut a = Mesh::join(fabric.transport(), clock.clone(), config(peer(1)))
        .await
        .expect("a");
    let mut b = Mesh::join(fabric.transport(), clock.clone(), config(peer(2)))
        .await
        .expect("b");
    clock.advance(protocol::SIGNALING_LIST_MS);
    drive_until(&mut [&mut a, &mut b], |meshes| {
        meshes[0].status(peer(2)) == Some(PeerStatus::Direct)
    })
    .await;

    let mut c = Mesh::join(fabric.transport(), clock.clone(), config(peer(3)))
        .await
        .expect("c");
    clock.advance(protocol::SIGNALING_LIST_MS);
    drive_until(&mut [&mut a, &mut b, &mut c], |meshes| {
        meshes[2].status(peer(1)) == Some(PeerStatus::Direct)
            && meshes[2].status(peer(2)) == Some(PeerStatus::Direct)
            && meshes[0].status(peer(3)) == Some(PeerStatus::Direct)
    })
    .await;
}

#[tokio::test]
async fn failed_direct_path_relays_payload() {
    let fabric = Fabric::new();
    fabric.block_pair(peer(1), peer(3));
    let clock = FakeClock::new();
    let mut a = Mesh::join(fabric.transport(), clock.clone(), config(peer(1)))
        .await
        .expect("a");
    let mut b = Mesh::join(fabric.transport(), clock.clone(), config(peer(2)))
        .await
        .expect("b");
    let mut c = Mesh::join(fabric.transport(), clock.clone(), config(peer(3)))
        .await
        .expect("c");
    clock.advance(protocol::SIGNALING_LIST_MS);

    drive_until(&mut [&mut a, &mut b, &mut c], |meshes| {
        meshes[0].status(peer(2)) == Some(PeerStatus::Direct)
            && meshes[1].status(peer(3)) == Some(PeerStatus::Direct)
            && meshes[2].status(peer(2)) == Some(PeerStatus::Direct)
    })
    .await;

    // A-C handshake messages are dropped, so the pair times out and becomes Relayed.
    clock.advance(protocol::ICE_TIMEOUT_MS + 1);
    drive_until(&mut [&mut a, &mut b, &mut c], |meshes| {
        meshes[0].status(peer(3)) == Some(PeerStatus::Relayed)
            && meshes[2].status(peer(1)) == Some(PeerStatus::Relayed)
    })
    .await;

    a.send(peer(3), b"via-b").await.expect("relay send");
    let start = tokio::time::Instant::now();
    let mut payload = None;
    while start.elapsed() < Duration::from_secs(2) {
        if let Ok(Ok(Event::Payload { from, bytes })) =
            tokio::time::timeout(Duration::from_millis(20), c.next_event()).await
        {
            payload = Some((from, bytes));
            break;
        }
        let _ = tokio::time::timeout(Duration::from_millis(20), a.next_event()).await;
        let _ = tokio::time::timeout(Duration::from_millis(20), b.next_event()).await;
    }
    let payload = payload.expect("relayed payload");
    assert_eq!(payload.0, peer(1));
    assert_eq!(payload.1, b"via-b");
}

#[tokio::test]
async fn ice_relay_retries_after_signaling_drop() {
    let fabric = Fabric::new();
    fabric.block_pair(peer(1), peer(3));
    let clock = FakeClock::new();
    let mut a = Mesh::join(fabric.transport(), clock.clone(), config(peer(1)))
        .await
        .expect("a");
    let mut b = Mesh::join(fabric.transport(), clock.clone(), config(peer(2)))
        .await
        .expect("b");
    let mut c = Mesh::join(fabric.transport(), clock.clone(), config(peer(3)))
        .await
        .expect("c");
    clock.advance(protocol::SIGNALING_LIST_MS);

    drive_until(&mut [&mut a, &mut b, &mut c], |meshes| {
        meshes[0].status(peer(2)) == Some(PeerStatus::Direct)
            && meshes[1].status(peer(3)) == Some(PeerStatus::Direct)
            && meshes[2].status(peer(2)) == Some(PeerStatus::Direct)
    })
    .await;

    clock.advance(protocol::ICE_TIMEOUT_MS + 1);
    drive_until(&mut [&mut a, &mut b, &mut c], |meshes| {
        meshes[0].status(peer(3)) == Some(PeerStatus::Relayed)
            && meshes[2].status(peer(1)) == Some(PeerStatus::Relayed)
    })
    .await;

    fabric.drop_signaling();
    wait_signaling_closed(&mut a, &mut b, &mut c).await;

    fabric.unblock_pair(peer(1), peer(3));
    clock.advance(protocol::ICE_RETRY_MS + 1);
    drive_until(&mut [&mut a, &mut b, &mut c], |meshes| {
        meshes[0].status(peer(3)) == Some(PeerStatus::Direct)
            && meshes[2].status(peer(1)) == Some(PeerStatus::Direct)
    })
    .await;
}

async fn wait_signaling_closed(
    a: &mut Mesh<FakeTransport, FakeClock>,
    b: &mut Mesh<FakeTransport, FakeClock>,
    c: &mut Mesh<FakeTransport, FakeClock>,
) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let mut seen = [false, false, false];
    while tokio::time::Instant::now() < deadline {
        if seen.iter().all(|closed| *closed) {
            return;
        }
        for (index, mesh) in [&mut *a, &mut *b, &mut *c].into_iter().enumerate() {
            if let Ok(Ok(Event::SignalingClosed)) =
                tokio::time::timeout(Duration::from_millis(20), mesh.next_event()).await
            {
                seen[index] = true;
            }
        }
    }
    panic!("signaling drop was not observed");
}
