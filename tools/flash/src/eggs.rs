//! A release's three eggs made (the publisher's side; owner, 2026-12-17: "keep the single blake but make sure the sig is not one egg", "same three eggs but the Spirix version"; 2026-12-18: "Three sigs on release builds, let's use the new spirix falcon").
//!
//! One seed holds all three keys, the seed keys/ferros.key.vsf already keeps under its label, so the key file gains nothing:
//! - **Ed25519**: the seed itself, the key every build already pins (ferros_kist::native `FERROS_KEY`).
//! - **SLH-DSA-SHA2-128s**: fgtw's developer derivation under the label (`{label}_SPHINCS_PLUS_v1`), the same hash-based key the label's kists are signed with.
//! - **FN-DSA-512 signed in Spirix arithmetic** (vsf's scheme 3): a lattice key of its own, from `{label}_FN_DSA_512_SPIRIX_v1`, signed with the Spirix signer (/mnt/Harbor/Code/fn-dsa-spirix, feature `flr_spirix`: no IEEE-754 arithmetic anywhere in the signing).
//!
//! The lattice key is never the label's IEEE Falcon key (`{label}_FALCON512_v1`, fgtw's): the two signers round differently, so one key signing one hashed point under both would publish two short vectors whose difference is a short vector of the secret lattice.
//! Another derivation domain makes it another key, and nothing but this file derives it.
//! Every egg is a function of the key and the message alone (the lattice signer's randomness is seeded from both), so signing a document twice gives the same bytes.

use fgtw::fleet::scheme;
use fgtw::pq::{FleetSigner, KeyBundle, SigningBundle};
use rand_chacha::rand_core::SeedableRng;
use rand_chacha::ChaCha12Rng;
use vsf::eggs::Egg;

/// The three secret halves of a release key.
pub struct Signer {
    /// The Ed25519 and SLH-DSA halves, as fgtw derives every developer key's (its IEEE Falcon half is derived with them and signs nothing here).
    base: SigningBundle,
    /// The Spirix lattice key, encoded as fn-dsa encodes a signing key and a verifying key.
    lattice_sk: Vec<u8>,
    lattice_vk: Vec<u8>,
}

impl Signer {
    /// The release key of `seed` under `label` (the key file's own: ferros_kist::secret `read`).
    pub fn derive(seed: &[u8; 32], label: &str) -> Signer {
        use fn_dsa_spirix::{sign_key_size, vrfy_key_size, KeyPairGenerator, KeyPairGenerator512, FN_DSA_LOGN_512};
        let mut rng = ChaCha12Rng::from_seed(blake3::derive_key(&format!("{label}_FN_DSA_512_SPIRIX_v1"), seed));
        let mut lattice_sk = vec![0u8; sign_key_size(FN_DSA_LOGN_512)];
        let mut lattice_vk = vec![0u8; vrfy_key_size(FN_DSA_LOGN_512)];
        // The generator's scratch is tens of KiB: on the heap, as fgtw keeps its own.
        let mut kg = Box::<KeyPairGenerator512>::default();
        kg.keygen(FN_DSA_LOGN_512, &mut rng, &mut lattice_sk, &mut lattice_vk);
        Signer { base: SigningBundle::developer(seed, label), lattice_sk, lattice_vk }
    }

    /// The Ed25519 public half: the key a release's header names.
    pub fn public(&self) -> [u8; 32] {
        self.base.keypair().public.to_bytes()
    }

    /// The three public halves: what a reader pins (ferros_kist::native `FERROS_BUNDLE` for the ferros key).
    pub fn bundle(&self) -> KeyBundle {
        let base = self.base.public();
        let half = |s: u8| base.pubkey(s).expect("a derived bundle holds every scheme").to_vec();
        KeyBundle::new_within(vec![(scheme::ED25519, half(scheme::ED25519)), (scheme::FN_DSA_512_SPIRIX, self.lattice_vk.clone()), (scheme::SPHINCS_PLUS, half(scheme::SPHINCS_PLUS))], scheme::MASK_SPIRIX).expect("three derived keys of their schemes' lengths")
    }

