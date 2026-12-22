//! A computer the person admitted, whose signed offers are stowed with no tap (owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me. Ideally proper thru photon transport"; docs/KISTS.md "A signed offer").
//!
//! - **The admitted list is the switch**: no key admitted means off; there is no boolean beside it. The kernel keeps the list in the device's settings document (ferros_kernel settings.rs `cli_host`) and reads it at every use.
//! - **Admitting** ([`admit_unsigned`], [`admit_check`]): the computer sends a `host_admit` document carrying its name, signed by its own Ed25519 key, the key in the header as a warrant's is (`native::warrant_unsigned`). The signature proves the sender holds the key; the person's approve on the attest screen, where the key's first bytes are shown, is what admits it.
//! - **A signed offer** ([`offer_unsigned`], [`offer_check`]): a `host_offer` document naming the capsule's BLAKE3, its length and the challenge the device gave, signed by the admitted key. The challenge ([`Challenge`]) is the device's own random bytes, one held in RAM, taken once and lost at a restart: it makes the offer fresh and binds it to this device.
//! - **What a signed offer may stow** ([`rule`]): only an update of a kist the person already stowed, under the same developer key, at a version not older than the one stowed. With both measures the admitted key alone puts nothing new on the device.
//!
//! Every byte of both documents is the cable's: they are read only thru vsf's verified reader with the schema ([`SectionBuilder::parse_document`], the signer pinned), and the first wrong thing refuses.
//! The builders need no feature; the checks need `native` (vsf's Ed25519 verify), as the warrant's do.

use alloc::string::String;
use alloc::vec::Vec;
#[cfg(feature = "native")]
use vsf::schema::SectionBuilder;
use vsf::schema::{SectionSchema, TypeConstraint};
use vsf::VsfType;

/// The admit document's one section, and its field: the computer's name (`a`).
pub const ADMIT: &str = "host_admit";
const NAME: &str = "name";
/// The signed offer's one section, and its fields: the capsule's BLAKE3 (`hb`), its length in bytes (unsigned) and the device's challenge (`hR`).
pub const OFFER: &str = "host_offer";
const CAPSULE: &str = "capsule";
const LENGTH: &str = "length";
const CHALLENGE: &str = "challenge";

/// The most bytes of a computer's name.
/// WHY: the name is the cable's (external input), kept in the kernel's RAM and the device's settings document, said in a flash log line and a note's words (`note::WORDS_MAX`, A#256 bytes) and drawn on the Fleet page.
/// PROOF it is needed: without it one admit carries a name of megabytes into the settings document, written at every later change of any setting.
pub const NAME_MAX: usize = 1 << 6;
/// The most bytes of either document: a header with a key and a signature, and one section of a name or of two hashes and a number, with room (the tests build the longest of each).
/// WHY: the documents are the cable's, and vsf's signature check copies the file it verifies.
/// PROOF it is needed: without it a cable holder has the kernel copy and hash a command of megabytes for a key it has not yet looked up.
pub const DOC_MAX: usize = 1 << 10;

/// One admitted computer: its Ed25519 key, the name it gave, and when the person admitted it (Eagle oscillations).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Host {
    pub key: [u8; 32],
    pub name: String,
    pub admitted: i64,
}

/// Why an admit or a signed offer was refused, each with its words ([`Refused::words`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// No computer is admitted: a signed offer is refused before anything of it is read.
    NoneAdmitted,
    /// The document is longer than [`DOC_MAX`].
    TooLong,
    /// Not a VSF file with an Ed25519 key and signature in its header.
    NoSigner,
    /// The key that signed it is not an admitted computer's.
    UnknownKey,
    /// The signature does not verify over the document.
    Signature,
    /// The document's section or a field is missing or of the wrong type.
    Form,
    /// The name is empty, too long, or not plain ASCII.
    Name,
    /// The device holds no challenge: none was read, it was used already, or the device restarted since.
    NoChallenge,
    /// The challenge is not the one the device gave.
    Challenge,
    /// The capsule named is not the one offered.
    Capsule,
    /// The length named is not the offered capsule's.
    Length,
}

