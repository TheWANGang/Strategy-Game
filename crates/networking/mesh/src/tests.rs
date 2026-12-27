//! Meshes with their tasks, on connections that exist only in memory. This is all that a
//! user of the crate has to do.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use peer::PeerAddress;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
#[cfg(not(target_arch = "wasm32"))]
use tokio::test;
use transport_rtc::{
    ChannelConfig, ChannelHandler, DataChannel, Fingerprints, IceCandidate, PeerConfig,
    PeerConnection, PeerHandler, PeerState, SessionDescription,
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use crate::testing::{address, key, name};
use crate::{
    Attempt, AttemptId, CHANNEL, CloseReason, Config, Mesh, MeshHandle, MeshHandler, Refusal,
    Topology, runtime,
};

// Connections

type Ends = Arc<Mutex<[Option<Arc<dyn ChannelHandler>>; 2]>>;

/// One end of a connection with one channel.
#[derive(Clone)]
struct Wire {
    ends: Ends,
    side: usize,
}

fn wire() -> (Wire, Wire) {
    let ends = Ends::default();
    let end = |side| Wire {
        ends: Arc::clone(&ends),
        side,
    };
    (end(0), end(1))
}

impl Wire {
    fn handler(&self, side: usize) -> Option<Arc<dyn ChannelHandler>> {
        self.ends.lock().unwrap()[side].clone()
    }

    fn hang_up(&self) {
        let ends = std::mem::take(&mut *self.ends.lock().unwrap());
        for handler in ends.into_iter().flatten() {
            handler.on_close();
        }
    }
}

impl DataChannel for Wire {
    fn config(&self) -> &ChannelConfig {
        &CHANNEL
    }

    fn is_open(&self) -> bool {
        self.ends.lock().unwrap().iter().all(Option::is_some)
    }

    fn send(&self, message: Bytes) -> transport_rtc::Result<()> {
        let handler = self.handler(1 - self.side);
        handler
            .ok_or(transport_rtc::Error::Closed)?
            .on_message(message);
        Ok(())
    }

    fn buffered_amount(&self) -> usize {
        0
    }

    fn close(&self) {
        self.hang_up();
    }
}

impl PeerConnection for Wire {
    type Channel = Self;

    async fn open_channel(
        &self,
        config: &ChannelConfig,
        handler: impl ChannelHandler,
    ) -> transport_rtc::Result<Self> {
        assert_eq!(*config, CHANNEL);
        self.ends.lock().unwrap()[self.side] = Some(Arc::new(handler));
        if let (Some(a), Some(b)) = (self.handler(0), self.handler(1)) {
            a.on_open();
            b.on_open();
        }
        Ok(self.clone())
    }

    // The mesh uses none of these.
    async fn connect(_: &PeerConfig, _: impl PeerHandler) -> transport_rtc::Result<Self> {
        unimplemented!()
    }

    async fn create_offer(&self) -> transport_rtc::Result<SessionDescription> {
        unimplemented!()
    }

    async fn accept_offer(
        &self,
        _: SessionDescription,
    ) -> transport_rtc::Result<SessionDescription> {
        unimplemented!()
    }

    async fn accept_answer(&self, _: SessionDescription) -> transport_rtc::Result<()> {
        unimplemented!()
    }

    async fn add_ice_candidate(&self, _: IceCandidate) -> transport_rtc::Result<()> {
        unimplemented!()
    }

    fn fingerprints(&self) -> transport_rtc::Result<Fingerprints> {
        unimplemented!()
    }

    fn state(&self) -> PeerState {
        unimplemented!()
    }

    async fn close(&self) {
        self.hang_up();
    }
}

// Peers

type Peers = Arc<Mutex<HashMap<PeerAddress, MeshHandle>>>;

#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Connected(PeerAddress),
    Disconnected(PeerAddress),
}

/// Connects peers that are in the same map.
struct Connector {
    me: PeerAddress,
    peers: Peers,
    seen: UnboundedSender<Seen>,
}

impl MeshHandler for Connector {
    fn on_dial(&self, attempt: Attempt) {
        let far = self.peers.lock().unwrap().get(&attempt.peer()).cloned();
        let me = self.me;
        runtime::spawn(async move {
            let Some(far) = far else { return };
            let Ok(far) = far.accept(me).await else {
                return;
            };
            let (a, b) = wire();
            attempt.open(&a).await.unwrap();
            far.open(&b).await.unwrap();
            runtime::spawn(hold(far, b));
            hold(attempt, a).await;
        });
    }

    fn on_connected(&self, peer: PeerAddress, _: AttemptId) {
        let _ = self.seen.send(Seen::Connected(peer));
    }

    fn on_disconnected(&self, peer: PeerAddress) {
        let _ = self.seen.send(Seen::Disconnected(peer));
    }
}

async fn hold(attempt: Attempt, wire: Wire) {
    attempt.proven();
    attempt.closed().await;
    wire.hang_up();
}

