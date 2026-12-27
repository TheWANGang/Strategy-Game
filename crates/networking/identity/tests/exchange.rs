//! The exchange between two peers, and between a peer and somebody dishonest.
//!
//! Runs natively and as wasm.
#![allow(clippy::unwrap_used)]

mod common;

use bytes::Bytes;
use common::{Exchange, FakePeer, hello, nonce_of, open, proof};
use crypto::peer_key::{Audience, Nonce, PeerId, PeerKey};
use identity::{CHANNEL, Error};
#[cfg(not(target_arch = "wasm32"))]
use std::prelude::v1::test;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

/// Certificates, by one byte that fills the fingerprint.
const ALICE: u8 = 1;
const BOB: u8 = 2;
const MALLORY: u8 = 3;

fn key() -> PeerKey {
    PeerKey::generate().unwrap()
}

/// What a peer called `prover` with the certificate `from` signs for `verifier`.
fn sign(prover: &PeerKey, from: u8, verifier: PeerId, to: u8, nonce: [u8; 32]) -> Vec<u8> {
    let audience = Audience::Peer {
        verifier,
        prover_fingerprint: [from; 32],
        verifier_fingerprint: [to; 32],
    };
    let signed = prover.prove(&Nonce::from_bytes(nonce), &audience);
    proof(&signed.to_bytes())
}

#[test]
fn both_peers_learn_who_the_other_is() {
    let (alice, bob) = (FakePeer::new(ALICE, BOB), FakePeer::new(BOB, ALICE));
    let (alice_key, bob_key) = (key(), key());
    alice.join(&bob);
    let mut a = Exchange::new(&alice, &alice_key, Some(bob_key.id()));
    let mut b = Exchange::new(&bob, &bob_key, None);
    assert_eq!((a.go_on(), b.go_on()), (None, None));
    assert_eq!(alice.config(), CHANNEL);

    alice.open();
    bob.open();
    assert_eq!((a.go_on(), b.go_on()), (None, None));
    assert_eq!(a.go_on(), Some(Ok(bob_key.id())));
    assert_eq!(b.go_on(), Some(Ok(alice_key.id())));
    assert_eq!((alice.sent().len(), bob.sent().len()), (2, 2));
}

#[test]
fn a_peer_can_start_after_the_other_has_sent() {
    let (alice, bob) = (FakePeer::new(ALICE, BOB), FakePeer::new(BOB, ALICE));
    let (alice_key, bob_key) = (key(), key());
    alice.join(&bob);
    let mut a = Exchange::new(&alice, &alice_key, None);
    let late = open(&bob);
    alice.open();
    bob.open();
    assert_eq!(a.go_on(), None);

    let mut b = Exchange::of(late, &bob, &bob_key, None);
    assert_eq!(b.go_on(), None);
    assert_eq!(a.go_on(), Some(Ok(bob_key.id())));
    // What was queued before the channel closed still counts.
    bob.lose();
    assert_eq!(b.go_on(), Some(Ok(alice_key.id())));
}

#[test]
fn two_sessions_of_one_player_can_meet() {
    let (one, two) = (FakePeer::new(ALICE, BOB), FakePeer::new(BOB, ALICE));
    let key = key();
    one.join(&two);
    let mut a = Exchange::new(&one, &key, Some(key.id()));
    let mut b = Exchange::new(&two, &key, None);
    one.open();
    two.open();
    assert_eq!((a.go_on(), b.go_on()), (None, None));
    assert_eq!(a.go_on(), Some(Ok(key.id())));
    assert_eq!(b.go_on(), Some(Ok(key.id())));
}

#[test]
fn the_messages_have_the_documented_bytes() {
    let alice = FakePeer::new(ALICE, BOB);
    let (alice_key, bob_key) = (key(), key());
    let mut a = Exchange::new(&alice, &alice_key, None);
    alice.open();
    assert_eq!(a.go_on(), None);
    let nonce = nonce_of(&alice.sent()[0]);
    assert_eq!(alice.sent(), [hello(&alice_key.id().to_bytes(), &nonce)]);

    alice.receive(hello(&bob_key.id().to_bytes(), &[7; 32]));
    assert_eq!(a.go_on(), None);
    let expected = sign(&alice_key, ALICE, bob_key.id(), BOB, [7; 32]);
    assert_eq!(alice.sent()[1..], [expected]);

    alice.receive(sign(&bob_key, BOB, alice_key.id(), ALICE, nonce));
    assert_eq!(a.go_on(), Some(Ok(bob_key.id())));
}

#[test]
fn somebody_in_the_middle_is_noticed() {
    // Mallory has a connection to each, and passes on every message.
    let (alice, bob) = (FakePeer::new(ALICE, MALLORY), FakePeer::new(BOB, MALLORY));
    let (alice_key, bob_key) = (key(), key());
    alice.join(&bob);
    let mut a = Exchange::new(&alice, &alice_key, Some(bob_key.id()));
    let mut b = Exchange::new(&bob, &bob_key, None);
    alice.open();
    bob.open();
    assert_eq!((a.go_on(), b.go_on()), (None, None));
    assert_eq!(a.go_on(), Some(Err(Error::InvalidProof)));
    assert_eq!(b.go_on(), Some(Err(Error::InvalidProof)));
}

