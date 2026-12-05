//! Native code outside the kernel image (owner, 2026-12-04: "1's good with me. Build it!"; docs/FLASHER.md "Production images", docs/KISTS.md "System capsules"): a native capsule runs in a production build only when the ferros key signed it, the same key that signs the release.
//!
//! The signature is the one every system capsule already carries (ferros-bridge `capsule`, the release's own shape): one Ed25519 `ge` over the BLAKE3 of the whole file with its slot zeroed, the signer's key in the header as `ke`. A capsule is the ferros key's when that `ke` is [`FERROS_KEY`] and the signature verifies over its bytes; nothing is added to the format.
//! The kernel checks it when a capsule is stored thru the install door (and on every store in a development build, said on the console) and again at every launch; the installer checks it before it sends one.
//! Kists stay masked and sealed: a native capsule carrying a `kist` section is refused in production whoever signed it.
//! A development build runs native code signed by any key (the bench stores its own builds all day) and says which it was.

use vsf::file_format::VsfHeader;
use vsf::types::VsfType;

/// The ferros key's Ed25519 public half: keys/ferros.pub, the public half of keys/ferros.key.vsf (the owner's, made 2026-11-10; its seed never leaves keys/).
/// The same key signs the release (tools/flash release.rs `FERROS_PUB` is this constant) and every capsule ferros-bridge builds by default.
pub const FERROS_KEY: [u8; 32] = [
    0x3b, 0x47, 0x2b, 0x69, 0x72, 0x36, 0x9e, 0x17, 0x9f, 0x7d, 0xfe, 0x0e, 0x7b, 0xb9, 0xeb, 0xbf, 0x6d, 0xe0, 0xe8, 0xd4, 0x1b, 0xfd, 0x78, 0xbb, 0xce, 0xa4, 0x63, 0x24, 0xed, 0x3c, 0xb8, 0x0d,
];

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

/// The rule over a native capsule whose signature by `signer` was already verified over its bytes (the kernel's gate at a launch): a production build runs it only when `signer` is the ferros key and it is no kist.
pub fn rule(signer: &[u8; 32], capsule: &[u8], production: bool) -> Result<Verdict, &'static str> {
    rule_for(signer, capsule, production, &FERROS_KEY)
}

/// `rule` with `key` as the one production trusts (the tests stand a key of their own in for the ferros key, whose seed they never hold).
fn rule_for(signer: &[u8; 32], capsule: &[u8], production: bool, key: &[u8; 32]) -> Result<Verdict, &'static str> {
    if production && VsfHeader::decode(capsule).map_err(|_| "the capsule's header does not decode")?.0.fields.iter().any(|f| f.name == "kist") {
        return Err("a native kist: kists run masked and sealed");
    }
    if signer == key {
        Ok(Verdict::Ferros)
    } else if production {
        Err("native code not signed by the ferros key")
    } else {
        Ok(Verdict::Other(*signer))
    }
}

/// The whole check of a native capsule (the store thru the install door, the installer, the publish): its signer read from its header, the ferros key's signature verified over every byte, then `rule`.
/// A capsule claiming another key is not verified here: a production build refuses it outright, and a development build's gate verifies it at launch.
#[cfg(feature = "native")]
pub fn check(capsule: &[u8], production: bool) -> Result<Verdict, &'static str> {
    check_for(capsule, production, &FERROS_KEY)
}

#[cfg(feature = "native")]
fn check_for(capsule: &[u8], production: bool, key: &[u8; 32]) -> Result<Verdict, &'static str> {
    let (h, _) = VsfHeader::decode(capsule).map_err(|_| "the capsule's header does not decode")?;
    let signer: [u8; 32] = match &h.signer_pubkey {
        Some(VsfType::ke(k)) if k.len() == 32 => k[..].try_into().unwrap(),
        _ => return Err("the capsule names no Ed25519 signer"),
    };
    if !matches!(h.signature, Some(VsfType::ge(_))) {
        return Err("the capsule carries no Ed25519 signature");
    }
    if signer == *key && vsf::verification::verify_file_signature(capsule) != Ok(true) {
        return Err("the ferros key's signature does not verify over its bytes");
    }
    rule_for(&signer, capsule, production, key)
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

    /// A test key standing in for the ferros key (`check_for`), whose seed no test holds.
    const TEST_SEED: [u8; 32] = [7; 32];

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
        let ours = ed25519_dalek::SigningKey::from_bytes(&TEST_SEED).verifying_key().to_bytes();
        let c = capsule(&TEST_SEED, None);
        assert_eq!(check_for(&c, true, &ours), Ok(Verdict::Ferros));
        assert_eq!(check_for(&c, false, &ours), Ok(Verdict::Ferros));
        // Every byte is covered: one bit of the code changed and the signature no longer holds, in either build.
        let mut t = c.clone();
        let at = t.len() - 1 - (1 << 8);
        t[at] ^= 1;
        assert_eq!(check_for(&t, true, &ours), Err("the ferros key's signature does not verify over its bytes"));
        assert_eq!(check_for(&t, false, &ours), Err("the ferros key's signature does not verify over its bytes"));
        // The real key: this capsule is not the ferros key's, so production refuses it and development names its signer.
        assert_eq!(check(&c, true), Err("native code not signed by the ferros key"));
        assert_eq!(check(&c, false), Ok(Verdict::Other(ours)));
        // At a launch (the gate verified already): the same rule by the signer alone.
        assert_eq!(rule(&ours, &c, true), Err("native code not signed by the ferros key"));
        assert_eq!(rule(&FERROS_KEY, &c, true), Ok(Verdict::Ferros));
    }

    /// A native kist is refused in production even signed by the trusted key: kists run masked and sealed.
    #[test]
    fn native_kist_refused() {
        let ours = ed25519_dalek::SigningKey::from_bytes(&TEST_SEED).verifying_key().to_bytes();
        let mut k = VsfSection::new("kist");
        k.add_field("name", VsfType::a(vsf::Ascii::checked("name", "Clock")));
        let kc = capsule(&TEST_SEED, Some(k));
        assert_eq!(check_for(&kc, true, &ours), Err("a native kist: kists run masked and sealed"));
        assert_eq!(check_for(&kc, false, &ours), Ok(Verdict::Ferros));
    }

    /// A capsule whose header names the ferros key but whose signature is another key's: refused in both builds, since the claim is verified.
    #[test]
    fn claimed_ferros_key_refused() {
        let mut s = VsfSection::new("aarch64");
        s.add_field("code", VsfType::v(b'b', alloc::vec![1; 64]));
        let unsigned = vsf::VsfBuilder::new().add_section_direct(s).signature_ed25519(FERROS_KEY, [0; 64]).build().unwrap();
        let forged = vsf::verification::sign_file(unsigned, &TEST_SEED).unwrap();
        assert_eq!(check(&forged, true), Err("the ferros key's signature does not verify over its bytes"));
        assert_eq!(check(&forged, false), Err("the ferros key's signature does not verify over its bytes"));
    }
}
