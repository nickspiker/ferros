//! Native code outside the kernel image (owner, 2026-12-04: "1's good with me. Build it!"; docs/FLASHER.md "Production images", docs/KISTS.md "System capsules"): a native capsule runs in a production build only when the ferros key signed it, the same key that signs the release.
//!
//! The signature is the one every system capsule already carries (ferros-bridge `capsule`, the release's own shape): one Ed25519 `ge` over the BLAKE3 of the whole file with its slot zeroed, the signer's key in the header as `ke`. A capsule is the ferros key's when that `ke` is [`FERROS_KEY`] and the signature verifies over its bytes; nothing is added to the format.
//! The kernel checks it when a capsule is stored thru the install door (and on every store in a development build, said on the console) and again at every launch; the installer checks it before it sends one.
//! A development build runs native code signed by any key (the bench stores its own builds all day) and says which it was.
//!
//! **Native kists, the owner's interim choice (2026-12-07: "For now let's make it work, which means we sign it with the key.")**: a native capsule carrying a `kist` section runs in production only when the ferros key's signature covers it, either as its own developer signature (a kist the ferros key signed, Kuaha) or as a [warrant](warrant_check): a small document the ferros key signs naming the capsule's BLAKE3, published beside it on kists.fgtw.org ([`warrant_path`]).
//! This bypasses the mask and the sandbox checker for exactly those kists: their code runs unchecked with the device's whole trust in the ferros key's word, until std apps build masked (SANDBOX.md "Masked std apps"), when this goes.
//! A developer-signed native kist without a warrant stays refused in production, and masked kists are unchanged.
//! One rule ([`rule`]) for the kernel's stow and every launch, the kists process's fetch, the installer and the publish (tools/kistcat `warrant`).
//! The capsule is not changed: a second signature inside it would change bytes the developer's eggs cover, so the warrant stands beside it and the person's list keeps naming the same BLAKE3.

use vsf::file_format::VsfHeader;
use vsf::types::VsfType;

/// The ferros key's Ed25519 public half: keys/ferros.pub, the public half of keys/ferros.key.vsf (the owner's, made 2026-11-10; its seed never leaves keys/).
/// The same key signs the release (tools/flash release.rs `FERROS_PUB` is this constant) and every capsule ferros-bridge builds by default.
pub const FERROS_KEY: [u8; 32] = [
    0x3b, 0x47, 0x2b, 0x69, 0x72, 0x36, 0x9e, 0x17, 0x9f, 0x7d, 0xfe, 0x0e, 0x7b, 0xb9, 0xeb, 0xbf, 0x6d, 0xe0, 0xe8, 0xd4, 0x1b, 0xfd, 0x78, 0xbb, 0xce, 0xa4, 0x63, 0x24, 0xed, 0x3c, 0xb8, 0x0d,
];