    /// The three eggs over `hash` (a document's file hash, `vsf::verification::sign_file_with`), in scheme order as the reserved slots are.
    pub fn eggs(&self, hash: &[u8; 32]) -> Vec<Egg> {
        let mut eggs = self.base.eggs(hash, (1 << scheme::ED25519) | (1 << scheme::SPHINCS_PLUS));
        eggs.push(self.lattice_egg(hash));
        eggs.sort_by_key(|e| e.scheme);
        eggs
    }

    /// The Spirix lattice egg over `msg`, its signing randomness seeded from the key and the message.
    #[inline(never)]
    fn lattice_egg(&self, msg: &[u8]) -> Egg {
        use fn_dsa_spirix::{signature_size, SigningKey, SigningKey512, DOMAIN_NONE, HASH_ID_RAW};
        let mut h = blake3::Hasher::new_derive_key("FERROS_FN_DSA_512_SPIRIX_SIGN_NONCE_v1");
        h.update(&self.lattice_sk);
        h.update(msg);
        let mut rng = ChaCha12Rng::from_seed(*h.finalize().as_bytes());
        // A key this file encoded: one that does not decode is this file's own mistake.
        let mut slot = Box::new(SigningKey512::decode(&self.lattice_sk));
        let sk = Option::as_mut(&mut *slot).expect("the derived lattice key decodes");
        let mut sig = vec![0u8; signature_size(sk.get_logn())];
        sk.sign(&mut rng, &DOMAIN_NONE, &HASH_ID_RAW, msg, &mut sig);
        Egg { scheme: scheme::FN_DSA_512_SPIRIX, sig }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Spirix signer's egg verifies under the reader's verifier (fgtw's, integer arithmetic), over many messages; a key's eggs are the same bytes every time; and the lattice key is not the label's IEEE Falcon key.
    #[test]
    fn the_spirix_eggs_verify_and_repeat() {
        let s = Signer::derive(&[7; 32], "FERROS_FLASH_EGGS_TEST");
        let bundle = s.bundle();
        assert_eq!(bundle.mask(), scheme::MASK_SPIRIX);
        assert_eq!(bundle.ed25519(), s.public());
        for n in 0..(1u32 << 8) {
            let msg = *blake3::hash(&n.to_le_bytes()).as_bytes();
            let egg = s.lattice_egg(&msg);
            assert!(fgtw::pq::verify_egg(scheme::FN_DSA_512_SPIRIX, &s.lattice_vk, &msg, &egg.sig), "message {n}");
            // Another message's egg does not pass for this one.
            let other = *blake3::hash(&(n + (1 << 8)).to_le_bytes()).as_bytes();
            assert!(!fgtw::pq::verify_egg(scheme::FN_DSA_512_SPIRIX, &s.lattice_vk, &other, &egg.sig), "message {n}");
        }
        let msg = [3u8; 32];
        let eggs = s.eggs(&msg);
        assert_eq!(eggs.iter().map(|e| e.scheme).collect::<Vec<_>>(), [scheme::ED25519, scheme::SPHINCS_PLUS, scheme::FN_DSA_512_SPIRIX]);
        assert!(fgtw::pq::verify_eggs(&eggs, &bundle, &msg, scheme::MASK_SPIRIX));
        assert!(Signer::derive(&[7; 32], "FERROS_FLASH_EGGS_TEST").eggs(&msg) == eggs);
        // Another label, another key; and the same label's IEEE Falcon key is another key too.
        assert_ne!(Signer::derive(&[7; 32], "FERROS_FLASH_EGGS_OTHER").lattice_vk, s.lattice_vk);
        assert_ne!(s.base.public().pubkey(scheme::FALCON512).unwrap(), &s.lattice_vk[..]);
    }
}