#[test]
fn an_id_cannot_be_claimed_without_its_key() {
    let alice = FakePeer::new(ALICE, MALLORY);
    let (alice_key, bob_key, mallory_key) = (key(), key(), key());
    let mut a = Exchange::new(&alice, &alice_key, Some(bob_key.id()));
    alice.open();
    assert_eq!(a.go_on(), None);
    let nonce = nonce_of(&alice.sent()[0]);
    alice.receive(hello(&bob_key.id().to_bytes(), &[7; 32]));
    alice.receive(sign(&mallory_key, MALLORY, alice_key.id(), ALICE, nonce));
    assert_eq!(a.go_on(), Some(Err(Error::InvalidProof)));
}

#[test]
fn a_peer_does_not_accept_its_own_messages() {
    let alice = FakePeer::new(ALICE, MALLORY);
    let alice_key = key();
    let mut a = Exchange::new(&alice, &alice_key, None);
    alice.open();
    assert_eq!(a.go_on(), None);
    alice.receive(alice.sent()[0].clone());
    assert_eq!(a.go_on(), None);
    alice.receive(alice.sent()[1].clone());
    assert_eq!(a.go_on(), Some(Err(Error::InvalidProof)));
}

#[test]
fn another_peer_than_expected_gets_no_proof() {
    let alice = FakePeer::new(ALICE, BOB);
    let (alice_key, bob_key, carol_key) = (key(), key(), key());
    let mut a = Exchange::new(&alice, &alice_key, Some(carol_key.id()));
    alice.open();
    alice.receive(hello(&bob_key.id().to_bytes(), &[7; 32]));
    let wrong = Error::WrongPeer {
        expected: carol_key.id(),
        actual: bob_key.id(),
    };
    assert_eq!(a.go_on(), Some(Err(wrong)));
    assert_eq!(alice.sent().len(), 1);
}

#[test]
fn messages_that_make_no_sense_are_refused() {
    let id = key().id().to_bytes();
    let good = hello(&id, &[7; 32]);
    // The point of order one, for which anybody can make signatures.
    let mut weak = [0; 32];
    weak[0] = 1;
    let bad: [&[Vec<u8>]; 9] = [
        &[vec![]],
        &[b"nonsense".to_vec()],
        &[vec![0; 64 * 1024]],
        &[hello(&id[1..], &[7; 32])],
        &[hello(&id, &[7; 33])],
        &[hello(&weak, &[7; 32])],
        &[proof(&[0; 64])],
        &[good.clone(), good.clone()],
        &[good, proof(&[0; 63])],
    ];
    for messages in bad {
        let (alice, alice_key) = (FakePeer::new(ALICE, BOB), key());
        let mut a = Exchange::new(&alice, &alice_key, None);
        alice.open();
        for message in messages {
            alice.receive(message.clone());
        }
        let result = a.go_on();
        assert!(
            matches!(result, Some(Err(Error::Protocol(_)))),
            "{result:?}"
        );
    }
}

#[test]
fn closing_ends_the_exchange() {
    // After this many steps.
    for steps in 0..3 {
        let (alice, alice_key) = (FakePeer::new(ALICE, BOB), key());
        let mut a = Exchange::new(&alice, &alice_key, None);
        assert_eq!(a.go_on(), None);
        if steps > 0 {
            alice.open();
            assert_eq!(a.go_on(), None);
        }
        if steps > 1 {
            alice.receive(hello(&key().id().to_bytes(), &[7; 32]));
            assert_eq!(a.go_on(), None);
        }
        alice.lose();
        assert_eq!(a.go_on(), Some(Err(Error::Closed)), "after {steps} steps");
    }
}

#[test]
fn failures_of_the_connection_are_passed_on() {
    let not_ready = transport_rtc::Error::InvalidState("no answer yet");
    let (alice, alice_key) = (FakePeer::with(Err(not_ready.clone())), key());
    let mut a = Exchange::new(&alice, &alice_key, None);
    assert_eq!(a.go_on(), Some(Err(Error::Transport(not_ready))));

    let alice = FakePeer::new(ALICE, BOB);
    let mut a = Exchange::new(&alice, &alice_key, None);
    alice.open();
    let failure = transport_rtc::Error::Backend("broken".into());
    alice.fail(failure.clone());
    assert_eq!(a.go_on(), Some(Err(Error::Transport(failure))));
}

#[test]
fn a_flood_is_not_kept() {
    let (alice, alice_key) = (FakePeer::new(ALICE, BOB), key());
    let waiting = open(&alice);
    alice.open();
    let flood: Vec<_> = (0..1000).map(|_| Bytes::from(vec![0; 1024])).collect();
    for message in &flood {
        alice.receive(message.clone());
    }
    // A message that is kept somewhere shares its bytes with ours.
    let kept = flood.iter().filter(|message| !message.is_unique()).count();
    assert!((1..=2).contains(&kept), "{kept} messages");

    let mut a = Exchange::of(waiting, &alice, &alice_key, None);
    assert!(matches!(a.go_on(), Some(Err(Error::Protocol(_)))));
}