/// The ferros key's public bundle (`fgtw::pq::KeyBundle::to_bytes`), the three keys a release's eggs are checked against (`update::signed_by`; owner, 2026-12-17: "keep the single blake but make sure the sig is not one egg"): Ed25519 ([`FERROS_KEY`]), SLH-DSA-SHA2-128s and FN-DSA-512 signed in Spirix arithmetic (vsf's scheme 3).
/// The two post-quantum halves are derived from the same seed in keys/ferros.key.vsf under its label (tools/flash eggs.rs), so the key file holds nothing new; the SLH-DSA half is the one the ferros project's kists already carry.
/// Pinned 2026-12-18 on the owner's word ("approved for the ferros key work"): `ferros-flash release bundle <key>` printed these bytes, and nothing was signed.
pub const FERROS_BUNDLE: &[u8] = &[
    0x03, 0x00, 0x20, 0x00, 0x3b, 0x47, 0x2b, 0x69, 0x72, 0x36, 0x9e, 0x17, 0x9f, 0x7d, 0xfe, 0x0e, 0x7b, 0xb9, 0xeb, 0xbf, 0x6d, 0xe0, 0xe8, 0xd4, 0x1b, 0xfd, 0x78, 0xbb, 0xce, 0xa4, 0x63, 0x24,
    0xed, 0x3c, 0xb8, 0x0d, 0x02, 0x20, 0x00, 0xd0, 0x60, 0x21, 0x6e, 0x6b, 0xfa, 0xa4, 0x5c, 0xdc, 0xaa, 0x05, 0xae, 0x0f, 0xe3, 0xde, 0x1b, 0xbf, 0x15, 0xde, 0x79, 0x33, 0x13, 0x2f, 0xe4, 0xfe,
    0x7a, 0xcc, 0x0b, 0xfe, 0x98, 0xee, 0x33, 0x03, 0x81, 0x03, 0x09, 0x8d, 0xd2, 0xea, 0x39, 0xe9, 0x4a, 0x34, 0x01, 0x97, 0xad, 0x10, 0x40, 0xc9, 0x3d, 0x5b, 0x81, 0x85, 0xcb, 0xea, 0xd1, 0x98,
    0x79, 0x98, 0xb5, 0x98, 0x55, 0x89, 0x8f, 0xbd, 0xd7, 0xa5, 0x60, 0x68, 0x38, 0xb4, 0x11, 0x04, 0xe0, 0xda, 0xe8, 0x34, 0x74, 0xd0, 0x45, 0x4e, 0xd7, 0x2b, 0x0d, 0x05, 0x46, 0x8a, 0xac, 0xa7,
    0x77, 0x88, 0x91, 0x5a, 0x54, 0xee, 0xa3, 0x84, 0x84, 0x3e, 0x02, 0x19, 0x5d, 0xc4, 0x6c, 0x94, 0x1a, 0xb7, 0xc2, 0xf6, 0x3a, 0xe7, 0x4c, 0x88, 0x86, 0x24, 0xab, 0x45, 0x8f, 0x7a, 0xaf, 0x9c,
    0x2e, 0xff, 0xc2, 0x24, 0x65, 0xb1, 0x91, 0xa0, 0x2e, 0xf9, 0x30, 0x04, 0x5d, 0x62, 0x22, 0x5c, 0x85, 0x4a, 0xa8, 0xaf, 0x2e, 0x98, 0x1e, 0x67, 0xf9, 0x56, 0xa7, 0x43, 0x5b, 0x4f, 0x31, 0x42,
    0x22, 0xb1, 0x5e, 0x9e, 0x50, 0x6b, 0xfa, 0x14, 0x1f, 0x4e, 0xc8, 0xeb, 0x5a, 0xad, 0x0d, 0xa2, 0x5a, 0xab, 0xcd, 0x65, 0xbf, 0xb6, 0x33, 0x72, 0x17, 0x94, 0x1b, 0x14, 0xba, 0x3b, 0x62, 0xa5,
    0x06, 0xba, 0x2e, 0x48, 0x59, 0xbe, 0x2a, 0x91, 0x8a, 0x7e, 0xc9, 0x89, 0xad, 0x07, 0x61, 0x6b, 0x20, 0xd8, 0xb1, 0xf3, 0xd2, 0x95, 0x02, 0x96, 0xb8, 0x58, 0x9b, 0x94, 0x98, 0xd5, 0x6c, 0x98,
    0x81, 0x52, 0x1a, 0x9e, 0xca, 0xdd, 0xfe, 0x42, 0x4b, 0x0d, 0xa9, 0x52, 0x95, 0x6a, 0x3e, 0x53, 0x91, 0xd8, 0xf4, 0x0c, 0x36, 0x00, 0x46, 0x6e, 0x08, 0x77, 0xd1, 0xed, 0x1e, 0xbc, 0x2c, 0x23,
    0x46, 0x18, 0x5c, 0x69, 0x08, 0x00, 0xc0, 0xa5, 0xfc, 0x74, 0x06, 0xbd, 0xdb, 0x87, 0xb8, 0x04, 0x14, 0x80, 0xd2, 0x91, 0x12, 0xb2, 0xca, 0x69, 0x43, 0x6f, 0x9c, 0x1d, 0x10, 0x9b, 0x54, 0x6a,
    0x5a, 0x5d, 0x87, 0xc4, 0xf1, 0x42, 0x55, 0x11, 0x01, 0xd4, 0xa5, 0xf9, 0x75, 0x91, 0xe1, 0xcc, 0x52, 0xe9, 0x61, 0x9a, 0x0f, 0x82, 0x5f, 0x53, 0x01, 0xa0, 0xc5, 0x88, 0x9f, 0x68, 0x17, 0xb4,
    0x05, 0x61, 0x52, 0x7b, 0x58, 0x79, 0xdb, 0x95, 0xea, 0xb4, 0x7c, 0xc0, 0xf3, 0xe9, 0x76, 0x6d, 0x91, 0x84, 0xcb, 0x28, 0x71, 0xe3, 0x3c, 0x11, 0xe3, 0x45, 0xeb, 0x45, 0x0c, 0xe1, 0x44, 0xad,
    0xd6, 0x10, 0xd6, 0xd5, 0xbc, 0xa4, 0xf4, 0x1e, 0x83, 0x4a, 0xc6, 0x9a, 0x40, 0x81, 0xe1, 0x1e, 0xeb, 0xa4, 0xb5, 0x7d, 0x0f, 0x68, 0x43, 0xf7, 0x4c, 0x39, 0x88, 0x91, 0x96, 0x17, 0x79, 0x88,
    0x89, 0x3f, 0xb6, 0x8a, 0xdf, 0x24, 0x9e, 0x0a, 0xb8, 0x56, 0x8b, 0x4b, 0x78, 0xd5, 0xac, 0x2a, 0xb3, 0xc0, 0x9e, 0x52, 0x2c, 0x00, 0x5d, 0x23, 0x1d, 0xe9, 0xa4, 0xe5, 0x71, 0xae, 0x09, 0x0a,
    0x77, 0xc6, 0xb1, 0x26, 0xbe, 0x65, 0x41, 0x36, 0x04, 0x54, 0x24, 0x23, 0x27, 0x6f, 0x67, 0xb0, 0x50, 0xcd, 0x38, 0xaa, 0xaf, 0x34, 0xf7, 0x46, 0x09, 0xb5, 0x1d, 0x23, 0x01, 0x26, 0xef, 0xc9,
    0x3b, 0xf2, 0x82, 0x62, 0xe7, 0x5a, 0xf2, 0x2a, 0x70, 0x68, 0x33, 0x44, 0xf2, 0x2e, 0x70, 0xe9, 0xd7, 0x81, 0xa6, 0x39, 0x7a, 0x32, 0x34, 0xc8, 0x5c, 0xc1, 0x7f, 0x78, 0x9d, 0x76, 0x94, 0xe5,
    0xa6, 0xcb, 0x7c, 0x9b, 0x90, 0x6f, 0xe5, 0x50, 0x67, 0xb1, 0x77, 0x01, 0x01, 0xc6, 0x8b, 0x96, 0xd6, 0x15, 0x71, 0x5b, 0x4b, 0xc2, 0x0c, 0xae, 0x28, 0x68, 0xde, 0xb2, 0x88, 0xee, 0xa8, 0xae,
    0x91, 0x0c, 0x46, 0xb4, 0x9d, 0x48, 0x24, 0x81, 0x95, 0x75, 0x6b, 0x15, 0x99, 0xb6, 0x70, 0x8f, 0xaa, 0xfa, 0x63, 0xf6, 0x5b, 0x1a, 0x16, 0xc7, 0x35, 0x4e, 0x8e, 0x23, 0xde, 0x9c, 0x34, 0x86,
    0xcc, 0x49, 0x68, 0xa7, 0x86, 0xfa, 0x79, 0x42, 0x4e, 0x17, 0xb5, 0x4e, 0xf6, 0xc5, 0xaa, 0xa9, 0x8a, 0x06, 0x22, 0x43, 0x69, 0x7f, 0x92, 0x59, 0xbe, 0xe2, 0x00, 0xc4, 0x02, 0x09, 0x8c, 0x29,
    0xea, 0x2e, 0x52, 0x85, 0xbd, 0x4a, 0x37, 0x9c, 0x4c, 0x25, 0x05, 0x04, 0x55, 0xec, 0x85, 0xfb, 0xa7, 0x7d, 0xbd, 0x0c, 0xc3, 0xd0, 0xa5, 0x98, 0x34, 0x5c, 0x22, 0xdb, 0x1e, 0xec, 0xe1, 0xb7,
    0xe6, 0x9e, 0x95, 0x0e, 0x55, 0x50, 0x2e, 0x58, 0x61, 0xb1, 0x5b, 0xea, 0x57, 0x15, 0x4a, 0x01, 0x8a, 0x09, 0x99, 0xe4, 0xc9, 0x39, 0x5d, 0xd5, 0x9f, 0xdc, 0x76, 0x67, 0x14, 0x7e, 0x8c, 0xaa,
    0x24, 0xf4, 0x3e, 0xf1, 0xbc, 0x94, 0x50, 0x62, 0x4b, 0xb8, 0x36, 0xa5, 0xe9, 0x53, 0x3e, 0x72, 0xb7, 0x78, 0x40, 0x88, 0x0f, 0x21, 0x3b, 0x6b, 0x9d, 0x62, 0x1a, 0xc8, 0x6b, 0x77, 0xd6, 0x95,
    0x0b, 0xb7, 0x16, 0x7b, 0x26, 0x25, 0x95, 0x85, 0x91, 0x17, 0xcf, 0x50, 0xc3, 0xf6, 0x6e, 0xad, 0xe7, 0x49, 0xe6, 0x50, 0xf2, 0x87, 0xfc, 0x4f, 0xf9, 0x72, 0xf8, 0xed, 0x0e, 0xc3, 0xd5, 0xb0,
    0xb1, 0x6e, 0x2a, 0x31, 0x31, 0xd2, 0xaa, 0xdb, 0x6f, 0xd1, 0x86, 0xac, 0x09, 0xab, 0xa2, 0x41, 0xd1, 0x4c, 0x07, 0x06, 0xaf, 0xb5, 0xa0, 0x95, 0x7e, 0x3d, 0x28, 0x28, 0x93, 0xa5, 0x7e, 0x66,
    0x2c, 0x4d, 0x73, 0xa6, 0xeb, 0x48, 0x57, 0xe2, 0xaa, 0xaa, 0x0a, 0x17, 0x26, 0x7a, 0xc9, 0x2d, 0x65, 0xf2, 0x60, 0xee, 0x24, 0xa4, 0xa7, 0xde, 0x36, 0x7b, 0xe6, 0x16, 0xb7, 0x22, 0xb3, 0x71,
    0x57, 0x88, 0x22, 0x13, 0xee, 0xa1, 0x72, 0x28, 0x9c, 0x12, 0xc8, 0x8f, 0x08, 0xc1, 0x88, 0xd9, 0x09, 0x5d, 0x5c, 0x39, 0x98, 0xa5, 0xa2, 0x9f, 0x08, 0x6c, 0x14, 0x36, 0xd3, 0x0d, 0x2e, 0xf9,
    0x89, 0x1d, 0x99, 0xab, 0x38, 0x9e, 0x2f, 0x15, 0x25, 0x59, 0x14, 0xfd, 0x32, 0x24, 0xc2, 0x9c, 0x63, 0xe3, 0xc5, 0xa1, 0xef, 0x67, 0x63, 0x0b, 0x01, 0xd8, 0xb8, 0xac, 0x05, 0x9e, 0x63, 0x93,
    0x01, 0x51, 0xf0, 0x27, 0x10, 0x24, 0xf8, 0x38, 0x7b, 0xc6, 0xc6, 0xc3, 0x82, 0xf6, 0xa5, 0x8a, 0xb2, 0x88, 0x17, 0xd2, 0x30, 0xdd, 0x68, 0x2d, 0x63, 0x57, 0x31, 0x13, 0x85, 0x21, 0xbe, 0xda,
    0x8a, 0x03, 0x0a, 0x1a, 0x6e, 0x98, 0x94, 0x5e, 0xb4, 0x54, 0x9d, 0x01, 0x37, 0xaf, 0xe3, 0xa4, 0x81, 0xca, 0x9e, 0xb5, 0x65, 0x32, 0x48, 0x46, 0x58, 0x6a, 0x5a, 0xe8, 0x70, 0xa8, 0xea, 0x62,
    0x4a, 0x8c, 0x48, 0x92, 0x39, 0x5d, 0x6d, 0x06, 0x82, 0x6d, 0x4f, 0x66, 0xeb, 0x96, 0x1a, 0xbb, 0x1b, 0x7a, 0x26, 0xeb, 0x3c, 0x2b, 0xa3, 0x60, 0xd0, 0xe5, 0x9d, 0x78, 0x41, 0x11, 0xd4, 0xb0,
    0x68, 0x04, 0x04, 0x13, 0xdc, 0xdf, 0x6f, 0xc1, 0xde, 0xf8, 0x4e,
];

