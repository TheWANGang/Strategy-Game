//! The peer key and its challenge. The same tests run natively and on `wasm32`.

use crypto::peer_key::{
    Audience, Challenge, Error, Nonce, PeerId, PeerKey, Proof, StatementSignature,
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

/// The first test key of RFC 8032, section 7.1.
const SECRET: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
const PUBLIC: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";

fn from_hex<const N: usize>(hex: &str) -> [u8; N] {
    assert_eq!(hex.len(), N * 2);
    std::array::from_fn(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).expect("hex"))
}

fn key(seed: u8) -> PeerKey {
    PeerKey::from_bytes(&[seed; PeerKey::BYTES])
}

fn server(host: &str) -> Audience {
    Audience::Server { host: host.into() }
}

fn peer(verifier: &PeerKey, prover_fingerprint: u8, verifier_fingerprint: u8) -> Audience {
    Audience::Peer {
        verifier: verifier.id(),
        prover_fingerprint: [prover_fingerprint; 32],
        verifier_fingerprint: [verifier_fingerprint; 32],
    }
}

/// Ask `prover` for a proof, when the two sides describe the audience as given.
fn ask(prover: &PeerKey, asked: &Audience, answered: &Audience) -> Result<(), Error> {
    let challenge = Challenge::new(asked.clone()).expect("random bytes");
    let proof = prover.prove(&challenge.nonce(), answered);
    challenge.verify(&prover.id(), &proof)
}

#[test]
fn a_known_key_has_the_known_id() {
    let key = PeerKey::from_bytes(&from_hex(SECRET));
    assert_eq!(key.id().to_string(), PUBLIC);
    assert_eq!(PeerId::from_bytes(from_hex(PUBLIC)), Ok(key.id()));
}

#[test]
fn an_exported_key_loads_as_the_same_peer() {
    let key = PeerKey::generate().expect("random bytes");
    let loaded = PeerKey::from_bytes(&key.to_bytes());
    assert_eq!(loaded.id(), key.id());
    assert_eq!(PeerId::from_bytes(key.id().to_bytes()), Ok(key.id()));
}

#[test]
fn keys_and_nonces_are_random() {
    let [a, b] = [(); 2].map(|()| PeerKey::generate().expect("random bytes"));
    assert_ne!(a.id(), b.id());
    let [a, b] = [(); 2].map(|()| Challenge::new(server("a")).expect("random bytes"));
    assert_ne!(a.nonce(), b.nonce());
}

/// Computed with another implementation. If this fails, the signed message changed, and
/// peers with the old and the new version cannot check each other.
#[test]
fn the_signed_message_stays_the_same() {
    let prover = PeerKey::from_bytes(&from_hex(SECRET));
    let nonce = Nonce::from_bytes([1; Nonce::BYTES]);

    let proof = prover.prove(&nonce, &server("play.example.org:8443"));
    let expected = "43185baf418e7fa767b9da26b4c5340ca8d157ba3317d7c2976be073f265d5f8\
                    65bba410a13b161d3f74d0b889fcff98c4bba9762ccd3675a5cbb799f3f4e002";
    assert_eq!(proof.to_bytes(), from_hex(expected));

    let proof = prover.prove(&nonce, &peer(&key(7), 2, 3));
    let expected = "e44a29a94605e896ad1a524da81770fe64923d12c7f6cf44a9b8546d29325ede\
                    75a0951608dad5eabfbbd762780686c92f78b7e2991d4af1b3b5233dda1df20c";
    assert_eq!(proof.to_bytes(), from_hex(expected));
}

#[test]
fn a_correct_proof_is_accepted() {
    let (prover, verifier) = (key(1), key(2));
    for audience in [server("a.example"), peer(&verifier, 3, 4)] {
        assert_eq!(ask(&prover, &audience, &audience), Ok(()));
    }
    let upper = server("A.Example");
    assert_eq!(ask(&prover, &server("a.example"), &upper), Ok(()));
}

