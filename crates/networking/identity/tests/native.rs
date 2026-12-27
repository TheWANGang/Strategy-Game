//! The exchange over a real connection between two native peers.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use crypto::peer_key::{PeerId, PeerKey};
use identity::{Error, Identity, Result};
use tokio::sync::mpsc;
use transport_rtc::{
    Channel, IceCandidate, Peer, PeerConfig, PeerConnection, PeerHandler, PeerState,
};

struct Candidates(mpsc::UnboundedSender<IceCandidate>);

impl PeerHandler for Candidates {
    fn on_ice_candidate(&self, candidate: IceCandidate) {
        let _ = self.0.send(candidate);
    }

    fn on_state(&self, _: PeerState) {}
}

struct Side {
    peer: Peer,
    identity: Identity<Channel>,
    candidates: mpsc::UnboundedReceiver<IceCandidate>,
}

impl Side {
    async fn new() -> Self {
        let (sender, candidates) = mpsc::unbounded_channel();
        let peer = Peer::connect(&PeerConfig::default(), Candidates(sender))
            .await
            .unwrap();
        let identity = Identity::open(&peer).await.unwrap();
        Self {
            peer,
            identity,
            candidates,
        }
    }
}

/// Connect two peers, and let each find out who the other is.
async fn meet(a_key: PeerKey, b_key: PeerKey, dialed: PeerId) -> (Result<PeerId>, Result<PeerId>) {
    let (mut a, mut b) = (Side::new().await, Side::new().await);
    let offer = a.peer.create_offer().await.unwrap();
    let answer = b.peer.accept_offer(offer).await.unwrap();
    a.peer.accept_answer(answer).await.unwrap();
    for (from, to) in [(&mut a.candidates, &b.peer), (&mut b.candidates, &a.peer)] {
        while let Some(candidate) = from.recv().await {
            let last = candidate.is_end_of_candidates();
            to.add_ice_candidate(candidate).await.unwrap();
            if last {
                break;
            }
        }
    }
    // Spawning also checks that the futures are `Send`. Like a caller should, each side
    // closes its connection on an error, here by dropping it.
    let a = tokio::spawn(async move {
        let result = a.identity.exchange(&a.peer, &a_key, Some(dialed)).await;
        (result.is_ok().then_some(a.peer), result)
    });
    let b = tokio::spawn(async move {
        let result = b.identity.exchange(&b.peer, &b_key, None).await;
        (result.is_ok().then_some(b.peer), result)
    });
    let both = async { (a.await.unwrap(), b.await.unwrap()) };
    let ((_a, a_result), (_b, b_result)) = tokio::time::timeout(Duration::from_secs(20), both)
        .await
        .expect("the exchange hung");
    (a_result, b_result)
}

#[tokio::test(flavor = "multi_thread")]
async fn two_peers_learn_who_the_other_is() {
    let (a, b) = (PeerKey::generate().unwrap(), PeerKey::generate().unwrap());
    let (a_id, b_id) = (a.id(), b.id());
    assert_eq!(meet(a, b, b_id).await, (Ok(b_id), Ok(a_id)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_is_refused_notices() {
    let (a, b) = (PeerKey::generate().unwrap(), PeerKey::generate().unwrap());
    let (b_id, other) = (b.id(), PeerKey::generate().unwrap().id());
    let (a_result, b_result) = meet(a, b, other).await;
    let wrong = Error::WrongPeer {
        expected: other,
        actual: b_id,
    };
    assert_eq!(a_result, Err(wrong));
    assert_eq!(b_result, Err(Error::Closed));
}