/// [`FERROS_BUNDLE`] read.
/// A pin that does not decode, holds another Ed25519 key than [`FERROS_KEY`] or lacks a scheme is our own mistake in this file, so it panics (`the_pin_is_the_ferros_key` holds it before any build ships).
#[cfg(feature = "native")]
pub fn ferros_bundle() -> fgtw::pq::KeyBundle {
    use fgtw::fleet::scheme::MASK_SPIRIX;
    let b = fgtw::pq::KeyBundle::from_bytes_within(FERROS_BUNDLE, MASK_SPIRIX).expect("the pinned ferros bundle decodes");
    assert!(b.ed25519() == FERROS_KEY && b.mask() == MASK_SPIRIX, "the pinned ferros bundle is the ferros key's three halves");
    b
}

/// What a stored value is, read from its header alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Not a capsule: no VSF header, or no code section (a firmware piece, a settings document).
    Other,
    /// Masked code (a `masked` section): sealed at install, never run on a signature alone.
    Masked,
    /// Native code (an `aarch64` section and no `masked` one).
    Native,
}

/// What the rule found for native code it lets run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Signed by the ferros key, the signature verified over its bytes.
    Ferros,
    /// A native kist signed by its developer, its BLAKE3 named by a warrant the ferros key signed (the owner's interim choice of 2026-12-07, the module's words above).
    Warranted,
    /// Signed by another key (its Ed25519 public half): a development build runs it, a production build never gets here.
    Other([u8; 32]),
}

