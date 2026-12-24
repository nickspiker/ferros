//! photon_core against the stock Photon app's own code (the photon-messenger library), byte for byte.
//!
//! Ed25519 signatures are deterministic and these frames take their header time from the frame, so for the same key and inputs both sides must produce identical bytes; any difference is an interop break with a real phone. Each frame is also parsed by the other side.

use ed25519_dalek::{Signer, SigningKey};
use photon::crypto::chain as pchain;
use photon::network::fgtw::FgtwMessage;
use photon::types::DevicePubkey;
use photon_core::chain as cchain;
use photon_core::wire;
use std::net::SocketAddr;
use vsf::EagleTime;

const T: i64 = 1_420_000_000_000;

fn key() -> SigningKey {
    SigningKey::from_bytes(&[7u8; 32])
}

fn pk(k: &SigningKey) -> DevicePubkey {
    DevicePubkey::from_bytes(k.verifying_key().to_bytes())
}

#[test]
fn ping_matches() {
    let kp = fgtw::keys::Keypair::from_seed(&[7u8; 32]);
    let me = DevicePubkey::from_bytes(kp.public.to_bytes());
    let ask = wire::ping_ask(&kp.public.to_bytes(), T);
    let theirs = FgtwMessage::StatusPing { timestamp: T, sender_pubkey: me.clone(), provenance_hash: ask }.signed_bytes(&kp);
    let ours = wire::ping(&kp, T, &ask);
    assert_eq!(ours, theirs, "ping bytes");
    match FgtwMessage::from_vsf_bytes(&ours).expect("Photon parses our ping") {
        FgtwMessage::StatusPing { timestamp, provenance_hash, sender_pubkey } => assert_eq!((timestamp, provenance_hash, sender_pubkey), (T, ask, me)),
        m => panic!("Photon read our ping as {m:?}"),
    }
    match wire::parse(&theirs).expect("we parse Photon's ping") {
        wire::Frame::Ping { time, key, ask: a } => assert_eq!((time, key, a), (T, kp.public.to_bytes(), ask)),
        f => panic!("we read Photon's ping as {f:?}"),
    }
}

#[test]
fn pong_matches() {
    let kp = fgtw::keys::Keypair::from_seed(&[7u8; 32]);
    let me = DevicePubkey::from_bytes(kp.public.to_bytes());
    let ask = wire::ping_ask(&[9u8; 32], T - 5);
    let addr: SocketAddr = "192.168.1.50:4383".parse().unwrap();
    let obs = [192, 168, 1, 50, 0x11, 0x1F];
    let theirs = FgtwMessage::StatusPong { timestamp: T, responder_pubkey: me.clone(), provenance_hash: ask, observed_addr: Some(addr), sealed: None }.signed_bytes(&kp);
    let ours = wire::pong(&kp, T, &ask, Some(&obs));
    assert_eq!(ours, theirs, "pong bytes");
    match FgtwMessage::from_vsf_bytes(&ours).expect("Photon parses our pong") {
        FgtwMessage::StatusPong { observed_addr, provenance_hash, responder_pubkey, .. } => assert_eq!((observed_addr, provenance_hash, responder_pubkey), (Some(addr), ask, me)),
        m => panic!("Photon read our pong as {m:?}"),
    }
    // The tail-less pong the identity service answers with.
    let bare = wire::pong(&kp, T, &ask, None);
    match FgtwMessage::from_vsf_bytes(&bare).expect("Photon parses our bare pong") {
        FgtwMessage::StatusPong { observed_addr, provenance_hash, .. } => assert_eq!((observed_addr, provenance_hash), (None, ask)),
        m => panic!("Photon read our bare pong as {m:?}"),
    }
}

fn active() -> Vec<u8> {
    (0..8192).map(|i| (i * 7 + 3) as u8).collect()
}

#[test]
fn braid_matches() {
    let (pc, cc) = (pchain::Chain::from_bytes(&active()).unwrap(), cchain::Chain::from_bytes(&active()).unwrap());
    assert_eq!(pc.current_key(), cc.current_key());
    for prev in [&b""[..], b"the previous photon"] {
        let (ps, cs) = (pchain::derive_salt(prev, &pc), cchain::derive_salt(prev, &cc));
        assert_eq!(ps, cs, "salt");
        let (pscr, cscr) = (pchain::generate_scratch(&pc, &ps), cchain::generate_scratch(&cc, &cs));
        assert_eq!(pscr, cscr, "scratch pad");
        let msg = b"a photon body, any length at all \x00\x01\x02";
        let ct = pchain::encrypt_layers(msg, &pc, &pscr, &EagleTime::from_oscillations(T));
        assert_eq!(ct, cchain::encrypt_layers(msg, &cc, &cscr, T), "ciphertext");
        assert_eq!(cchain::decrypt_layers(&ct, &cc, cchain::CURRENT_KEY_INDEX, &cscr, T), msg.to_vec(), "we decrypt Photon's ciphertext");
    }
    assert_eq!(pchain::strand_value(T, b"strand"), cchain::strand_value(T, b"strand"), "braid-v2 strand value");
    let (mut pc, mut cc) = (pc, cc);
    let strands: [&[u8]; 2] = [b"their first", b"their second"];
    pc.advance(&EagleTime::from_oscillations(T + 1), b"ours", &strands);
    cc.advance(T + 1, b"ours", &strands);
    assert_eq!(pc.current_key(), cc.current_key(), "advance");
}
