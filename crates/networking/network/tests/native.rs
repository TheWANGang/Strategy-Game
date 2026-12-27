//! Real peers, which meet through the real signaling server.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bytes::Bytes;
use crypto::peer_key::{PeerId, PeerKey};
use network::{
    ChannelConfig, ChannelHandler, Config, Error, Network, NetworkHandler, NetworkSender,
    PeerAddress, PeerTable, Room, SessionId, Topology,
};
use signaling_server::{Memory, router};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{sleep, timeout};

const FIRST: ChannelConfig = ChannelConfig::reliable(100, "first");
const SECOND: ChannelConfig = ChannelConfig::reliable(101, "second");

/// The signaling server, on a runtime of its own so that all of it can be stopped.
struct Server {
    host: String,
    runtime: Option<Runtime>,
}

impl Server {
    fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let app = router(signaling_server::Config::new(&host), Memory::default());
        let runtime = Runtime::new().unwrap();
        runtime.spawn(async move {
            let listener = TcpListener::from_std(listener).unwrap();
            axum::serve(listener, app).await
        });
        Self {
            host,
            runtime: Some(runtime),
        }
    }

    fn stop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug, PartialEq)]
enum Seen {
    Connected(PeerAddress),
    Disconnected(PeerAddress),
    Message(PeerAddress, u16, Bytes),
    Signaling(bool),
}

struct Recorder {
    seen: UnboundedSender<Seen>,
    refuses: Option<PeerId>,
    /// If set, greets every peer on both channels as soon as it is connected.
    sender: Option<Arc<OnceLock<NetworkSender>>>,
}

impl NetworkHandler for Recorder {
    fn admits(&self, peer: PeerId) -> bool {
        self.refuses != Some(peer)
    }

    fn on_connected(&self, peer: PeerAddress) {
        let _ = self.seen.send(Seen::Connected(peer));
        if let Some(sender) = &self.sender {
            for channel in [FIRST.id, SECOND.id] {
                let greeting = Bytes::from_static(b"hello");
                sender.wait().send(peer, channel, greeting).unwrap();
            }
        }
    }

    fn on_disconnected(&self, peer: PeerAddress) {
        let _ = self.seen.send(Seen::Disconnected(peer));
    }

    fn on_signaling(&self, up: bool) {
        let _ = self.seen.send(Seen::Signaling(up));
    }

    fn on_error(&self, error: Error) {
        println!("{error}");
    }
}

struct Messages(UnboundedSender<Seen>, u16);

impl ChannelHandler for Messages {
    fn on_message(&self, peer: PeerAddress, message: Bytes) {
        let _ = self.0.send(Seen::Message(peer, self.1, message));
    }
}

struct Node {
    network: Network,
    me: PeerAddress,
    seen: UnboundedReceiver<Seen>,
}

struct Options {
    topology: Topology,
    refuses: Option<PeerId>,
    greets: bool,
}

impl From<Topology> for Options {
    fn from(topology: Topology) -> Self {
        Self {
            topology,
            refuses: None,
            greets: false,
        }
    }
}

fn config(server: &Server, seed: u8) -> Config {
    let key = Arc::new(PeerKey::from_bytes(&[seed; 32]));
    let room = Room::new("room").unwrap();
    Config::new(format!("ws://{}", server.host), room, key, SessionId::now())
}

fn start(server: &Server, seed: u8, options: impl Into<Options>) -> Node {
    let Options {
        topology,
        refuses,
        greets,
    } = options.into();
    let config = Config {
        topology,
        ..config(server, seed)
    };
    let me = config.address();
    let (sender, events) = unbounded_channel();
    let slot = Arc::new(OnceLock::new());
    let network = Network::builder(config)
        .channel(&FIRST, Messages(sender.clone(), FIRST.id))
        .channel(&SECOND, Messages(sender.clone(), SECOND.id))
        .start(Recorder {
            seen: sender,
            refuses,
            sender: greets.then(|| Arc::clone(&slot)),
        })
        .unwrap();
    slot.set(network.sender()).unwrap();
    Node {
        network,
        me,
        seen: events,
    }
}

impl Node {
    async fn next(&mut self) -> Seen {
        let next = timeout(Duration::from_secs(20), self.seen.recv());
        next.await.expect("it takes too long").unwrap()
    }

    /// Skip events until this one.
    async fn wait_for(&mut self, expected: Seen) {
        while self.next().await != expected {}
    }

    async fn wait_until(&self, what: &str, condition: impl Fn(&PeerTable) -> bool) {
        let wait = async {
            while !condition(&self.network.table()) {
                sleep(Duration::from_millis(20)).await;
            }
        };
        let done = timeout(Duration::from_secs(40), wait).await;
        assert!(done.is_ok(), "{what}: {:?}", self.network.table());
    }
}