/// The kind of a value, by its header's section names (as the kernel's `locate_code` finds its code).
pub fn kind(value: &[u8]) -> Kind {
    let Ok((h, _)) = VsfHeader::decode(value) else { return Kind::Other };
    if h.fields.iter().any(|f| f.name == "masked") {
        Kind::Masked
    } else if h.fields.iter().any(|f| f.name == "aarch64") {
        Kind::Native
    } else {
        Kind::Other
    }
}

/// The Ed25519 key a capsule's header names as its signer, read from its first bytes alone (the kernel's stow decides there whether to read on: a native kist the ferros key signed as its developer, Kuaha, needs no warrant). A claim only: the gate verifies it before anything runs.
pub fn signer(value: &[u8]) -> Option<[u8; 32]> {
    match VsfHeader::decode(value).ok()?.0.signer_pubkey {
        Some(VsfType::ke(k)) => k[..].try_into().ok(),
        _ => None,
    }
}

/// The rule over a native capsule whose signature by `signer` was already verified over its bytes (the kernel's gate at a launch): a production build runs it only when `signer` is the ferros key, or when it is a kist and `warranted`.
/// `warranted`: the ferros key's warrant for this capsule's BLAKE3 verified ([`warrant_check`]), at a stow from the warrant itself and at a launch from the seal the kernel made only after that check (kernel process.rs `stow_check`, `spawn_kist`).
pub fn rule(signer: &[u8; 32], capsule: &[u8], production: bool, warranted: bool) -> Result<Verdict, &'static str> {
    rule_for(signer, capsule, production, warranted, &FERROS_KEY)
}