#[test]
fn a_proof_for_another_audience_is_refused() {
    let (prover, verifier) = (key(1), key(2));
    let refused = Err(Error::InvalidProof);

    let asked = server("a.example");
    for answered in [
        server("b.example"),
        server("a.example:8443"),
        peer(&verifier, 3, 4),
    ] {
        assert_eq!(ask(&prover, &asked, &answered), refused, "{answered:?}");
    }

    let asked = peer(&verifier, 3, 4);
    for answered in [
        peer(&key(5), 3, 4),
        peer(&verifier, 5, 4),
        peer(&verifier, 3, 5),
        peer(&verifier, 4, 3),
        server("a.example"),
    ] {
        assert_eq!(ask(&prover, &asked, &answered), refused, "{answered:?}");
    }
}

#[test]
fn a_proof_for_another_challenge_or_peer_is_refused() {
    let prover = key(1);
    let audience = server("a.example");
    let challenge = || Challenge::new(audience.clone()).expect("random bytes");
    let refused = Err(Error::InvalidProof);

    let old = prover.prove(&challenge().nonce(), &audience);
    assert_eq!(challenge().verify(&prover.id(), &old), refused);

    let asked = challenge();
    let proof = prover.prove(&asked.nonce(), &audience);
    assert_eq!(asked.verify(&key(2).id(), &proof), refused);

    let asked = challenge();
    let mut bytes = prover.prove(&asked.nonce(), &audience).to_bytes();
    bytes[0] ^= 1;
    assert_eq!(
        asked.verify(&prover.id(), &Proof::from_bytes(bytes)),
        refused
    );
}

/// An attacker claims to be the peer it connects to, and answers that peer's challenge by
/// sending it straight back.
#[test]
fn a_peer_cannot_be_made_to_answer_its_own_challenge() {
    let victim = key(1);
    let (victim_fingerprint, attacker_fingerprint) = (3, 4);

    let asked = peer(&victim, attacker_fingerprint, victim_fingerprint);
    let answered = peer(&victim, victim_fingerprint, attacker_fingerprint);
    assert_eq!(ask(&victim, &asked, &answered), Err(Error::InvalidProof));
}

#[test]
fn bytes_that_identify_nobody_are_refused() {
    // The neutral element, for which anybody can make signatures.
    let mut weak = [0; PeerId::BYTES];
    weak[0] = 1;
    // Not a point on the curve.
    let mut invalid = [0; PeerId::BYTES];
    invalid[0] = 2;
    for bytes in [weak, invalid] {
        assert_eq!(PeerId::from_bytes(bytes), Err(Error::InvalidPeerId));
    }
}

#[test]
fn debug_output_does_not_show_the_secret() {
    let key = PeerKey::from_bytes(&from_hex(SECRET));
    assert_eq!(format!("{key:?}"), "PeerKey { id: PeerId(d75a9801…), .. }");
}

#[test]
fn a_statement_belongs_to_its_author_context_and_text() {
    let author = key(1);
    let signature = author.sign_statement("votes", b"yes");
    let check = |id: PeerId, context: &str, statement: &[u8]| {
        id.verify_statement(context, statement, &signature)
    };
    assert_eq!(check(author.id(), "votes", b"yes"), Ok(()));
    for result in [
        check(key(2).id(), "votes", b"yes"),
        check(author.id(), "vote", b"syes"),
        check(author.id(), "votes", b"no"),
    ] {
        assert_eq!(result, Err(Error::InvalidSignature));
    }
    let read = StatementSignature::from_bytes(signature.to_bytes());
    assert_eq!(read, signature);
}

/// Otherwise a peer could be made to answer a challenge by signing a statement.
#[test]
fn a_statement_is_not_a_proof() {
    let prover = key(1);
    let audience = server("a");
    let challenge = Challenge::new(audience.clone()).expect("random bytes");
    // The bytes of the challenge, as the README describes them.
    let mut message = b"strategy-game/peer-key/v1\0\0".to_vec();
    message.extend(challenge.nonce().to_bytes());
    message.extend(prover.id().to_bytes());
    message.extend(b"a");
    let signature = prover.sign_statement("", &message);
    let proof = Proof::from_bytes(signature.to_bytes());
    assert_eq!(
        challenge.verify(&prover.id(), &proof),
        Err(Error::InvalidProof)
    );
}
