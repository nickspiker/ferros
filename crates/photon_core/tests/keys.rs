//! The device's keys across the fleet's lattice move (join.rs `DeviceKeys`): which key signs is the chain's word, the Declare that moves it is signed by the Spirix bundle, and the turn is one way.

use fgtw::fleet::{scheme, MembershipBlob};
use fgtw::pq::{envelope_mask, verify_eggs, FleetSigner};
use photon_core::join::DeviceKeys;

const HP: [u8; 32] = [0x21; 32];
const SEED: [u8; 32] = [0x42; 32];

#[test]
fn the_chain_turns_the_keys_to_the_spirix_scheme_once() {
    let keys = DeviceKeys::derive(b"a ferros device's secret");
    let me = keys.device_pubkey();
    let msg = b"what a binding signs";

    // Before the move: the device declares its Falcon bundle, and the chain's word is Falcon.
    let mut blob = MembershipBlob::genesis(&keys, HP, &SEED, 100);
    blob.declare(&keys.declares_on(false), 150);
    assert_eq!(blob.fold().map(|m| m.len()), Ok(1));
    let falcon_mask = blob.declared_mask(&me);
    assert_eq!(falcon_mask, scheme::MASK_ALL);
    assert!(!keys.chain_says(&blob), "a chain that says Falcon turns nothing");
    assert!(!keys.lattice_now());
    assert_eq!(keys.public(), blob.declared_bundle(&me).unwrap());
    assert!(verify_eggs(&keys.eggs(msg, falcon_mask), &blob.declared_bundle(&me).unwrap(), msg, falcon_mask));
    assert_eq!(envelope_mask(&keys) & (1 << scheme::FN_DSA_512_SPIRIX), 0);
    let before = blob.clone();

    // The move: the Declare is signed by the Spirix bundle itself, while the keys still stand on Falcon.
    blob.declare(&keys.declares_on(true), 300);
    assert_eq!(blob.fold().map(|m| m.len()), Ok(1), "the moving Declare folds");
    let spirix_mask = blob.declared_mask(&me);
    assert_eq!(spirix_mask, scheme::MASK_SPIRIX);
    assert!(!keys.lattice_now(), "nothing turns until the chain that carries the Declare is held");

    // Holding that chain turns the keys, once.
    assert!(keys.chain_says(&blob));
    assert!(!keys.chain_says(&blob));
    assert!(keys.lattice_now());
    assert_eq!(keys.public(), blob.declared_bundle(&me).unwrap());
    assert_ne!(envelope_mask(&keys) & (1 << scheme::FN_DSA_512_SPIRIX), 0);
    // What the chain's readers check: eggs under the mask the chain now declares, against the bundle it now holds.
    assert!(verify_eggs(&keys.eggs(msg, spirix_mask), &blob.declared_bundle(&me).unwrap(), msg, spirix_mask));
    // What was signed before the turn no longer verifies against the chain, which is why a binding and a vouch are signed again.
    assert!(!verify_eggs(&keys.eggs(msg, falcon_mask), &blob.declared_bundle(&me).unwrap(), msg, spirix_mask));

    // An older copy of the chain arriving late does not turn the keys back.
    assert!(!keys.chain_says(&before));
    assert!(keys.lattice_now());

    // The device's next chain op, signed by these keys under the chain's mask, folds: a Declare again is one (its anchor, say).
    blob.declare_plated(&keys, 400, Some([7u8; 32]), fgtw::fleet::plate::FERROS);
    assert_eq!(blob.fold().map(|m| m.len()), Ok(1));
    assert_eq!(blob.declared_mask(&me), scheme::MASK_SPIRIX);
}

#[test]
fn a_chain_that_does_not_name_the_device_says_nothing() {
    let keys = DeviceKeys::derive(b"a ferros device's secret");
    let other = DeviceKeys::derive(b"another device");
    let mut blob = MembershipBlob::genesis(&other, HP, &SEED, 100);
    blob.declare(&other.declares_on(true), 150);
    assert!(!keys.chain_says(&blob));
    assert_eq!(keys.lattice_now(), fgtw::pq::LATTICE_MOVE);
}