/// `rule` with `key` as the one production trusts (the tests stand a key of their own in for the ferros key, whose seed they never hold).
fn rule_for(signer: &[u8; 32], capsule: &[u8], production: bool, warranted: bool, key: &[u8; 32]) -> Result<Verdict, &'static str> {
    // The ferros key's own signature covers every byte, kist or not.
    if signer == key {
        return Ok(Verdict::Ferros);
    }
    let kist = VsfHeader::decode(capsule).map_err(|_| "the capsule's header does not decode")?.0.fields.iter().any(|f| f.name == "kist");
    // A warrant is a kist's alone (the interim choice is for kists): a system capsule is the ferros key's own or nothing in production.
    if kist && warranted {
        Ok(Verdict::Warranted)
    } else if production && kist {
        Err("a native kist the ferros key has not signed: no warrant names it")
    } else if production {
        Err("native code not signed by the ferros key")
    } else {
        Ok(Verdict::Other(*signer))
    }
}

/// The whole check of a native capsule (the store thru the install door, the installer, the publish): its signer read from its header, the ferros key's signature verified over every byte, a warrant when one is given checked against the capsule's BLAKE3 (and then the developer's own signature verified too), then `rule`.
/// A capsule claiming another key with no warrant is not verified here: a production build refuses it outright, and a development build's gate verifies it at launch.
#[cfg(feature = "native")]
pub fn check(capsule: &[u8], warrant: Option<&[u8]>, production: bool) -> Result<Verdict, &'static str> {
    check_for(capsule, warrant, production, &FERROS_KEY)
}

#[cfg(feature = "native")]
fn check_for(capsule: &[u8], warrant: Option<&[u8]>, production: bool, key: &[u8; 32]) -> Result<Verdict, &'static str> {
    let (h, _) = VsfHeader::decode(capsule).map_err(|_| "the capsule's header does not decode")?;
    let signer: [u8; 32] = match &h.signer_pubkey {
        Some(VsfType::ke(k)) if k.len() == 32 => k[..].try_into().unwrap(),
        _ => return Err("the capsule names no Ed25519 signer"),
    };
    // A plain `ge` (a system capsule) or a kist's egg list (`gm`), whose Ed25519 egg vsf's verifier checks.
    if !matches!(h.signature, Some(VsfType::ge(_) | VsfType::gm(_))) {
        return Err("the capsule carries no Ed25519 signature");
    }
    if signer == *key && vsf::verification::verify_file_signature(capsule) != Ok(true) {
        return Err("the ferros key's signature does not verify over its bytes");
    }
    let warranted = match warrant {
        Some(w) => {
            warrant_for(w, blake3::hash(capsule).as_bytes(), key)?;
            if vsf::verification::verify_file_signature(capsule) != Ok(true) {
                return Err("the developer's signature does not verify over its bytes");
            }
            true
        }
        None => false,
    };
    rule_for(&signer, capsule, production, warranted, key)
}