impl Refused {
    /// The refusal in words, for the host's answer and the flash log.
    pub const fn words(self) -> &'static str {
        match self {
            Refused::NoneAdmitted => "no computer is admitted on this device: a signed offer is refused (admit this computer first, or send unsigned for the person's tap)",
            Refused::TooLong => "the signed document is longer than one is",
            Refused::NoSigner => "the signed document is not a VSF file naming an Ed25519 key and its signature",
            Refused::UnknownKey => "the key that signed it is not an admitted computer's",
            Refused::Signature => "the signature does not verify over the document",
            Refused::Form => "the signed document is not of the form: a section or a field is missing or of another type",
            Refused::Name => "the computer's name is empty, too long or not plain ASCII",
            Refused::NoChallenge => "the device holds no challenge: none was read, it was used already, or the device restarted since",
            Refused::Challenge => "the challenge is not the one this device gave",
            Refused::Capsule => "the signed offer names another capsule",
            Refused::Length => "the signed offer names another length",
        }
    }
}

/// The device's challenge: one value in RAM, taken once.
/// A new one replaces the last ([`Challenge::issue`]); a restart begins with none ([`Challenge::new`]), so an offer signed over a challenge from before it is refused.
pub struct Challenge(Option<[u8; 32]>);

impl Challenge {
    /// None held: a device just started, or one whose challenge was taken.
    pub const fn new() -> Challenge {
        Challenge(None)
    }

    /// `random` (the device's own fresh random bytes) held as the one challenge, whatever was held before, and given to the computer that asked.
    pub fn issue(&mut self, random: [u8; 32]) -> [u8; 32] {
        self.0 = Some(random);
        random
    }

    /// The challenge taken: it is held no longer, whatever the offer it is checked against turns out to be.
    pub fn take(&mut self) -> Option<[u8; 32]> {
        self.0.take()
    }
}

impl Default for Challenge {
    fn default() -> Challenge {
        Challenge::new()
    }
}

/// Whether `name` is one a computer may give: 1 to [`NAME_MAX`] bytes, each a printing ASCII character or a space.
/// WHY: the name is the cable's and is written into a log line and drawn on the glass; a line feed or a control byte in it would forge a second line.
pub fn name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= NAME_MAX && name.bytes().all(|b| (b' '..=b'~').contains(&b))
}

fn admit_schema() -> SectionSchema {
    SectionSchema::new(ADMIT).field(NAME, TypeConstraint::AsciiText)
}

fn offer_schema() -> SectionSchema {
    SectionSchema::new(OFFER).field(CAPSULE, TypeConstraint::Blake3Rolling).field(LENGTH, TypeConstraint::AnyUnsigned).field(CHALLENGE, TypeConstraint::AnyHash)
}

/// An admit document unsigned, stamped `made` (Eagle oscillations), its header naming `key` with an empty Ed25519 slot: the computer signs it with that key's seed (`vsf::verification::sign_file`), as a warrant is signed.
pub fn admit_unsigned(key: &[u8; 32], name: &str, made: i64) -> Result<Vec<u8>, String> {
    if !name_ok(name) {
        return Err(String::from(Refused::Name.words()));
    }
    let name = vsf::Ascii::new(name).map_err(|e| alloc::format!("name: {e}"))?;
    let section = admit_schema().build().set(NAME, VsfType::a(name)).and_then(|b| b.encode()).map_err(|e| alloc::format!("{e}"))?;
    vsf::VsfBuilder::new().creation_time_oscillations(made).signature_ed25519(*key, [0; 64]).add_unboxed(ADMIT, section).build()
}

/// A signed offer unsigned, stamped `made`: the capsule's BLAKE3, its length and the challenge the device gave, its header naming `key` with an empty Ed25519 slot.
pub fn offer_unsigned(key: &[u8; 32], capsule: &[u8; 32], length: u64, challenge: &[u8; 32], made: i64) -> Result<Vec<u8>, String> {
    let section = offer_schema()
        .build()
        .set(CAPSULE, VsfType::hb(capsule.to_vec()))
        .and_then(|b| b.set(LENGTH, VsfType::u6(length)))
        .and_then(|b| b.set(CHALLENGE, VsfType::hR(challenge.to_vec())))
        .and_then(|b| b.encode())
        .map_err(|e| alloc::format!("{e}"))?;
    vsf::VsfBuilder::new().creation_time_oscillations(made).signature_ed25519(*key, [0; 64]).add_unboxed(OFFER, section).build()
}