fn start(peers: &Peers, seed: u8, topology: Topology) -> (Mesh, UnboundedReceiver<Seen>) {
    let me = address(seed);
    let mut config = Config::new(name(), Arc::new(key(seed)), me.session);
    config.topology = topology;
    let (sender, events) = unbounded_channel();
    let handler = Connector {
        me,
        peers: Arc::clone(peers),
        seen: sender,
    };
    let mesh = Mesh::start(config, handler).unwrap();
    peers.lock().unwrap().insert(me, mesh.handle());
    (mesh, events)
}

async fn in_time<T>(what: impl Future<Output = T>) -> T {
    tokio::select! {
        result = what => result,
        () = runtime::sleep(Duration::from_secs(10)) => panic!("it takes too long"),
    }
}

async fn wait_until(condition: impl Fn() -> bool) {
    in_time(async {
        while !condition() {
            runtime::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

/// The mesh accepts a call from this peer. Returns both ends of the connection too.
async fn called(mesh: &Mesh, from: u8) -> (Attempt, Wire, Wire) {
    let attempt = mesh.accept(address(from)).await.unwrap();
    let (near, far) = wire();
    attempt.open(&near).await.unwrap();
    far.open_channel(&CHANNEL, Ignore).await.unwrap();
    (attempt, near, far)
}

struct Ignore;

impl ChannelHandler for Ignore {
    fn on_message(&self, _: Bytes) {}
}

#[test]
async fn peers_connect_and_notice_when_one_leaves() {
    let peers = Peers::default();
    let mut nodes: Vec<_> = (1..=3)
        .map(|seed| start(&peers, seed, Topology::full()))
        .collect();
    let all: Vec<_> = (1..=3).map(address).collect();
    for (mesh, _) in &nodes {
        mesh.set_online(true);
        mesh.set_peers(all.clone());
    }
    for (mesh, _) in &nodes {
        wait_until(|| {
            let table = mesh.table();
            all.iter().all(|peer| table.connections(*peer).count() == 2)
        })
        .await;
    }

    let (gone, mut seen) = nodes.pop().unwrap();
    gone.close().await;
    let mut last = Vec::new();
    while let Ok(event) = seen.try_recv() {
        last.push(event);
    }
    let disconnected = |peer| Seen::Disconnected(address(peer));
    assert!(last.contains(&disconnected(1)) && last.contains(&disconnected(2)));
    for (mesh, seen) in &mut nodes {
        in_time(async { while seen.recv().await != Some(disconnected(3)) {} }).await;
        wait_until(|| mesh.table().connections(address(3)).next().is_none()).await;
    }
}

#[test]
async fn a_call_can_be_refused() {
    let peers = Peers::default();
    let (mesh, _seen) = start(&peers, 1, Topology::partial(0, 0));
    let refusal = |result: Result<Attempt, _>| result.err();
    assert_eq!(
        refusal(mesh.accept(address(1)).await),
        Some(Refusal::Myself)
    );
    assert_eq!(refusal(mesh.accept(address(2)).await), Some(Refusal::Full));
    mesh.close().await;
    assert_eq!(
        refusal(mesh.accept(address(2)).await),
        Some(Refusal::Closed)
    );
}

#[test]
async fn nothing_is_believed_until_the_peer_is_proven() {
    let peers = Peers::default();
    let (mesh, _seen) = start(&peers, 1, Topology::full());
    let (attempt, _near, far) = called(&mesh, 2).await;
    // This would close the connection.
    DataChannel::send(&far, Bytes::from_static(&[0xff])).unwrap();
    tokio::select! {
        reason = attempt.closed() => panic!("{reason}"),
        () = runtime::sleep(Duration::from_millis(100)) => {}
    }
    attempt.proven();
    let reason = in_time(attempt.closed()).await;
    assert!(matches!(reason, CloseReason::Protocol(_)), "{reason}");
}

#[test]
async fn attempts_end_when_the_channel_or_the_mesh_does() {
    let peers = Peers::default();
    let (mesh, _seen) = start(&peers, 1, Topology::full());
    let (first, near, _far) = called(&mesh, 2).await;
    near.hang_up();
    assert_eq!(in_time(first.closed()).await, CloseReason::Lost);
    drop(first);

    let (second, _near, _far) = called(&mesh, 2).await;
    mesh.close().await;
    assert_eq!(in_time(second.closed()).await, CloseReason::Decided);
}

#[test]
async fn a_dropped_attempt_is_a_lost_connection() {
    let peers = Peers::default();
    // The one with the smaller address decides without waiting for a record.
    let (me, other) = if address(1) < address(2) {
        (1, 2)
    } else {
        (2, 1)
    };
    let (mesh, mut seen) = start(&peers, me, Topology::full());
    let (attempt, _near, _far) = called(&mesh, other).await;
    attempt.proven();
    let connected = Seen::Connected(address(other));
    assert_eq!(in_time(seen.recv()).await, Some(connected));
    assert!(mesh.table().is_connected(address(other)));
    drop(attempt);
    let disconnected = Seen::Disconnected(address(other));
    assert_eq!(in_time(seen.recv()).await, Some(disconnected));
}