/// A warrant's one section, and its one field: the capsule's BLAKE3 (`hb`), the address every host and the person's list name it by.
pub const WARRANT: &str = "native_kist_warrant";
const WARRANT_CAPSULE: &str = "capsule";

/// A warrant's path on kists.fgtw.org by its capsule's BLAKE3, beside the capsule and its entry: `/capsules/<blake3>.warrant.vsf`.
pub fn warrant_path(capsule: &[u8; 32]) -> alloc::string::String {
    let mut p = alloc::string::String::from("/capsules/");
    for b in capsule {
        p.push_str(&alloc::format!("{b:02x}"));
    }
    p.push_str(".warrant.vsf");
    p
}

/// A warrant unsigned, stamped `made` (Eagle oscillations), its header naming `signer` with an empty Ed25519 slot: the publish signs it with the ferros key's seed (`vsf::verification::sign_file`), as a system capsule is signed.
pub fn warrant_unsigned(signer: &[u8; 32], capsule: &[u8; 32], made: i64) -> Result<alloc::vec::Vec<u8>, alloc::string::String> {
    let mut s = vsf::file_format::VsfSection::new(WARRANT);
    s.add_field(WARRANT_CAPSULE, VsfType::hb(capsule.to_vec()));
    vsf::VsfBuilder::new().creation_time_oscillations(made).signature_ed25519(*signer, [0; 64]).add_section_direct(s).build()
}

/// A warrant checked for `capsule` (its BLAKE3): a complete VSF file whose header names the ferros key, its Ed25519 signature verified over the whole file, and its one section naming exactly that capsule.
/// The same verification a system capsule's signature gets, over a document that names the capsule by a hash covering every byte of it.
#[cfg(feature = "native")]
pub fn warrant_check(warrant: &[u8], capsule: &[u8; 32]) -> Result<(), &'static str> {
    warrant_for(warrant, capsule, &FERROS_KEY)
}

#[cfg(feature = "native")]
fn warrant_for(warrant: &[u8], capsule: &[u8; 32], key: &[u8; 32]) -> Result<(), &'static str> {
    let (h, _) = VsfHeader::decode(warrant).map_err(|_| "the warrant is not a VSF file")?;
    if !matches!(&h.signer_pubkey, Some(VsfType::ke(k)) if k[..] == key[..]) {
        return Err("the warrant is not signed by the ferros key");
    }
    if !matches!(h.signature, Some(VsfType::ge(_))) {
        return Err("the warrant carries no Ed25519 signature");
    }
    if vsf::verification::verify_file_signature(warrant) != Ok(true) {
        return Err("the ferros key's signature does not verify over the warrant");
    }
    let s = crate::section(warrant, WARRANT)?.ok_or("no native_kist_warrant section")?;
    let named = s.get_field(WARRANT_CAPSULE).and_then(|f| f.values.iter().find_map(|v| if let VsfType::hb(b) = v { Some(b.as_slice()) } else { None }));
    if named != Some(&capsule[..]) {
        return Err("the warrant names another capsule");
    }
    Ok(())
}

/// The modes a native kist's seal is made and checked with (kernel `stow_check`, `spawn_kist`): its code's whole length as the span, no fixed mode, no BTI; the seal's masked flag false keeps it apart from every masked seal.
pub fn seal_modes(code_len: usize) -> crate::seal::Modes {
    crate::seal::Modes { text_len: code_len, fixed: 0, bti: false }
}