/// The field an admitted computer is kept as in the device's settings document (ferros_kernel settings.rs), one field a computer: its key (`ke`), its name (`a`) and when it was admitted (`e`).
pub const KEPT: &str = "cli_host";

/// What that field's values may be, for the document's schema.
pub fn kept_constraint() -> TypeConstraint {
    TypeConstraint::OneOf(alloc::vec![TypeConstraint::Ed25519Key, TypeConstraint::AsciiText, TypeConstraint::AnyEagleTime])
}

/// A computer as the field's values. None for a name that is not ASCII (none in the list is: `name_ok`).
pub fn kept_values(h: &Host) -> Option<Vec<VsfType>> {
    Some(alloc::vec![VsfType::ke(h.key.to_vec()), VsfType::a(vsf::Ascii::from_bytes(h.name.as_bytes())?), VsfType::e(vsf::EtType::e6(h.admitted))])
}

/// A computer from the field's values: exactly a 32-byte key, a name that is one ([`name_ok`]) and a time, each by its own type marker. None for anything else.
/// WHY the checks: the values are a stored document's, which a development build's bridge and the install door of a device not yet installed can write.
pub fn kept_read(values: &[VsfType]) -> Option<Host> {
    let [VsfType::ke(k), VsfType::a(name), VsfType::e(vsf::EtType::e6(at))] = values else { return None };
    let key = <[u8; 32]>::try_from(k.as_slice()).ok()?;
    name_ok(name.as_str()).then(|| Host { key, name: String::from(name.as_str()), admitted: *at })
}

/// The Ed25519 key a document's header names as its signer, when it also carries an Ed25519 signature. A claim only: [`verified`] checks it.
#[cfg(feature = "native")]
fn signer(doc: &[u8]) -> Result<[u8; 32], Refused> {
    let (h, _) = vsf::file_format::VsfHeader::decode(doc).map_err(|_| Refused::NoSigner)?;
    if !matches!(h.signature, Some(VsfType::ge(_))) {
        return Err(Refused::NoSigner);
    }
    match &h.signer_pubkey {
        // WHY: the key's length is the document's; `try_from` refuses any other than 32.
        Some(VsfType::ke(k)) => <[u8; 32]>::try_from(k.as_slice()).map_err(|_| Refused::NoSigner),
        _ => Err(Refused::NoSigner),
    }
}

/// `doc`'s section under `schema`, read only once `key`'s signature verified over the whole document: vsf's verified reader with the signer pinned, so an unsigned document, another signer, a changed byte, a stray byte in a body and a field outside the schema are each refused.
#[cfg(feature = "native")]
fn verified(schema: SectionSchema, doc: &[u8], key: &[u8; 32]) -> Result<SectionBuilder, Refused> {
    if vsf::verification::verify_file_signature(doc) != Ok(true) {
        return Err(Refused::Signature);
    }
    SectionBuilder::parse_document(schema, doc, Some(*key)).map_err(|_| Refused::Form)
}

/// A field's one value: None when the field is absent, given twice, or holds more than one value.
#[cfg(feature = "native")]
fn one<'a>(s: &'a SectionBuilder, name: &str) -> Option<&'a VsfType> {
    match s.get_fields(name)[..] {
        [f] => match &f.values[..] {
            [v] => Some(v),
            _ => None,
        },
        _ => None,
    }
}

/// An admit document checked: within [`DOC_MAX`], a complete VSF file signed by the Ed25519 key its own header names (possession of that key, and nothing more), its one section carrying a name that is one ([`name_ok`]). The key and the name.
/// Nothing is admitted by this: the person's approve of the key's first bytes is what admits.
#[cfg(feature = "native")]
pub fn admit_check(doc: &[u8]) -> Result<([u8; 32], String), Refused> {
    if doc.len() > DOC_MAX {
        return Err(Refused::TooLong);
    }
    let key = signer(doc)?;
    let s = verified(admit_schema(), doc, &key)?;
    let Some(VsfType::a(name)) = one(&s, NAME) else { return Err(Refused::Form) };
    if !name_ok(name.as_str()) {
        return Err(Refused::Name);
    }
    Ok((key, String::from(name.as_str())))
}

