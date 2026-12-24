//! Build each frame, parse it back, and check the fields and the signature survive — the wire format is the contract with the stock Photon app, so a round trip that loses or mis-widths a field is a real interop break.

use photon_core::wire::*;

#[test]
fn ping_pong() {
    let k = fgtw::keys::Keypair::from_seed(&[7u8; 32]);
    let pk = k.public.to_bytes();
    let ask = ping_ask(&pk, 123_456);
    let bytes = ping(&k, 123_456, &ask);
    match parse(&bytes).expect("ping parses") {
        Frame::Ping { time, key, ask: a } => {
            assert_eq!(time, 123_456);
            assert_eq!(key, pk);
            assert_eq!(a, ask);
        }
        f => panic!("not a ping: {f:?}"),
    }

    // A pong echoes what the ping asked with, signed by the responder, with the observed address.
    let obs = [192, 168, 1, 50, 0x11, 0x17]; // 192.168.1.50:4375
    let pbytes = pong(&k, 200, &ask, Some(&obs));
    match parse(&pbytes).expect("pong parses") {
        Frame::Pong { ask: a, obs: o, key, .. } => {
            assert_eq!(a, ask);
            assert_eq!(key, pk);
            assert_eq!(o.as_deref(), Some(&obs[..]));
        }
        f => panic!("not a pong: {f:?}"),
    }
}

/// A ping whose bytes were changed after signing is no frame, and neither is the single-signature form of before 2026-12-22.
#[test]
fn a_ping_that_does_not_verify_is_nothing() {
    let k = fgtw::keys::Keypair::from_seed(&[7u8; 32]);
    let ask = [5u8; 32];
    let mut bytes = ping(&k, 123_456, &ask);
    let at = bytes.windows(32).position(|w| w == ask).expect("the ask is in the frame");
    bytes[at] ^= 1;
    assert!(parse(&bytes).is_none(), "a changed ask is refused");
    use ed25519_dalek::Signer;
    let old = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
    let hp = [9u8; 32];
    let before = vsf::VsfBuilder::new().creation_time_oscillations(1).provenance_hash(hp).signature_ed25519(old.verifying_key().to_bytes(), old.sign(&hp).to_bytes()).add_section("ping", vec![]).build().unwrap();
    assert!(parse(&before).is_none(), "the old form is not read");
}

#[test]
fn pt_ack_round_trip() {
    let datagram = b"some received datagram bytes";
    let pa = pt_ack(5, datagram);
    match parse(&pa).expect("pt_ack parses") {
        Frame::PtAck { hp } => assert_eq!(hp, *blake3::hash(datagram).as_bytes()),
        f => panic!("not a pt_ack: {f:?}"),
    }
}

#[test]
fn tampered_signature_fails() {
    let k = fgtw::keys::Keypair::from_seed(&[7u8; 32]);
    let good = ping(&k, 1, &[3u8; 32]);
    // Every byte flipped in turn: none leaves a frame that parses as a verified ping of the same content.
    for at in 0..good.len() {
        let mut bytes = good.clone();
        bytes[at] ^= 0xFF;
        if let Some(Frame::Ping { time, ask, key }) = parse(&bytes) {
            panic!("a ping with byte {at} flipped still verified (time {time}, ask {ask:?}, key {key:?})");
        }
    }
}