/// The first four bytes of a key, G# hex, for the console's words.
pub fn key_words(key: &[u8; 32]) -> alloc::string::String {
    alloc::format!("G#{:02X}{:02X}{:02X}{:02X}", key[0], key[1], key[2], key[3])
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use vsf::file_format::VsfSection;

    /// The pinned bundle is the ferros key's three halves in their one encoding: `ferros_bundle` panics on any other.
    #[test]
    fn the_pin_is_the_ferros_key() {
        let b = ferros_bundle();
        assert_eq!(b.ed25519(), FERROS_KEY);
        assert_eq!(b.mask(), fgtw::fleet::scheme::MASK_SPIRIX);
        assert_eq!(b.to_bytes(), FERROS_BUNDLE);
    }

    /// A native capsule as ferros-bridge `capsule` builds one: section `aarch64` with its `code`, signed with `seed`'s Ed25519 key over the whole file.
    fn capsule(seed: &[u8; 32], extra: Option<VsfSection>) -> Vec<u8> {
        let public = ed25519_dalek::SigningKey::from_bytes(seed).verifying_key().to_bytes();
        let mut s = VsfSection::new("aarch64");
        s.add_field("code", VsfType::v(b'b', (0..1u32 << 10).map(|i| (i * 7) as u8).collect()));
        let mut b = vsf::VsfBuilder::new().add_section_direct(s);
        if let Some(e) = extra {
            b = b.add_section_direct(e);
        }
        let unsigned = b.signature_ed25519(public, [0; 64]).build().unwrap();
        vsf::verification::sign_file(unsigned, seed).unwrap()
    }

    /// A native kist: the capsule with a `kist` section, as a developer signs one.
    fn kist(seed: &[u8; 32]) -> Vec<u8> {
        let mut k = VsfSection::new("kist");
        k.add_field("name", VsfType::a(vsf::Ascii::checked("name", "Photon")));
        capsule(seed, Some(k))
    }

    /// A warrant for `c` signed with `seed`, as tools/kistcat `warrant` makes one.
    fn warrant(seed: &[u8; 32], c: &[u8]) -> Vec<u8> {
        let public = ed25519_dalek::SigningKey::from_bytes(seed).verifying_key().to_bytes();
        let unsigned = warrant_unsigned(&public, blake3::hash(c).as_bytes(), 1).unwrap();
        vsf::verification::sign_file(unsigned, seed).unwrap()
    }

    /// A test key standing in for the ferros key (`check_for`), whose seed no test holds.
    const TEST_SEED: [u8; 32] = [7; 32];
    /// A developer's key, not the trusted one.
    const DEV_SEED: [u8; 32] = [9; 32];

    fn ours() -> [u8; 32] {
        ed25519_dalek::SigningKey::from_bytes(&TEST_SEED).verifying_key().to_bytes()
    }

    #[test]
    fn kinds() {
        let c = capsule(&TEST_SEED, None);
        assert_eq!(kind(&c), Kind::Native);
        assert_eq!(kind(b"not vsf at all"), Kind::Other);
        let mut m = VsfSection::new("masked");
        m.add_field("code", VsfType::v(b'b', alloc::vec![0; 16]));
        let masked = vsf::VsfBuilder::new().add_section_direct(m).build().unwrap();
        assert_eq!(kind(&masked), Kind::Masked);
    }

    /// The check over a capsule signed by the trusted key (the test key standing in for the ferros key): verified; a byte changed anywhere and it is refused; signed by any other key and production refuses it while development names its key.
    #[test]
    fn verify_refuse_tamper() {
        let ours = ours();
        let c = capsule(&TEST_SEED, None);
        assert_eq!(check_for(&c, None, true, &ours), Ok(Verdict::Ferros));
        assert_eq!(check_for(&c, None, false, &ours), Ok(Verdict::Ferros));
        // Every byte is covered: one bit of the code changed and the signature no longer holds, in either build.
        let mut t = c.clone();
        let at = t.len() - 1 - (1 << 8);
        t[at] ^= 1;
        assert_eq!(check_for(&t, None, true, &ours), Err("the ferros key's signature does not verify over its bytes"));
        assert_eq!(check_for(&t, None, false, &ours), Err("the ferros key's signature does not verify over its bytes"));
        // The real key: this capsule is not the ferros key's, so production refuses it and development names its signer.
        assert_eq!(check(&c, None, true), Err("native code not signed by the ferros key"));
        assert_eq!(check(&c, None, false), Ok(Verdict::Other(ours)));
        // At a launch (the gate verified already): the same rule by the signer alone.
        assert_eq!(rule(&ours, &c, true, false), Err("native code not signed by the ferros key"));
        assert_eq!(rule(&FERROS_KEY, &c, true, false), Ok(Verdict::Ferros));
    }

    /// The table of the owner's interim choice (2026-12-07), in a production build: a native kist the ferros key's signature covers is accepted (its warrant beside a developer's signature, or the ferros key as its developer); a developer-only native kist is refused; a warrant for other bytes, a capsule changed under its warrant, a warrant changed or signed by another key are refused; a warrant never lifts a system capsule; a development build runs them all, naming which.
    #[test]
    fn the_warrant_table() {
        let ours = ours();
        let developer = ed25519_dalek::SigningKey::from_bytes(&DEV_SEED).verifying_key().to_bytes();
        let k = kist(&DEV_SEED);
        let w = warrant(&TEST_SEED, &k);
        // Warranted: accepted at the stow (the warrant itself) and at a launch (the seal made after that check).
        assert_eq!(check_for(&k, Some(&w), true, &ours), Ok(Verdict::Warranted));
        assert_eq!(rule_for(&developer, &k, true, true, &ours), Ok(Verdict::Warranted));
        // Developer-signed only: refused in production at the stow and at a launch.
        assert_eq!(check_for(&k, None, true, &ours), Err("a native kist the ferros key has not signed: no warrant names it"));
        assert_eq!(rule_for(&developer, &k, true, false, &ours), Err("a native kist the ferros key has not signed: no warrant names it"));
        // The ferros key as the kist's own developer (Kuaha): its signature covers every byte, no warrant needed.
        let fk = kist(&TEST_SEED);
        assert_eq!(check_for(&fk, None, true, &ours), Ok(Verdict::Ferros));
        // A warrant for another capsule (another build of the same kist).
        let other = kist(&[11; 32]);
        assert_eq!(check_for(&k, Some(&warrant(&TEST_SEED, &other)), true, &ours), Err("the warrant names another capsule"));
        // The capsule changed after it was warranted: its BLAKE3 is no longer the one named.
        let mut t = k.clone();
        let at = t.len() - 1 - (1 << 8);
        t[at] ^= 1;
        assert_eq!(check_for(&t, Some(&w), true, &ours), Err("the warrant names another capsule"));
        // The warrant changed: its signature no longer holds.
        let mut tw = w.clone();
        let last = tw.len() - 2;
        tw[last] ^= 1;
        assert!(check_for(&k, Some(&tw), true, &ours).is_err());
        // A warrant signed by any other key (the developer's own, a stranger's): refused.
        assert_eq!(check_for(&k, Some(&warrant(&DEV_SEED, &k)), true, &ours), Err("the warrant is not signed by the ferros key"));
        // A warrant claiming the ferros key but signed by another: refused, the claim verified.
        let forged = vsf::verification::sign_file(warrant_unsigned(&ours, blake3::hash(&k).as_bytes(), 1).unwrap(), &DEV_SEED).unwrap();
        assert_eq!(check_for(&k, Some(&forged), true, &ours), Err("the ferros key's signature does not verify over the warrant"));
        // A warrant lifts kists only: a developer-signed system capsule stays refused in production even named by one.
        let sys = capsule(&DEV_SEED, None);
        assert_eq!(check_for(&sys, Some(&warrant(&TEST_SEED, &sys)), true, &ours), Err("native code not signed by the ferros key"));
        // A development build runs every one, and says whose.
        assert_eq!(check_for(&k, None, false, &ours), Ok(Verdict::Other(developer)));
        assert_eq!(check_for(&k, Some(&w), false, &ours), Ok(Verdict::Warranted));
        // Its path beside the capsule on kists.fgtw.org: the BLAKE3 in lowercase hex (each byte A#171, G#AB).
        assert_eq!(warrant_path(&[171; 32]), alloc::format!("/capsules/{}.warrant.vsf", "ab".repeat(32)));
    }

    /// Masked kists are not native: `kind` says Masked, and nothing here is asked of them (the seal and the checker, unchanged).
    #[test]
    fn masked_unchanged() {
        let mut m = VsfSection::new("masked");
        m.add_field("code", VsfType::v(b'b', alloc::vec![0; 16]));
        let mut k = VsfSection::new("kist");
        k.add_field("name", VsfType::a(vsf::Ascii::checked("name", "Clock")));
        let masked = vsf::VsfBuilder::new().add_section_direct(m).add_section_direct(k).build().unwrap();
        assert_eq!(kind(&masked), Kind::Masked);
    }

    /// A capsule whose header names the ferros key but whose signature is another key's: refused in both builds, since the claim is verified.
    #[test]
    fn claimed_ferros_key_refused() {
        let mut s = VsfSection::new("aarch64");
        s.add_field("code", VsfType::v(b'b', alloc::vec![1; 64]));
        let unsigned = vsf::VsfBuilder::new().add_section_direct(s).signature_ed25519(FERROS_KEY, [0; 64]).build().unwrap();
        let forged = vsf::verification::sign_file(unsigned, &TEST_SEED).unwrap();
        assert_eq!(check(&forged, None, true), Err("the ferros key's signature does not verify over its bytes"));
        assert_eq!(check(&forged, None, false), Err("the ferros key's signature does not verify over its bytes"));
    }
}