/// A signed offer checked for the capsule offered (`capsule` its BLAKE3 as the parts were kept under, `length` the bytes carried in): which of `admitted` signed it.
/// In order, the first wrong thing refusing:
/// 0. no computer admitted: refused before anything of the document is read;
/// 1. the document within [`DOC_MAX`];
/// 2. the challenge taken from the device, whatever follows (one offer, one challenge: a second offer over the same one finds none);
/// 3. its header's key one of `admitted` (no signature is verified for a key that is not);
/// 4. that key's signature over the whole document, and its form;
/// 5. the challenge it names the one taken, the capsule and the length the ones offered.
#[cfg(feature = "native")]
pub fn offer_check(doc: &[u8], admitted: &[Host], challenge: &mut Challenge, capsule: &[u8; 32], length: u64) -> Result<usize, Refused> {
    if admitted.is_empty() {
        return Err(Refused::NoneAdmitted);
    }
    if doc.len() > DOC_MAX {
        return Err(Refused::TooLong);
    }
    let held = challenge.take();
    let key = signer(doc)?;
    let Some(who) = admitted.iter().position(|h| h.key == key) else { return Err(Refused::UnknownKey) };
    let s = verified(offer_schema(), doc, &key)?;
    let (Some(VsfType::hb(named)), Some(len), Some(VsfType::hR(c))) = (one(&s, CAPSULE), one(&s, LENGTH).and_then(|v| v.as_u64()), one(&s, CHALLENGE)) else { return Err(Refused::Form) };
    let Some(held) = held else { return Err(Refused::NoChallenge) };
    if c[..] != held[..] {
        return Err(Refused::Challenge);
    }
    if named[..] != capsule[..] {
        return Err(Refused::Capsule);
    }
    if len != length {
        return Err(Refused::Length);
    }
    Ok(who)
}

/// What a signed offer may stow with no tap (the stower, after every check a tapped stow passes): only an update of a kist in the person's list under the same identity, its developer's key and its option, at a version not older than the one stowed.
/// `stowed`: the version of the kist the list holds under the offered capsule's identity (`Kists::by_identity`; a kist stowed before versions counts as the default, the lowest), None when the list holds no such kist.
/// Err the reason (`offer::why`): `NEEDS_PERSON` for a kist not on the device (the person stows it once, by an unsigned send and their tap), `OLDER` for a version below the one stowed.
pub fn rule(stowed: Option<&crate::Version>, offered: &crate::Version) -> Result<(), u8> {
    match stowed {
        None => Err(crate::offer::why::NEEDS_PERSON),
        Some(have) if offered < have => Err(crate::offer::why::OLDER),
        Some(_) => Ok(()),
    }
}