fn id(seed: u8) -> PeerId {
    PeerKey::from_bytes(&[seed; 32]).id()
}

#[tokio::test(flavor = "multi_thread")]
async fn three_peers_connect_and_carry_on_when_one_leaves_and_the_server_stops() {
    let mut server = Server::start();
    let mut nodes: Vec<Node> = (1..=3)
        .map(|seed| start(&server, seed, Topology::full()))
        .collect();
    let all: Vec<PeerAddress> = nodes.iter().map(|node| node.me).collect();
    for node in &nodes {
        let is_full = |table: &PeerTable| all.iter().all(|a| table.connections(*a).count() == 2);
        node.wait_until("everybody sees the full mesh", is_full)
            .await;
    }

    server.stop();
    nodes[0].wait_for(Seen::Signaling(false)).await;

    let gone = nodes.pop().unwrap();
    gone.network.close().await;
    for node in &mut nodes {
        node.wait_for(Seen::Disconnected(gone.me)).await;
        let left_out = |table: &PeerTable| table.connections(gone.me).next().is_none();
        node.wait_until("the peer that left has no connections", left_out)
            .await;
    }

    let (a, b) = (nodes[0].me, nodes[1].me);
    let text = Bytes::from_static(b"still here");
    nodes[0].network.send(b, FIRST.id, text.clone()).unwrap();
    nodes[1]
        .wait_for(Seen::Message(a, FIRST.id, text.clone()))
        .await;
    assert_eq!(
        nodes[0].network.send(gone.me, FIRST.id, text.clone()),
        Err(Error::NotConnected)
    );
    assert_eq!(
        nodes[0].network.send(b, 7, text),
        Err(Error::UnknownChannel(7))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_message_comes_before_the_peer_is_known() {
    let server = Server::start();
    let options = || Options {
        greets: true,
        ..Topology::full().into()
    };
    let mut nodes: Vec<Node> = (1..=4)
        .map(|seed| start(&server, seed, options()))
        .collect();
    for node in &mut nodes {
        let mut connected = Vec::new();
        let mut greetings = 0;
        while greetings < 6 {
            match node.next().await {
                Seen::Connected(peer) => connected.push(peer),
                Seen::Message(peer, _, text) => {
                    assert!(connected.contains(&peer), "a message from a stranger");
                    assert_eq!(text, "hello");
                    greetings += 1;
                }
                Seen::Disconnected(peer) => panic!("lost {peer:?}"),
                Seen::Signaling(_) => {}
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_leader_that_refuses_a_peer_is_reached_through_another() {
    let server = Server::start();
    let topology = Topology::leader(id(1));
    let options = Options {
        refuses: Some(id(3)),
        ..topology.into()
    };
    let leader = start(&server, 1, options);
    let relay = start(&server, 2, topology);
    let refused = start(&server, 3, topology);
    let path = [relay.me, leader.me];
    let has_path = |table: &PeerTable| table.paths(leader.me) == [path];
    refused
        .wait_until("a path through the relay", has_path)
        .await;
    assert!(!leader.network.table().is_connected(refused.me));
    let seen = |table: &PeerTable| table.hops(refused.me) == Some(2);
    leader.wait_until("the leader sees it too", seen).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn after_closing_nothing_follows() {
    let server = Server::start();
    let (mut a, mut b) = (
        start(&server, 1, Topology::full()),
        start(&server, 2, Topology::full()),
    );
    a.wait_for(Seen::Connected(b.me)).await;
    b.wait_for(Seen::Connected(a.me)).await;
    a.network.close().await;
    // The handlers are gone, so the events end.
    a.wait_for(Seen::Disconnected(b.me)).await;
    let end = timeout(Duration::from_secs(5), a.seen.recv()).await;
    assert_eq!(end, Ok(None));
    b.wait_for(Seen::Disconnected(a.me)).await;
}

#[tokio::test]
async fn settings_that_make_no_sense_are_refused() {
    let server = Server::start();
    let refused = |topology: Topology, ids: &[u16]| {
        let config = Config {
            topology,
            ..config(&server, 1)
        };
        let (sender, _) = unbounded_channel();
        let mut builder = Network::builder(config);
        for id in ids {
            let config = ChannelConfig::reliable(*id, "test");
            builder = builder.channel(&config, Messages(sender.clone(), *id));
        }
        let handler = Recorder {
            seen: sender,
            refuses: None,
            sender: None,
        };
        matches!(builder.start(handler), Err(Error::InvalidConfig(_)))
    };
    let topology = Topology::full();
    assert!(!refused(topology, &[2, 3]));
    assert!(refused(topology, &[0]));
    assert!(refused(topology, &[1]));
    assert!(refused(topology, &[2, 2]));
    assert!(refused(topology, &[256]));
    assert!(refused(Topology::partial(3, 2), &[]));
}