/// [`rule`] over the person's list for a capsule of identity (`developer`, `option`) at `version`.
pub fn rule_for(list: &crate::Kists, developer: &[u8; 32], option: &[u8; 32], version: &crate::Version) -> Result<(), u8> {
    let none = crate::Version::default();
    rule(list.by_identity(developer, option).map(|k| k.version.as_ref().unwrap_or(&none)), version)
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::offer::why;
    use crate::Version;

    /// The computer's key, and a stranger's: seeds made here, in memory, for these tests alone.
    const HOST_SEED: [u8; 32] = [21; 32];
    const OTHER_SEED: [u8; 32] = [22; 32];

    fn public(seed: &[u8; 32]) -> [u8; 32] {
        ed25519_dalek::SigningKey::from_bytes(seed).verifying_key().to_bytes()
    }

    fn admit(seed: &[u8; 32], name: &str) -> Vec<u8> {
        vsf::verification::sign_file(admit_unsigned(&public(seed), name, 1).unwrap(), seed).unwrap()
    }

    fn offer(seed: &[u8; 32], capsule: &[u8; 32], length: u64, challenge: &[u8; 32]) -> Vec<u8> {
        vsf::verification::sign_file(offer_unsigned(&public(seed), capsule, length, challenge, 1).unwrap(), seed).unwrap()
    }

    fn admitted() -> Vec<Host> {
        alloc::vec![Host { key: public(&HOST_SEED), name: String::from("bench"), admitted: 1 }]
    }

    const CAPSULE_HASH: [u8; 32] = [5; 32];
    const LEN: u64 = 12345;

    /// An admit signed by the key it names is taken, with that key and its name; the longest name and the longest offer fit a document.
    #[test]
    fn an_admit_is_taken() {
        let doc = admit(&HOST_SEED, "bench");
        assert_eq!(admit_check(&doc), Ok((public(&HOST_SEED), String::from("bench"))));
        let long = "n".repeat(NAME_MAX);
        let doc = admit(&HOST_SEED, &long);
        assert!(doc.len() <= DOC_MAX, "{}", doc.len());
        assert_eq!(admit_check(&doc), Ok((public(&HOST_SEED), long)));
        assert!(offer(&HOST_SEED, &[0xFF; 32], u64::MAX, &[0xFF; 32]).len() <= DOC_MAX);
    }

    /// An admit with a bad possession signature: one naming a key its sender does not hold, one changed after it was signed, one never signed.
    #[test]
    fn an_admit_with_a_bad_possession_signature_is_refused() {
        // It names the computer's key but another key signed it.
        let forged = vsf::verification::sign_file(admit_unsigned(&public(&HOST_SEED), "bench", 1).unwrap(), &OTHER_SEED).unwrap();
        assert_eq!(admit_check(&forged), Err(Refused::Signature));
        // A byte of the name changed after signing.
        let mut t = admit(&HOST_SEED, "bench");
        let at = t.windows(5).rposition(|w| w == b"bench").unwrap();
        t[at] = b'w';
        assert!(admit_check(&t).is_err());
        // Every single byte changed in turn: none is taken as the admit it was (a changed key byte would be another key's admit, and then its signature fails).
        let good = admit(&HOST_SEED, "bench");
        for i in 0..good.len() {
            let mut t = good.clone();
            t[i] ^= 1;
            assert!(admit_check(&t).is_err(), "byte {i}");
        }
        // The slot left empty: never signed.
        assert_eq!(admit_check(&admit_unsigned(&public(&HOST_SEED), "bench", 1).unwrap()), Err(Refused::Signature));
        // No signature in the header at all, and no VSF at all.
        let s = admit_schema().build().set(NAME, VsfType::a(vsf::Ascii::lit("bench"))).unwrap().encode().unwrap();
        let unsigned = vsf::VsfBuilder::new().creation_time_oscillations(1).provenance_only().add_unboxed(ADMIT, s).build().unwrap();
        assert_eq!(admit_check(&unsigned), Err(Refused::NoSigner));
        assert_eq!(admit_check(b"not vsf"), Err(Refused::NoSigner));
        assert_eq!(admit_check(&[]), Err(Refused::NoSigner));
        assert_eq!(admit_check(&alloc::vec![0; DOC_MAX + 1]), Err(Refused::TooLong));
    }

    /// A name that is not one, and a document of another form (an offer sent as an admit), are refused though well signed.
    #[test]
    fn an_admit_of_another_form_is_refused() {
        assert!(admit_unsigned(&public(&HOST_SEED), "", 1).is_err());
        assert!(admit_unsigned(&public(&HOST_SEED), "two\nlines", 1).is_err());
        assert!(admit_unsigned(&public(&HOST_SEED), &"n".repeat(NAME_MAX + 1), 1).is_err());
        // Built past the builder's own check, signed well: the reader refuses the name.
        for bad in ["two\nlines", "\u{7f}"] {
            let s = admit_schema().build().set(NAME, VsfType::a(vsf::Ascii::new(bad).unwrap())).unwrap().encode().unwrap();
            let doc = vsf::VsfBuilder::new().creation_time_oscillations(1).signature_ed25519(public(&HOST_SEED), [0; 64]).add_unboxed(ADMIT, s).build().unwrap();
            assert_eq!(admit_check(&vsf::verification::sign_file(doc, &HOST_SEED).unwrap()), Err(Refused::Name), "{bad:?}");
        }
        assert_eq!(admit_check(&offer(&HOST_SEED, &CAPSULE_HASH, LEN, &[9; 32])), Err(Refused::Form));
    }

    /// The accept path: an admitted key, the device's challenge, the capsule and length offered. And the challenge is then gone.
    #[test]
    fn a_signed_offer_is_taken_once() {
        let mut ch = Challenge::new();
        let c = ch.issue([9; 32]);
        let doc = offer(&HOST_SEED, &CAPSULE_HASH, LEN, &c);
        assert_eq!(offer_check(&doc, &admitted(), &mut ch, &CAPSULE_HASH, LEN), Ok(0));
        // Replayed: the same document again finds no challenge.
        assert_eq!(offer_check(&doc, &admitted(), &mut ch, &CAPSULE_HASH, LEN), Err(Refused::NoChallenge));
        // Replayed after the device gave a new challenge: not the one it names.
        ch.issue([10; 32]);
        assert_eq!(offer_check(&doc, &admitted(), &mut ch, &CAPSULE_HASH, LEN), Err(Refused::Challenge));
        // The second of two admitted computers signs: its place in the list is answered.
        let mut two = admitted();
        two.push(Host { key: public(&OTHER_SEED), name: String::from("other"), admitted: 2 });
        let c = ch.issue([11; 32]);
        assert_eq!(offer_check(&offer(&OTHER_SEED, &CAPSULE_HASH, LEN, &c), &two, &mut ch, &CAPSULE_HASH, LEN), Ok(1));
    }

    /// An offer when the list is empty is refused before anything is read: the challenge is not even taken, and bytes that are no document get the same answer.
    #[test]
    fn an_offer_with_none_admitted_is_refused_first() {
        let mut ch = Challenge::new();
        let c = ch.issue([9; 32]);
        let doc = offer(&HOST_SEED, &CAPSULE_HASH, LEN, &c);
        assert_eq!(offer_check(&doc, &[], &mut ch, &CAPSULE_HASH, LEN), Err(Refused::NoneAdmitted));
        assert_eq!(offer_check(b"anything", &[], &mut ch, &CAPSULE_HASH, LEN), Err(Refused::NoneAdmitted));
        assert_eq!(offer_check(&alloc::vec![0; 1 << 20], &[], &mut ch, &CAPSULE_HASH, LEN), Err(Refused::NoneAdmitted));
        assert_eq!(ch.take(), Some([9; 32]));
    }

    /// The wrong key: a key that is not admitted, signing well; and a document naming the admitted key that another key signed.
    #[test]
    fn an_offer_by_the_wrong_key_is_refused() {
        let mut ch = Challenge::new();
        let c = ch.issue([9; 32]);
        assert_eq!(offer_check(&offer(&OTHER_SEED, &CAPSULE_HASH, LEN, &c), &admitted(), &mut ch, &CAPSULE_HASH, LEN), Err(Refused::UnknownKey));
        // The try took the challenge: the admitted computer's own offer over it is refused after.
        assert_eq!(offer_check(&offer(&HOST_SEED, &CAPSULE_HASH, LEN, &c), &admitted(), &mut ch, &CAPSULE_HASH, LEN), Err(Refused::NoChallenge));
        let c = ch.issue([9; 32]);
        let forged = vsf::verification::sign_file(offer_unsigned(&public(&HOST_SEED), &CAPSULE_HASH, LEN, &c, 1).unwrap(), &OTHER_SEED).unwrap();
        assert_eq!(offer_check(&forged, &admitted(), &mut ch, &CAPSULE_HASH, LEN), Err(Refused::Signature));
        // Never signed, and every byte of a good offer changed in turn: none is taken.
        let c = ch.issue([9; 32]);
        assert_eq!(offer_check(&offer_unsigned(&public(&HOST_SEED), &CAPSULE_HASH, LEN, &c, 1).unwrap(), &admitted(), &mut ch, &CAPSULE_HASH, LEN), Err(Refused::Signature));
        let good = offer(&HOST_SEED, &CAPSULE_HASH, LEN, &[9; 32]);
        for i in 0..good.len() {
            let mut t = good.clone();
            t[i] ^= 1;
            ch.issue([9; 32]);
            assert!(offer_check(&t, &admitted(), &mut ch, &CAPSULE_HASH, LEN).is_err(), "byte {i}");
        }
        ch.issue([9; 32]);
        assert_eq!(offer_check(&alloc::vec![0; DOC_MAX + 1], &admitted(), &mut ch, &CAPSULE_HASH, LEN), Err(Refused::TooLong));
        // An admit sent as an offer, well signed by the admitted key: not the form.
        assert_eq!(offer_check(&admit(&HOST_SEED, "bench"), &admitted(), &mut ch, &CAPSULE_HASH, LEN), Err(Refused::Form));
    }

    /// A challenge from before a restart: the device's state is fresh (none held), so an offer signed over the old one is refused; so is one signed over a challenge the device never gave.
    #[test]
    fn a_challenge_from_before_a_restart_is_refused() {
        let mut before = Challenge::new();
        let c = before.issue([9; 32]);
        let doc = offer(&HOST_SEED, &CAPSULE_HASH, LEN, &c);
        // The restart: every static begins again.
        let mut after = Challenge::new();
        assert_eq!(offer_check(&doc, &admitted(), &mut after, &CAPSULE_HASH, LEN), Err(Refused::NoChallenge));
        // The restarted device gives a new one: the old document still names the old.
        after.issue([10; 32]);
        assert_eq!(offer_check(&doc, &admitted(), &mut after, &CAPSULE_HASH, LEN), Err(Refused::Challenge));
        // The same bytes held as a hash of another type are not the challenge field.
        let s = offer_schema().build().set(CAPSULE, VsfType::hb(CAPSULE_HASH.to_vec())).unwrap().set(LENGTH, VsfType::u6(LEN)).unwrap().set(CHALLENGE, VsfType::hb(alloc::vec![10; 32])).unwrap().encode().unwrap();
        let doc = vsf::VsfBuilder::new().creation_time_oscillations(1).signature_ed25519(public(&HOST_SEED), [0; 64]).add_unboxed(OFFER, s).build().unwrap();
        after.issue([10; 32]);
        assert_eq!(offer_check(&vsf::verification::sign_file(doc, &HOST_SEED).unwrap(), &admitted(), &mut after, &CAPSULE_HASH, LEN), Err(Refused::Form));
    }

    /// The capsule's hash or its length not the offered one's: a signature made for one capsule stows no other.
    #[test]
    fn a_capsule_or_length_mismatch_is_refused() {
        let mut ch = Challenge::new();
        let c = ch.issue([9; 32]);
        assert_eq!(offer_check(&offer(&HOST_SEED, &[6; 32], LEN, &c), &admitted(), &mut ch, &CAPSULE_HASH, LEN), Err(Refused::Capsule));
        let c = ch.issue([9; 32]);
        assert_eq!(offer_check(&offer(&HOST_SEED, &CAPSULE_HASH, LEN + 1, &c), &admitted(), &mut ch, &CAPSULE_HASH, LEN), Err(Refused::Length));
    }

    /// The settings document's field: a computer written and read back the same, in a section with the field's constraint; values of another shape, a short key and a name that is not one are no computer.
    #[test]
    fn a_kept_computer_round_trips() {
        let h = Host { key: public(&HOST_SEED), name: String::from("bench"), admitted: 77 };
        let schema = || SectionSchema::new("device").field(KEPT, kept_constraint());
        let section = schema().build().append_multi(KEPT, kept_values(&h).unwrap()).unwrap().append_multi(KEPT, kept_values(&admitted()[0]).unwrap()).unwrap().encode().unwrap();
        let doc = vsf::VsfBuilder::new().creation_time_oscillations(1).provenance_only().add_unboxed("device", section).build().unwrap();
        let s = SectionBuilder::parse_document(schema(), &doc, None).unwrap();
        let read: Vec<Host> = s.get_fields(KEPT).iter().filter_map(|f| kept_read(&f.values)).collect();
        assert_eq!(read, [h.clone(), admitted()[0].clone()]);
        let good = kept_values(&h).unwrap();
        assert_eq!(kept_read(&good), Some(h));
        assert_eq!(kept_read(&good[..2]), None);
        assert_eq!(kept_read(&[good[1].clone(), good[0].clone(), good[2].clone()]), None);
        assert_eq!(kept_read(&[VsfType::ke(alloc::vec![1; 31]), good[1].clone(), good[2].clone()]), None);
        assert_eq!(kept_read(&[VsfType::kx(alloc::vec![1; 32]), good[1].clone(), good[2].clone()]), None);
        assert_eq!(kept_read(&[good[0].clone(), VsfType::a(vsf::Ascii::new("two\nlines").unwrap()), good[2].clone()]), None);
        assert_eq!(kept_read(&[good[0].clone(), VsfType::a(vsf::Ascii::new(&"n".repeat(NAME_MAX + 1)).unwrap()), good[2].clone()]), None);
        assert_eq!(kept_read(&[good[0].clone(), good[1].clone(), VsfType::u6(77)]), None);
    }

    fn version(parts: &[u64]) -> Version {
        Version(parts.to_vec())
    }

    /// The two measures: a kist not on the device is refused for the person; an older version is refused; the same version and a newer one are taken.
    #[test]
    fn only_an_update_and_never_older() {
        assert_eq!(rule(None, &version(&[1, 0])), Err(why::NEEDS_PERSON));
        assert_eq!(rule(Some(&version(&[1, 2])), &version(&[1, 1])), Err(why::OLDER));
        assert_eq!(rule(Some(&version(&[1, 2])), &version(&[1, 2])), Ok(()));
        assert_eq!(rule(Some(&version(&[1, 2])), &version(&[1, 3])), Ok(()));
        // The version's own order (`Version`): more parts is a later stage, fewer an earlier one, whatever the numbers.
        assert_eq!(rule(Some(&version(&[1, 2])), &version(&[1, 0, 0])), Ok(()));
        assert_eq!(rule(Some(&version(&[1, 2])), &version(&[45])), Err(why::OLDER));
        assert_ne!(crate::offer::words(why::NEEDS_PERSON), "something went wrong");
        assert_ne!(crate::offer::words(why::OLDER), "something went wrong");
        assert_ne!(crate::offer::words(why::NOT_ADMITTED), "something went wrong");
    }

    /// The same over a person's list: the identity is the developer's key and the option together, so another developer's kist of the same option, or the same developer's other kist, is new; an unstowed kist (its answers kept) is new too.
    #[test]
    fn the_rule_over_a_list() {
        let (developer, option) = ([1u8; 32], [2u8; 32]);
        let decl = crate::Decl { name: String::from("Clock"), wants: Vec::new(), marks: alloc::vec::Vec::new() };
        let mut list = crate::Kists::default();
        assert_eq!(rule_for(&list, &developer, &option, &version(&[1])), Err(why::NEEDS_PERSON));
        let k = list.stow([7; 32], developer, option, &decl);
        // Stowed before versions: any version is not older.
        assert_eq!(rule_for(&list, &developer, &option, &version(&[0, 1])), Ok(()));
        list.kists[k].version = Some(version(&[0, 5]));
        assert_eq!(rule_for(&list, &developer, &option, &version(&[0, 4])), Err(why::OLDER));
        assert_eq!(rule_for(&list, &developer, &option, &version(&[0, 5])), Ok(()));
        assert_eq!(rule_for(&list, &developer, &option, &version(&[0, 6])), Ok(()));
        // Another developer's key under the same option, and this developer's other option: not this kist.
        assert_eq!(rule_for(&list, &[3; 32], &option, &version(&[9])), Err(why::NEEDS_PERSON));
        assert_eq!(rule_for(&list, &developer, &[4; 32], &version(&[9])), Err(why::NEEDS_PERSON));
        // Unstowed: its answers are kept, the kist is not on the device.
        list.remove(&developer, &option);
        assert_eq!(rule_for(&list, &developer, &option, &version(&[9])), Err(why::NEEDS_PERSON));
    }
}
